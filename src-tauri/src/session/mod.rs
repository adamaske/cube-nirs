//! The session contract: config, states, the JSON log and CSV rows, and the
//! snapshot/event payloads the windows receive. Field order in every
//! serialized struct is the Python insertion order (byte compatibility).

pub mod beeper;
pub mod commands;
#[cfg(test)]
mod compat_tests;
pub mod driver;
pub mod engine;
#[cfg(feature = "streaming")]
pub mod outlet;
pub mod sink;
pub mod state;
pub mod store;

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};

use crate::pyfmt::py_float_repr;
use crate::triggers;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Idle,
    Configured,
    RestPre,
    Plan,
    Solve,
    RestPost,
    Break,
    Done,
    Aborted,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Configured => "configured",
            State::RestPre => "rest_pre",
            State::Plan => "plan",
            State::Solve => "solve",
            State::RestPost => "rest_post",
            State::Break => "break",
            State::Done => "done",
            State::Aborted => "aborted",
        }
    }

    /// Ends on an accepted advance.
    pub fn is_self_paced(self) -> bool {
        matches!(
            self,
            State::Configured | State::Plan | State::Solve | State::Break
        )
    }

    /// Ends on the engine clock.
    pub fn is_timed(self) -> bool {
        matches!(self, State::RestPre | State::RestPost)
    }

    pub fn is_over(self) -> bool {
        matches!(self, State::Done | State::Aborted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceMode {
    Experimenter,
    Subject,
    #[default]
    Both,
}

impl AdvanceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AdvanceMode::Experimenter => "experimenter",
            AdvanceMode::Subject => "subject",
            AdvanceMode::Both => "both",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceSource {
    Experimenter,
    Subject,
}

impl AdvanceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            AdvanceSource::Experimenter => "experimenter",
            AdvanceSource::Subject => "subject",
        }
    }
}

/// Mirrors `StartConfig` / the Python `SessionConfig` dataclass, fields in
/// dataclass order (it is the log's `params` object).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionConfig {
    pub subject: u32,
    pub session: u32,
    pub trials: u32,
    pub rest_pre: f64,
    pub rest_post: f64,
    pub scramble_len: u32,
    pub seed: Option<i64>,
    pub stream_name: String,
    pub stream_type: String,
    pub source_id: String,
    pub no_lsl: bool,
    pub no_beep: bool,
    pub comment: String,
}

impl Default for SessionConfig {
    fn default() -> Self {
        SessionConfig {
            subject: 1,
            session: 1,
            trials: 5,
            rest_pre: 20.0,
            rest_post: 45.0,
            scramble_len: 20,
            seed: None,
            stream_name: "Trigger".into(),
            stream_type: "Markers".into(),
            source_id: "cube-nirs".into(),
            no_lsl: false,
            no_beep: false,
            comment: String::new(),
        }
    }
}

