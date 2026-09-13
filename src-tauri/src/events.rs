//! Single source of truth for Rust -> frontend events. Every emit in the
//! crate goes through [`emit`]; the frontend mirror is `src/lib/ipc/events.ts`.

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::session::{Marker, Snapshot, TickPayload, TrialRecord};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RejectedPayload {
    pub command: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DnfPayload {
    pub trial: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrialCompletedPayload {
    pub trial: TrialRecord,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EndedPayload {
    pub completed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    /// Full snapshot: every transition, DNF flag, trial result, end, and after arming.
    SessionState(Snapshot),
    /// ~5 Hz while live.
    SessionTick(TickPayload),
    SessionMarker(Marker),
    SessionCommandRejected(RejectedPayload),
    SessionDnfFlagged(DnfPayload),
    SessionTrialCompleted(TrialCompletedPayload),
    SessionEnded(EndedPayload),
    /// The control panel was closed while a session is live.
    AppCloseBlocked,
}

impl AppEvent {
    pub fn topic(&self) -> &'static str {
        match self {
            AppEvent::SessionState(_) => "session-state",
            AppEvent::SessionTick(_) => "session-tick",
            AppEvent::SessionMarker(_) => "session-marker",
            AppEvent::SessionCommandRejected(_) => "session-command-rejected",
            AppEvent::SessionDnfFlagged(_) => "session-dnf-flagged",
            AppEvent::SessionTrialCompleted(_) => "session-trial-completed",
            AppEvent::SessionEnded(_) => "session-ended",
            AppEvent::AppCloseBlocked => "app-close-blocked",
        }
    }
}

/// An event sink the session thread owns; tests pass a recording closure.
pub type Emit = Arc<dyn Fn(AppEvent) + Send + Sync>;

/// The only function allowed to call `AppHandle::emit`.
pub fn emit(app: &AppHandle, event: AppEvent) {
    let topic = event.topic();
    let result = match event {
        AppEvent::SessionState(p) => app.emit(topic, p),
        AppEvent::SessionTick(p) => app.emit(topic, p),
        AppEvent::SessionMarker(p) => app.emit(topic, p),
        AppEvent::SessionCommandRejected(p) => app.emit(topic, p),
        AppEvent::SessionDnfFlagged(p) => app.emit(topic, p),
        AppEvent::SessionTrialCompleted(p) => app.emit(topic, p),
        AppEvent::SessionEnded(p) => app.emit(topic, p),
        AppEvent::AppCloseBlocked => app.emit(topic, ()),
    };
    if let Err(e) = result {
        tracing::warn!("emit {topic} failed: {e}");
    }
}

/// [`emit`] with the handle captured.
pub fn emitter(app: &AppHandle) -> Emit {
    let app = app.clone();
    Arc::new(move |event| emit(&app, event))
}

#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};

    use super::{AppEvent, Emit};

    /// An [`Emit`] that records every event.
    pub fn recorder() -> (Emit, Arc<Mutex<Vec<AppEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        (Arc::new(move |e| sink.lock().unwrap().push(e)), events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{AdvanceMode, State};

    pub(crate) fn one_of_each() -> Vec<AppEvent> {
        vec![
            AppEvent::SessionState(Snapshot::idle(AdvanceMode::Both)),
            AppEvent::SessionTick(TickPayload {
                state: State::Plan,
                trial: 1,
                remaining: None,
                elapsed: Some(0.2),
            }),
            AppEvent::SessionMarker(Marker {
                code: 1,
                name: "SESSION_START".into(),
                t_wall: 1.0,
                t_lsl: None,
            }),
            AppEvent::SessionCommandRejected(RejectedPayload {
                command: "advance".into(),
                reason: "x".into(),
            }),
            AppEvent::SessionDnfFlagged(DnfPayload { trial: 1 }),
            AppEvent::SessionTrialCompleted(TrialCompletedPayload {
                trial: TrialRecord::new(1, "R".into()),
            }),
            AppEvent::SessionEnded(EndedPayload {
                completed: true,
                error: None,
            }),
            AppEvent::AppCloseBlocked,
        ]
    }

    #[test]
    fn topics_are_unique_kebab_case() {
        let topics: Vec<&str> = one_of_each().iter().map(AppEvent::topic).collect();
        let mut unique = topics.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), topics.len());
        assert!(topics
            .iter()
            .all(|t| t.chars().all(|c| c.is_ascii_lowercase() || c == '-')));
    }

    #[test]
    fn payloads_keep_the_websocket_field_names() {
        let ended = serde_json::to_value(EndedPayload {
            completed: false,
            error: Some("boom".into()),
        })
        .unwrap();
        assert_eq!(
            ended,
            serde_json::json!({"completed": false, "error": "boom"})
        );
        let tick = serde_json::to_value(TickPayload {
            state: State::RestPre,
            trial: 2,
            remaining: Some(12.3),
            elapsed: None,
        })
        .unwrap();
        assert_eq!(
            tick,
            serde_json::json!({"state": "rest_pre", "trial": 2, "remaining": 12.3, "elapsed": null})
        );
    }

    #[test]
    fn typescript_events_table_matches_the_rust_topics() {
        let ts_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/ipc/events.ts");
        let ts = std::fs::read_to_string(ts_path)
            .unwrap_or_else(|e| panic!("cannot read {ts_path}: {e}"));
        let table = ts
            .split_once("export const EVENTS = {")
            .expect("events.ts declares `export const EVENTS = {`")
            .1
            .split_once('}')
            .expect("the EVENTS literal is terminated")
            .0;
        let mut ts_topics: Vec<&str> = table.split('"').skip(1).step_by(2).collect();
        let mut rust_topics: Vec<&str> = one_of_each().iter().map(AppEvent::topic).collect();
        ts_topics.sort_unstable();
        rust_topics.sort_unstable();
        assert_eq!(
            ts_topics, rust_topics,
            "src/lib/ipc/events.ts EVENTS drifted from AppEvent::topic()"
        );
    }
}
