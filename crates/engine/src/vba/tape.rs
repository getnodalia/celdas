// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a macro was told by the world outside its workbook: the answers of the person, the clock
//! and the files.
//!
//! The interpreter can't freeze a run half way. A macro that asks something ends there, and once
//! there is an answer it runs again from the start on the workbook as it was. The tape is what makes
//! the second run the same as the first: it gives the same answers and the same time, and what the
//! run did to the disk (a file written, deleted or listed) is not done again.

use std::any::Any;
use std::rc::Rc;

use serde_json::Value as Json;

/// Most readings of the clock, and most dealings with the disk, that a run keeps.
const MAX_KEPT: usize = 2_000_000;

fn local_now() -> f64 {
    celdas_core::date::unix_now_ms().map_or(0.0, celdas_core::date::local_serial_from_unix_ms)
}

#[derive(Default)]
pub struct Tape {
    /// Whether what the macro asks is put to somebody; otherwise the default answers.
    pub(super) asks: bool,
    /// Whether the run may start again, so what it finds out is kept.
    keeps: bool,
    pub(super) answers: Vec<Json>,
    answered: usize,
    /// What has no answer yet: the run ended there.
    pub(super) question: Option<Json>,
    /// How many of the macro's messages the person has seen, with the questions so far.
    pub(super) shown: usize,
    facts: Vec<(&'static str, Box<dyn Any>)>,
    fact: usize,
    clock: Vec<f64>,
    tick: usize,
    /// How much of `facts` and `clock` belongs to the run itself, once it paused.
    paused: Option<(usize, usize)>,
}

impl Tape {
    /// A tape for a run that asks (`asks`) or that is debugged by replay (`keeps`).
    pub(super) fn new(asks: bool, keeps: bool) -> Tape {
        Tape { asks, keeps: keeps || asks, ..Tape::default() }
    }

    pub(super) fn keeps(&self) -> bool {
        self.keeps
    }

    /// Back to the start, for the next run.
    pub(super) fn rewind(&mut self) {
        if let Some((facts, clock)) = self.paused.take() {
            self.facts.truncate(facts);
            self.clock.truncate(clock);
        }
        (self.answered, self.fact, self.tick, self.question) = (0, 0, 0, None);
    }

    /// The debugged run stops here: its watches may look at the clock and the files, or even ask,
    /// but that is not part of the run.
    pub(super) fn pause(&mut self) {
        self.paused.get_or_insert((self.fact, self.tick));
    }

    /// The next answer; `None` when nobody gave it yet.
    pub(super) fn answer(&mut self) -> Option<Json> {
        let a = self.answers.get(self.answered).cloned()?;
        self.answered += 1;
        Some(a)
    }

    /// Whether a question can be put to somebody now.
    pub(super) fn can_ask(&self) -> bool {
        self.asks && self.paused.is_none()
    }

    /// What the earlier run found out at this point.
    pub(super) fn recall<T: Clone + 'static>(&mut self, what: &'static str) -> Option<T> {
        let (name, v) = self.facts.get(self.fact)?;
        if let Some(v) = v.downcast_ref::<T>().filter(|_| *name == what) {
            let v = v.clone();
            self.fact += 1;
            return Some(v);
        }
        // The run took another way (an Immediate line changed something): the rest is of no use.
        self.facts.truncate(self.fact);
        None
    }

    pub(super) fn record<T: Clone + 'static>(&mut self, what: &'static str, v: &T) {
        if self.keeps && self.facts.len() < MAX_KEPT {
            self.facts.push((what, Box::new(v.clone())));
            self.fact = self.facts.len();
        }
    }

    /// Does `f` once, however many times the run starts again.
    pub(super) fn fact<T: Clone + 'static>(&mut self, what: &'static str, f: impl FnOnce() -> T) -> T {
        if let Some(v) = self.recall(what) {
            return v;
        }
        let v = f();
        self.record(what, &v);
        v
    }

    pub(super) fn read_file(&mut self, path: &str) -> Result<Rc<Vec<u8>>, String> {
        self.fact("read", || crate::io::read_file(path).map(Rc::new).map_err(|e| e.to_string()))
    }

    pub(super) fn write_file(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        self.fact("write", || crate::io::write_file(path, bytes).map_err(|e| e.to_string()))
    }

    pub(super) fn now(&mut self) -> f64 {
        if !self.keeps {
            return local_now();
        }
        if let Some(t) = self.clock.get(self.tick) {
            self.tick += 1;
            return *t;
        }
        let t = local_now();
        if self.clock.len() < MAX_KEPT {
            self.clock.push(t);
            self.tick = self.clock.len();
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_run_gets_the_same_facts_without_doing_them_again() {
        let mut t = Tape::new(true, false);
        let mut done = 0;
        let mut run = |t: &mut Tape| {
            t.rewind();
            let a = t.fact("a", || {
                done += 1;
                done
            });
            (a, t.now().to_bits())
        };
        assert_eq!(run(&mut t), run(&mut t));
        assert_eq!(done, 1);
    }

    #[test]
    fn another_way_forgets_the_rest_and_a_pause_leaves_no_trace() {
        let mut t = Tape::new(false, true);
        assert_eq!((t.fact("a", || 1), t.fact("b", || 2)), (1, 2));
        t.rewind();
        assert_eq!((t.fact("c", || 3), t.fact("b", || 4)), (3, 4));
        t.pause();
        assert_eq!(t.fact("b", || 5), 5);
        t.rewind();
        assert_eq!((t.fact("c", || 0), t.fact("b", || 0), t.fact("b", || 6)), (3, 4, 6));
    }

    #[test]
    fn a_plain_run_keeps_nothing() {
        let mut t = Tape::default();
        assert_eq!((t.fact("a", || 1), t.fact("a", || 2)), (1, 2));
        assert!(t.facts.is_empty() && !t.can_ask());
    }
}