impl SessionConfig {
    /// The Python `__post_init__` checks, same messages.
    pub fn validate(&self) -> Result<(), String> {
        if self.subject < 1 {
            return Err("subject must be >= 1".into());
        }
        if self.session < 1 {
            return Err("session must be >= 1".into());
        }
        if self.trials < 1 {
            return Err("trials must be >= 1".into());
        }
        if !(self.rest_pre >= 0.0 && self.rest_post >= 0.0) {
            return Err("rest durations must be >= 0".into());
        }
        if self.scramble_len < 1 {
            return Err("scramble_len must be >= 1".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stream {
    pub name: String,
    #[serde(rename = "type")]
    pub stream_type: String,
    pub source_id: String,
}

/// The log's `triggers` object: `{"1": "SESSION_START", ...}` in table order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TriggerNames;

impl Serialize for TriggerNames {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let table = triggers::table();
        let mut map = serializer.serialize_map(Some(table.len()))?;
        for t in table {
            map.serialize_entry(&t.code.to_string(), &t.name)?;
        }
        map.end()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub code: i32,
    pub name: String,
    pub t_wall: f64,
    pub t_lsl: Option<f64>,
}

impl Marker {
    /// `m["t_lsl"] or m["t_wall"]`.
    pub fn t(&self) -> f64 {
        self.t_lsl.unwrap_or(self.t_wall)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrialRecord {
    pub trial: u32,
    pub scramble: String,
    pub dnf: bool,
    pub t_rest_pre: f64,
    pub t_plan: f64,
    pub t_solve: f64,
    pub t_rest_post: f64,
    pub plan_s: f64,
    pub solve_s: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub break_s: Option<f64>,
}

impl TrialRecord {
    pub fn new(trial: u32, scramble: String) -> TrialRecord {
        TrialRecord {
            trial,
            scramble,
            dnf: false,
            t_rest_pre: 0.0,
            t_plan: 0.0,
            t_solve: 0.0,
            t_rest_post: 0.0,
            plan_s: 0.0,
            solve_s: 0.0,
            break_s: None,
        }
    }
}

/// `logs/<base>.json`, keys in Python insertion order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionLog {
    pub subject: u32,
    pub session: u32,
    pub started: String,
    pub params: SessionConfig,
    pub seed: i64,
    pub stream: Stream,
    pub triggers: TriggerNames,
    pub markers: Vec<Marker>,
    pub trials: Vec<TrialRecord>,
    pub completed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
}

/// Everything a window needs to render a session (the old WebSocket `state`
/// message).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub state: State,
    pub trial: u32,
    pub trials_planned: u32,
    pub scramble: String,
    pub dnf_pending: bool,
    pub config: Option<SessionConfig>,
    pub results: Vec<TrialRecord>,
    pub base: String,
    pub started: String,
    pub completed: bool,
    pub error: Option<String>,
    pub advance_mode: AdvanceMode,
}

impl Snapshot {
    pub fn idle(advance_mode: AdvanceMode) -> Snapshot {
        Snapshot {
            state: State::Idle,
            trial: 0,
            trials_planned: 0,
            scramble: String::new(),
            dnf_pending: false,
            config: None,
            results: Vec::new(),
            base: String::new(),
            started: String::new(),
            completed: false,
            error: None,
            advance_mode,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TickPayload {
    pub state: State,
    pub trial: u32,
    pub remaining: Option<f64>,
    pub elapsed: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandReply {
    pub accepted: bool,
    pub reason: String,
}

fn cell_float(v: f64) -> String {
    py_float_repr(v)
}

fn cell_opt_float(v: Option<f64>) -> String {
    v.map(py_float_repr).unwrap_or_default()
}

fn cell_flag(b: bool) -> String {
    if b { "1" } else { "0" }.to_string()
}

/// One row of `data/solves.csv`.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveRow {
    pub subject: u32,
    pub session: u32,
    pub trial: u32,
    pub date: String,
    pub plan_s: f64,
    pub solve_s: f64,
    pub dnf: bool,
    pub break_s: Option<f64>,
    pub scramble: String,
}

impl SolveRow {
    pub const HEADER: [&'static str; 9] = [
        "subject", "session", "trial", "date", "plan_s", "solve_s", "dnf", "break_s", "scramble",
    ];

    pub fn cells(&self) -> Vec<String> {
        vec![
            self.subject.to_string(),
            self.session.to_string(),
            self.trial.to_string(),
            self.date.clone(),
            cell_float(self.plan_s),
            cell_float(self.solve_s),
            cell_flag(self.dnf),
            cell_opt_float(self.break_s),
            self.scramble.clone(),
        ]
    }
}

/// One row of `data/sessions.csv`.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub subject: u32,
    pub session: u32,
    pub date: String,
    pub trials_completed: u32,
    pub trials_planned: u32,
    pub mean_solve_s: Option<f64>,
    pub best_solve_s: Option<f64>,
    pub completed: bool,
    pub log: String,
    pub comment: String,
}

impl SessionRow {
    pub const HEADER: [&'static str; 10] = [
        "subject",
        "session",
        "date",
        "trials_completed",
        "trials_planned",
        "mean_solve_s",
        "best_solve_s",
        "completed",
        "log",
        "comment",
    ];

    pub fn cells(&self) -> Vec<String> {
        vec![
            self.subject.to_string(),
            self.session.to_string(),
            self.date.clone(),
            self.trials_completed.to_string(),
            self.trials_planned.to_string(),
            cell_opt_float(self.mean_solve_s),
            cell_opt_float(self.best_solve_s),
            cell_flag(self.completed),
            self.log.clone(),
            self.comment.clone(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pyfmt::to_py_json;

    #[test]
    fn config_validation_matches_python() {
        let bad = [
            (
                SessionConfig {
                    trials: 0,
                    ..Default::default()
                },
                "trials must be >= 1",
            ),
            (
                SessionConfig {
                    rest_pre: -1.0,
                    ..Default::default()
                },
                "rest durations must be >= 0",
            ),
            (
                SessionConfig {
                    subject: 0,
                    ..Default::default()
                },
                "subject must be >= 1",
            ),
            (
                SessionConfig {
                    session: 0,
                    ..Default::default()
                },
                "session must be >= 1",
            ),
            (
                SessionConfig {
                    scramble_len: 0,
                    ..Default::default()
                },
                "scramble_len must be >= 1",
            ),
        ];
        for (config, message) in bad {
            assert_eq!(config.validate(), Err(message.to_string()));
        }
        assert_eq!(SessionConfig::default().validate(), Ok(()));
    }

    #[test]
    fn config_deserializes_with_python_defaults() {
        let config: SessionConfig =
            serde_json::from_str(r#"{"subject": 3, "no_lsl": true}"#).unwrap();
        assert_eq!(config.subject, 3);
        assert!(config.no_lsl);
        assert_eq!(config.rest_post, 45.0);
        assert_eq!(config.stream_name, "Trigger");
    }

    #[test]
    fn states_serialize_snake_case() {
        assert_eq!(
            serde_json::to_string(&State::RestPre).unwrap(),
            "\"rest_pre\""
        );
        let parsed: AdvanceMode = serde_json::from_str("\"experimenter\"").unwrap();
        assert_eq!(parsed, AdvanceMode::Experimenter);
    }

    #[test]
    fn trial_record_omits_break_s_when_absent() {
        let mut t = TrialRecord::new(2, "R U".into());
        let json = String::from_utf8(to_py_json(&t)).unwrap();
        assert!(!json.contains("break_s"));
        assert!(json.trim_end().ends_with("\"solve_s\": 0.0\n}"));
        t.break_s = Some(12.3);
        let json = String::from_utf8(to_py_json(&t)).unwrap();
        assert!(json.contains("\"solve_s\": 0.0,\n  \"break_s\": 12.3\n}"));
    }

    #[test]
    fn triggers_serialize_as_ordered_string_keys() {
        let json = serde_json::to_string(&TriggerNames).unwrap();
        assert!(json.starts_with(r#"{"1":"SESSION_START","2":"SESSION_END","10":"REST_PRE""#));
        assert!(json.ends_with(r#""60":"DNF","99":"ABORT"}"#));
    }

    #[test]
    fn csv_cells_stringify_like_python() {
        let row = SolveRow {
            subject: 1,
            session: 2,
            trial: 3,
            date: "2026-09-02".into(),
            plan_s: 0.0,
            solve_s: 2.84,
            dnf: true,
            break_s: None,
            scramble: "R U".into(),
        };
        assert_eq!(
            row.cells(),
            vec!["1", "2", "3", "2026-09-02", "0.0", "2.84", "1", "", "R U"]
        );
    }
}
