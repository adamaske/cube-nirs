//! Thin `#[tauri::command]` adapters over [`SessionState`], the store and the
//! session thread. No session logic lives here.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Local;
use serde::Serialize;
use tauri::{AppHandle, State};

use super::beeper::{AudioDevice, Beeper, NullBeeper};
use super::driver::{self, StartRequest};
use super::engine::{Command, Started, MIN_DWELL_S};
use super::sink::{null_factory, SinkFactory};
use super::state::{advance_gate, offline_reply, SavedConfig, SessionState};
use super::store::{CsvRow, Store};
use super::{AdvanceMode, AdvanceSource, CommandReply, SessionConfig, Snapshot};
use crate::error::AppError;
use crate::events::{self, AppEvent, RejectedPayload};
use crate::subject_window::{self, MonitorInfo, SubjectWindowStatus};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectDirInfo {
    pub path: Option<String>,
    pub writable: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LslStatus {
    pub available: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioStatus {
    pub device: Option<AudioDevice>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionsList {
    pub sessions: Vec<CsvRow>,
    pub solves: Vec<CsvRow>,
}

pub fn project_info(dir: Option<PathBuf>) -> ProjectDirInfo {
    match dir {
        None => ProjectDirInfo {
            path: None,
            writable: false,
            error: Some("Choose a project directory.".into()),
        },
        Some(dir) => match Store::open(&dir) {
            Ok(store) => ProjectDirInfo {
                path: Some(store.root().display().to_string()),
                writable: true,
                error: None,
            },
            Err(e) => ProjectDirInfo {
                path: Some(dir.display().to_string()),
                writable: false,
                error: Some(e),
            },
        },
    }
}

fn store(state: &SessionState) -> Result<Store, AppError> {
    let dir = state
        .project_dir()
        .ok_or_else(|| AppError::msg("Choose a project directory first."))?;
    Ok(Store::open(&dir)?)
}

fn command_name(command: &Command) -> &'static str {
    match command {
        Command::Advance { .. } => "advance",
        Command::Dnf => "dnf",
        Command::Abort => "abort",
    }
}

fn rejected(app: &AppHandle, command: &str, reason: String) -> CommandReply {
    events::emit(
        app,
        AppEvent::SessionCommandRejected(RejectedPayload {
            command: command.into(),
            reason: reason.clone(),
        }),
    );
    CommandReply {
        accepted: false,
        reason,
    }
}

fn send(app: &AppHandle, state: &SessionState, command: Command) -> CommandReply {
    let run = state.run();
    if let Some(reply) = run.as_ref().and_then(|r| r.send(command.clone())) {
        return reply;
    }
    let last = run.map(|r| r.snapshot());
    let reply = offline_reply(&command, last.as_ref());
    rejected(app, command_name(&command), reply.reason)
}

fn sink_factory(config: &SessionConfig) -> Result<SinkFactory, AppError> {
    if config.no_lsl {
        return Ok(null_factory());
    }
    #[cfg(feature = "streaming")]
    {
        Ok(super::outlet::lsl_factory(
            config.stream_name.clone(),
            config.stream_type.clone(),
            config.source_id.clone(),
        ))
    }
    #[cfg(not(feature = "streaming"))]
    {
        Err(AppError::msg(
            "This build has no LSL support. Tick \"no LSL\" for a dry run.",
        ))
    }
}

#[tauri::command]
pub fn project_dir_get(state: State<'_, SessionState>) -> ProjectDirInfo {
    project_info(state.project_dir())
}

#[tauri::command]
pub fn project_dir_set(
    path: String,
    state: State<'_, SessionState>,
) -> Result<ProjectDirInfo, AppError> {
    let store = Store::open(&PathBuf::from(&path))?;
    state.set_project_dir(store.root().to_path_buf())?;
    Ok(project_info(Some(store.root().to_path_buf())))
}

#[tauri::command]
pub fn config_get(state: State<'_, SessionState>) -> SavedConfig {
    state.saved_config()
}

#[tauri::command(rename_all = "snake_case")]
pub fn config_set(
    config: SessionConfig,
    advance_mode: AdvanceMode,
    state: State<'_, SessionState>,
) -> Result<SavedConfig, AppError> {
    let saved = SavedConfig {
        config,
        advance_mode,
    };
    state.set_saved_config(saved.clone())?;
    Ok(saved)
}

#[tauri::command]
pub fn next_session_number(subject: u32, state: State<'_, SessionState>) -> Result<u32, AppError> {
    Ok(store(&state)?.next_session_number(subject)?)
}

#[tauri::command]
pub fn lsl_status() -> LslStatus {
    if cfg!(feature = "streaming") {
        LslStatus {
            available: true,
            error: None,
        }
    } else {
        LslStatus {
            available: false,
            error: Some("built without the streaming feature".into()),
        }
    }
}

#[tauri::command]
pub fn audio_status(state: State<'_, SessionState>) -> AudioStatus {
    AudioStatus {
        device: state.audio_device(),
    }
}

/// Arm a session. Async so the up-to-2-s device open and outlet creation
/// never block the main thread.
#[tauri::command(rename_all = "snake_case")]
pub async fn session_start(
    app: AppHandle,
    state: State<'_, SessionState>,
    config: SessionConfig,
    advance_mode: AdvanceMode,
) -> Result<Snapshot, AppError> {
    config
        .validate()
        .map_err(|e| AppError::msg(format!("invalid config: {e}")))?;
    let _arming = state
        .try_arm()
        .ok_or_else(|| AppError::msg("a session is already being armed"))?;
    if state.is_live() {
        return Err(AppError::msg("a session is already running"));
    }
    let store = store(&state)?;
    let beeper: Arc<dyn Beeper> = if config.no_beep {
        Arc::new(NullBeeper)
    } else {
        state.beeper()
    };
    let sinks = sink_factory(&config)?;
    let now = Local::now();
    let req = StartRequest {
        config,
        advance_mode,
        store,
        beeper,
        started: Started {
            local: now.naive_local(),
            epoch_s: now.timestamp(),
        },
        dwell_s: MIN_DWELL_S,
    };
    let armed = driver::spawn(req, sinks, events::emitter(&app))?;
    state.install_run(armed.run);
    events::emit(&app, AppEvent::SessionState(armed.snapshot.clone()));
    Ok(armed.snapshot)
}

#[tauri::command(rename_all = "snake_case")]
pub fn session_advance(
    app: AppHandle,
    state: State<'_, SessionState>,
    from_state: String,
    source: AdvanceSource,
) -> CommandReply {
    if let Some(run) = state.run().filter(|r| r.is_live()) {
        if let Err(reason) = advance_gate(run.snapshot().advance_mode, source) {
            return rejected(&app, "advance", reason);
        }
    }
    send(&app, &state, Command::Advance { from_state })
}

#[tauri::command]
pub fn session_dnf(app: AppHandle, state: State<'_, SessionState>) -> CommandReply {
    send(&app, &state, Command::Dnf)
}

#[tauri::command]
pub fn session_abort(app: AppHandle, state: State<'_, SessionState>) -> CommandReply {
    send(&app, &state, Command::Abort)
}

#[tauri::command]
pub fn session_snapshot(state: State<'_, SessionState>) -> Snapshot {
    state.snapshot()
}

#[tauri::command]
pub fn sessions_list(state: State<'_, SessionState>) -> Result<SessionsList, AppError> {
    let store = store(&state)?;
    Ok(SessionsList {
        sessions: store.list_sessions()?,
        solves: store.list_solves()?,
    })
}

#[tauri::command]
pub fn session_log(
    base: String,
    state: State<'_, SessionState>,
) -> Result<serde_json::Value, AppError> {
    Ok(store(&state)?.read_log(&base)?)
}

#[tauri::command]
pub fn monitors_list(app: AppHandle) -> Result<Vec<MonitorInfo>, AppError> {
    Ok(subject_window::monitors(&app)?)
}

/// Async: creating a window from a sync command deadlocks on Windows.
#[tauri::command]
pub async fn subject_window_show(
    app: AppHandle,
    monitor: Option<usize>,
) -> Result<SubjectWindowStatus, AppError> {
    Ok(subject_window::show(&app, monitor)?)
}

#[tauri::command]
pub async fn subject_window_hide(app: AppHandle) -> Result<SubjectWindowStatus, AppError> {
    Ok(subject_window::hide(&app)?)
}

/// The control panel's "abort and quit": abort a live session, wait for its
/// files (2 s cap), exit.
#[tauri::command]
pub async fn app_quit(app: AppHandle, state: State<'_, SessionState>) -> Result<(), AppError> {
    state.shutdown(Duration::from_secs(2));
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::store::testing::temp_dir;

    #[test]
    fn project_info_reports_missing_and_writable_dirs() {
        assert_eq!(
            project_info(None).error.as_deref(),
            Some("Choose a project directory.")
        );
        let dir = temp_dir("commands-project");
        let info = project_info(Some(dir.clone()));
        assert!(info.writable, "{info:?}");
        assert_eq!(
            info.path,
            Some(dir.canonicalize().unwrap().display().to_string())
        );
        let missing = project_info(Some(dir.join("nope")));
        assert!(!missing.writable);
        assert!(missing.error.unwrap().contains("does not exist"));
    }

    #[test]
    fn dry_run_needs_no_lsl() {
        let config = SessionConfig {
            no_lsl: true,
            ..SessionConfig::default()
        };
        let mut sink = sink_factory(&config).unwrap()().unwrap();
        assert_eq!(sink.push(1, "SESSION_START").unwrap().t_lsl, None);
    }
}
