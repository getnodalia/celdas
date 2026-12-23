//! Numbers between the interface and the commands: typed and shown in the person's region, sent
//! and stored in the canonical spelling.

use celdas_engine::core::region;
use serde_json::{Value as Json, json};

impl crate::SheetApp {
    /// Puts the chosen region (or the system's) in use, and recalculates what turns numbers into
    /// text. The desktop and web apps call it once the preferences are loaded; until then the
    /// region is English (United States), so tests and headless renders are the same everywhere.
    pub fn apply_region(&mut self) {
        let region = region::find(&self.ui.region).unwrap_or_else(system);
        if region != region::current() {
            region::set_current(region);
            self.session.region_changed();
        }
    }
}

/// The system's region, read once.
pub(crate) fn system() -> &'static region::Region {
    static SYSTEM: std::sync::OnceLock<&'static region::Region> = std::sync::OnceLock::new();
    SYSTEM.get_or_init(region::system)
}

/// How the current region writes a number, a date and a time, for the preferences.
pub(crate) fn sample() -> String {
    let r = region::current();
    format!("{} · {} · {}", r.format_number(1234.56, 2), r.format_date(2026, 12, 31), r.format_time(14, 30))
}

/// Marks a command's text as typed in the current region (the engine's `typedIn`), so `1,5` is a
/// number in Spain. In the canonical region nothing is added.
pub(crate) fn typed(mut params: Json) -> Json {
    let region = region::current();
    if !std::ptr::eq(region, region::default_region())
        && let Some(map) = params.as_object_mut()
    {
        map.insert("typedIn".into(), json!(region.tag));
    }
    params
}

/// A number typed in a field, with the region's decimal mark or a point.
pub(crate) fn parse(text: &str) -> Option<f64> {
    region::current().parse_field(text).filter(|n| n.is_finite())
}

/// A number as a field shows it: every digit, with the region's decimal mark.
pub(crate) fn show(n: impl ToString) -> String {
    celdas_engine::core::localize_number(n.to_string())
}

/// A stored value (a rule's limit, a goal) as a field shows it: a number in the region's spelling,
/// anything else as it is.
pub(crate) fn show_stored(text: &str) -> String {
    if text.trim().parse::<f64>().is_ok_and(f64::is_finite) { show(text) } else { text.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_follow_the_region() {
        region::with(region::lookup("es-ES"), || {
            assert_eq!(show(1.5), "1,5");
            assert_eq!(show_stored("0.25"), "0,25");
            assert_eq!(show_stored("A1*2"), "A1*2");
            assert_eq!(parse("1,5"), Some(1.5));
            assert_eq!(parse("1.5"), Some(1.5));
            assert_eq!(typed(json!({"input": "1,5"})), json!({"input": "1,5", "typedIn": "es-ES"}));
        });
        assert_eq!(typed(json!({"input": "1.5"})), json!({"input": "1.5"}));
        assert_eq!(show(1.5), "1.5");
    }
}
