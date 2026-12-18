//! Questions a worksheet function puts to the person's own AI model (TRANSLATE, DETECTLANGUAGE,
//! COPILOT).
//!
//! A formula cannot wait for the network, so a function asks here: the first time it gets
//! [`Reply::Pending`] (shown as `#GETTING_DATA`) and the question is queued; the app takes the
//! queue, asks the model on a worker thread and delivers the answer, after which the cells
//! calculate again and find it in the cache. Nothing is asked unless the person switched it on in
//! Preferences, because a question carries the text of the cells to the provider they chose.
//!
//! The state is process-wide on purpose: answers depend only on the question, so every workbook
//! can share them, and it spares every calculation pass a handle.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

/// What a function gets back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// The model's answer.
    Ready(String),
    /// Asked; the answer has not arrived.
    Pending,
    /// The model could not answer (the reason is for the person, in English).
    Failed(String),
    /// Not switched on, or no model configured.
    Unavailable,
}

/// One question waiting for the app to ask it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub key: String,
    pub kind: String,
    pub args: Vec<String>,
}

#[derive(Default)]
struct Inner {
    enabled: bool,
    web: bool,
    done: HashMap<String, Result<String, String>>,
    asked: HashSet<String>,
    queue: Vec<Request>,
}

/// The cache and the queue.
#[derive(Default)]
pub struct Services {
    inner: Mutex<Inner>,
}

/// Longest question kept: a cell can hold 32,767 characters, and a model is not asked for more
/// than this at a time.
const MAX_QUESTION: usize = 8_000;
/// The kind of a request that fetches a web address instead of asking the model.
pub const WEB: &str = "webservice";
/// Most answers remembered.
const MAX_ANSWERS: usize = 2_000;

fn key(kind: &str, args: &[String]) -> String {
    let mut k = String::from(kind);
    for a in args {
        k.push('\u{1}');
        k.push_str(a);
    }
    k
}

impl Services {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Turns asking on or off. Off forgets what is waiting, not what was answered.
    pub fn set_enabled(&self, on: bool) {
        let mut g = self.lock();
        g.enabled = on;
        if !on {
            g.queue.clear();
            g.asked.clear();
        }
    }

    pub fn enabled(&self) -> bool {
        self.lock().enabled
    }

    /// Turns WEBSERVICE on or off (it fetches an address, so it has a switch of its own).
    pub fn set_web_enabled(&self, on: bool) {
        let mut g = self.lock();
        g.web = on;
        if !on {
            g.queue.retain(|r| r.kind != WEB);
            g.asked.retain(|k| !k.starts_with(WEB));
        }
    }

    pub fn web_enabled(&self) -> bool {
        self.lock().web
    }

    /// The answer to a question, or the fact that it has been queued.
    pub fn lookup(&self, kind: &str, args: &[String]) -> Reply {
        let k = key(kind, args);
        let mut g = self.lock();
        if let Some(done) = g.done.get(&k) {
            return match done {
                Ok(text) => Reply::Ready(text.clone()),
                Err(why) => Reply::Failed(why.clone()),
            };
        }
        if !(if kind == WEB { g.web } else { g.enabled }) {
            return Reply::Unavailable;
        }
        if args.iter().map(|a| a.chars().count()).sum::<usize>() > MAX_QUESTION {
            return Reply::Failed("The question is too long".into());
        }
        if g.asked.insert(k.clone()) {
            g.queue.push(Request { key: k, kind: kind.to_string(), args: args.to_vec() });
        }
        Reply::Pending
    }

    /// The questions to ask now. Each is handed out once.
    pub fn take_requests(&self) -> Vec<Request> {
        std::mem::take(&mut self.lock().queue)
    }

    /// Records an answer. `true` when it was one that had been asked.
    pub fn deliver(&self, key: &str, answer: Result<String, String>) -> bool {
        let mut g = self.lock();
        let was = g.asked.remove(key);
        if g.done.len() >= MAX_ANSWERS {
            g.done.clear();
        }
        g.done.insert(key.to_string(), answer);
        was
    }

    /// Forgets the answers (and what is waiting), so the next calculation asks again.
    pub fn clear(&self) {
        let mut g = self.lock();
        g.done.clear();
        g.asked.clear();
        g.queue.clear();
    }
}

/// The one the worksheet functions use.
pub static SERVICES: std::sync::LazyLock<Services> = std::sync::LazyLock::new(Services::new);

#[cfg(test)]
mod tests {
    use super::*;

    fn q(s: &str) -> Vec<String> {
        vec![s.to_string()]
    }

    #[test]
    fn off_by_default_and_nothing_is_queued() {
        let s = Services::new();
        assert_eq!(s.lookup("translate", &q("hola")), Reply::Unavailable);
        assert!(s.take_requests().is_empty());
    }

    #[test]
    fn a_question_is_queued_once_then_answered_from_the_cache() {
        let s = Services::new();
        s.set_enabled(true);
        assert_eq!(s.lookup("translate", &q("hola")), Reply::Pending);
        assert_eq!(s.lookup("translate", &q("hola")), Reply::Pending);
        let r = s.take_requests();
        assert_eq!(r.len(), 1);
        assert!(s.deliver(&r[0].key, Ok("hello".into())));
        assert_eq!(s.lookup("translate", &q("hola")), Reply::Ready("hello".into()));
        assert!(s.take_requests().is_empty());
    }

    #[test]
    fn a_failure_is_kept_and_a_huge_question_is_refused() {
        let s = Services::new();
        s.set_enabled(true);
        let r = {
            s.lookup("detect", &q("x"));
            s.take_requests()
        };
        s.deliver(&r[0].key, Err("no key".into()));
        assert_eq!(s.lookup("detect", &q("x")), Reply::Failed("no key".into()));
        assert!(matches!(s.lookup("detect", &q(&"a".repeat(9000))), Reply::Failed(_)));
    }

    #[test]
    fn the_web_has_its_own_switch() {
        let s = Services::new();
        s.set_enabled(true);
        assert_eq!(s.lookup(WEB, &q("https://example.com")), Reply::Unavailable);
        s.set_web_enabled(true);
        s.set_enabled(false);
        assert_eq!(s.lookup(WEB, &q("https://example.com")), Reply::Pending);
        assert_eq!(s.take_requests().len(), 1);
        s.set_web_enabled(false);
        s.lookup(WEB, &q("https://example.org"));
        assert!(s.take_requests().is_empty());
    }

    #[test]
    fn turning_it_off_drops_what_was_waiting() {
        let s = Services::new();
        s.set_enabled(true);
        s.lookup("copilot", &q("p"));
        s.set_enabled(false);
        assert!(s.take_requests().is_empty());
        assert_eq!(s.lookup("copilot", &q("p")), Reply::Unavailable);
    }
}
