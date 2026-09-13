//! The marker table, parsed once from `protocol/triggers.json` (ADR 0003).
//! Order in the file is the order of the session log's `triggers` object.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Trigger {
    pub code: i32,
    pub name: String,
    pub meaning: String,
}

const TRIGGERS_JSON: &str = include_str!("../../protocol/triggers.json");

/// Every trigger, in file order.
pub fn table() -> &'static [Trigger] {
    static TABLE: OnceLock<Vec<Trigger>> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(TRIGGERS_JSON)
            .expect("protocol/triggers.json must be an array of {code, name, meaning}")
    })
}

/// The code for a marker name, or `None` if the table has no such name.
pub fn code(name: &str) -> Option<i32> {
    table().iter().find(|t| t.name == name).map(|t| t.code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_in_protocol_order() {
        let pairs: Vec<(i32, &str)> = table().iter().map(|t| (t.code, t.name.as_str())).collect();
        assert_eq!(
            pairs,
            vec![
                (1, "SESSION_START"),
                (2, "SESSION_END"),
                (10, "REST_PRE"),
                (20, "PLAN"),
                (30, "SOLVE"),
                (40, "REST_POST"),
                (50, "BREAK"),
                (60, "DNF"),
                (99, "ABORT"),
            ]
        );
    }

    #[test]
    fn codes_and_names_are_unique() {
        let mut codes: Vec<i32> = table().iter().map(|t| t.code).collect();
        let mut names: Vec<&str> = table().iter().map(|t| t.name.as_str()).collect();
        codes.sort_unstable();
        codes.dedup();
        names.sort_unstable();
        names.dedup();
        assert_eq!(codes.len(), table().len());
        assert_eq!(names.len(), table().len());
    }

    #[test]
    fn required_markers_are_present() {
        for name in ["SESSION_START", "SESSION_END", "ABORT"] {
            assert!(
                code(name).is_some(),
                "{name} missing from protocol/triggers.json"
            );
        }
        assert_eq!(code("PLAN"), Some(20));
        assert_eq!(code("NOT_A_MARKER"), None);
    }
}
