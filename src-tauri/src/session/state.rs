//! Managed state: the project directory, the saved form values, the beeper
//! (created at the first arm, reused), and the handle of the current session.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use serde::{Deserialize, Serialize};

use super::beeper::{AudioDevice, RodioBeeper};
use super::driver::Request;
use super::engine::Command;
use super::{AdvanceMode, AdvanceSource, CommandReply, SessionConfig, Snapshot};

const PROJECT_DIR_FILE: &str = "project_dir.txt";
const CONFIG_FILE: &str = "config.json";

/// The setup form's last values.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedConfig {
    pub config: SessionConfig,
    pub advance_mode: AdvanceMode,
}

/// One armed session as the command layer sees it. A fresh handle per
/// session, so a stale thread can never affect a newer session.
#[derive(Clone)]
pub struct RunHandle {
    live: Arc<AtomicBool>,
    snapshot: Arc<Mutex<Snapshot>>,
    tx: Sender<Request>,
}

impl RunHandle {
    pub fn new(snapshot: Snapshot, tx: Sender<Request>) -> RunHandle {
        RunHandle {
            live: Arc::new(AtomicBool::new(true)),
            snapshot: Arc::new(Mutex::new(snapshot)),
            tx,
        }
    }

    /// The session thread is still running.
    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    pub fn publish(&self, snapshot: Snapshot) {
        *self.snapshot.lock().unwrap() = snapshot;
    }

    /// Called by the session thread as it exits.
    pub fn finish(&self) {
        self.live.store(false, Ordering::Release);
    }

    /// Send a command and wait for the engine's reply. `None` when the
    /// session thread is gone.
    pub fn send(&self, command: Command) -> Option<CommandReply> {
        if !self.is_live() {
            return None;
        }
        let (reply_tx, reply_rx) = crossbeam_channel::bounded(1);
        self.tx
            .send(Request {
                command,
                reply: reply_tx,
            })
            .ok()?;
        reply_rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    /// Wait until the session thread has exited; false on timeout.
    pub fn wait_finished(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while self.is_live() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }
}

/// The reply when no session thread can answer, with the engine's wording.
pub fn offline_reply(command: &Command, last: Option<&Snapshot>) -> CommandReply {
    let Some(snapshot) = last else {
        return CommandReply {
            accepted: false,
            reason: "no session".into(),
        };
    };
    let s = snapshot.state.as_str();
    let reason = match command {
        Command::Advance { .. } => format!("no active block (state={s})"),
        Command::Dnf => format!("DNF only valid during solve (state={s})"),
        Command::Abort => format!("session already over (state={s})"),
    };
    CommandReply {
        accepted: false,
        reason,
    }
}

/// The advance-source filter the Python supervisor applied.
pub fn advance_gate(mode: AdvanceMode, source: AdvanceSource) -> Result<(), String> {
    if mode == AdvanceMode::Both || mode.as_str() == source.as_str() {
        Ok(())
    } else {
        Err(format!(
            "advance from '{}' disabled (mode={})",
            source.as_str(),
            mode.as_str()
        ))
    }
}

/// Debug builds fall back to the repo root so `tauri dev` needs no setup;
/// release builds never guess.
pub fn default_project_dir(saved: Option<PathBuf>) -> Option<PathBuf> {
    saved.or_else(|| {
        if cfg!(debug_assertions) {
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".."))
        } else {
            None
        }
    })
}

pub fn read_project_dir(config_dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(config_dir.join(PROJECT_DIR_FILE)).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

pub fn write_project_dir(config_dir: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(config_dir)
        .map_err(|e| format!("Cannot create {}: {e}", config_dir.display()))?;
    fs::write(config_dir.join(PROJECT_DIR_FILE), dir.display().to_string())
        .map_err(|e| format!("Cannot remember the project directory: {e}"))
}

pub fn read_saved_config(config_dir: &Path) -> SavedConfig {
    fs::read_to_string(config_dir.join(CONFIG_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn write_saved_config(config_dir: &Path, saved: &SavedConfig) -> Result<(), String> {
    fs::create_dir_all(config_dir)
        .map_err(|e| format!("Cannot create {}: {e}", config_dir.display()))?;
    let text = serde_json::to_string_pretty(saved).map_err(|e| e.to_string())?;
    fs::write(config_dir.join(CONFIG_FILE), text)
        .map_err(|e| format!("Cannot save the form values: {e}"))
}

#[derive(Default)]
pub struct SessionState {
    inner: Mutex<Inner>,
    /// Held for the whole of `session_start`, so two overlapping starts can
    /// never both pass the live check and install competing runs.
    arming: Mutex<()>,
}

#[derive(Default)]
struct Inner {
    config_dir: Option<PathBuf>,
    project_dir: Option<PathBuf>,
    saved: SavedConfig,
    beeper: Option<Arc<RodioBeeper>>,
    run: Option<RunHandle>,
}

impl SessionState {
    /// Read the persisted settings from `<app_config_dir>`.
    pub fn load(&self, config_dir: PathBuf) {
        let mut inner = self.inner.lock().unwrap();
        inner.project_dir = default_project_dir(read_project_dir(&config_dir));
        inner.saved = read_saved_config(&config_dir);
        inner.config_dir = Some(config_dir);
    }

    pub fn project_dir(&self) -> Option<PathBuf> {
        self.inner.lock().unwrap().project_dir.clone()
    }

    pub fn set_project_dir(&self, dir: PathBuf) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(config_dir) = &inner.config_dir {
            write_project_dir(config_dir, &dir)?;
        }
        inner.project_dir = Some(dir);
        Ok(())
    }

    pub fn saved_config(&self) -> SavedConfig {
        self.inner.lock().unwrap().saved.clone()
    }

    pub fn set_saved_config(&self, saved: SavedConfig) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(config_dir) = &inner.config_dir {
            write_saved_config(config_dir, &saved)?;
        }
        inner.saved = saved;
        Ok(())
    }

    /// The app-lifetime beeper; opens the audio device on first use.
    pub fn beeper(&self) -> Arc<RodioBeeper> {
        let mut inner = self.inner.lock().unwrap();
        Arc::clone(
            inner
                .beeper
                .get_or_insert_with(|| Arc::new(RodioBeeper::arm())),
        )
    }

    /// `None` until a session with audio has been armed.
    pub fn audio_device(&self) -> Option<AudioDevice> {
        self.inner
            .lock()
            .unwrap()
            .beeper
            .as_ref()
            .map(|b| b.device())
    }

    pub fn run(&self) -> Option<RunHandle> {
        self.inner.lock().unwrap().run.clone()
    }

    pub fn is_live(&self) -> bool {
        self.run().is_some_and(|r| r.is_live())
    }

    /// The arming lock, or `None` when another start is in progress.
    pub fn try_arm(&self) -> Option<std::sync::MutexGuard<'_, ()>> {
        self.arming.try_lock().ok()
    }

    pub fn install_run(&self, run: RunHandle) {
        self.inner.lock().unwrap().run = Some(run);
    }

    /// The current snapshot, or an idle one carrying the saved advance mode.
    pub fn snapshot(&self) -> Snapshot {
        match self.run() {
            Some(run) => run.snapshot(),
            None => Snapshot::idle(self.saved_config().advance_mode),
        }
    }

    /// Abort a live session and wait up to `timeout` for it to save and exit.
    pub fn shutdown(&self, timeout: Duration) {
        if let Some(run) = self.run().filter(RunHandle::is_live) {
            tracing::warn!("exit requested during a live session: aborting");
            let _ = run.send(Command::Abort);
            if !run.wait_finished(timeout) {
                tracing::error!("session thread did not finish within {timeout:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::store::testing::temp_dir;
    use crate::session::State;

    #[test]
    fn only_one_start_can_arm_at_a_time() {
        let state = SessionState::default();
        let first = state.try_arm();
        assert!(first.is_some());
        assert!(state.try_arm().is_none());
        drop(first);
        assert!(state.try_arm().is_some());
    }

    #[test]
    fn advance_gate_matches_the_python_supervisor() {
        assert_eq!(
            advance_gate(AdvanceMode::Both, AdvanceSource::Subject),
            Ok(())
        );
        assert_eq!(
            advance_gate(AdvanceMode::Subject, AdvanceSource::Subject),
            Ok(())
        );
        assert_eq!(
            advance_gate(AdvanceMode::Experimenter, AdvanceSource::Subject),
            Err("advance from 'subject' disabled (mode=experimenter)".to_string())
        );
    }

    #[test]
    fn offline_replies_use_the_engine_wording() {
        assert_eq!(offline_reply(&Command::Dnf, None).reason, "no session");
        let done = Snapshot {
            state: State::Done,
            ..Snapshot::idle(AdvanceMode::Both)
        };
        let advance = Command::Advance {
            from_state: "break".into(),
        };
        assert_eq!(
            offline_reply(&advance, Some(&done)).reason,
            "no active block (state=done)"
        );
        assert_eq!(
            offline_reply(&Command::Abort, Some(&done)).reason,
            "session already over (state=done)"
        );
        assert!(!offline_reply(&Command::Abort, Some(&done)).accepted);
    }

    #[test]
    fn settings_round_trip_through_the_config_dir() {
        let dir = temp_dir("state-settings");
        assert_eq!(read_project_dir(&dir), None);
        assert_eq!(read_saved_config(&dir), SavedConfig::default());

        let state = SessionState::default();
        state.load(dir.clone());
        state
            .set_project_dir(PathBuf::from("/data/cube-nirs"))
            .unwrap();
        let saved = SavedConfig {
            config: SessionConfig {
                subject: 4,
                ..SessionConfig::default()
            },
            advance_mode: AdvanceMode::Experimenter,
        };
        state.set_saved_config(saved.clone()).unwrap();

        let reloaded = SessionState::default();
        reloaded.load(dir);
        assert_eq!(
            reloaded.project_dir(),
            Some(PathBuf::from("/data/cube-nirs"))
        );
        assert_eq!(reloaded.saved_config(), saved);
        assert_eq!(reloaded.snapshot().advance_mode, AdvanceMode::Experimenter);
        assert!(!reloaded.is_live());
    }

    #[test]
    fn debug_builds_default_to_the_repo_root() {
        let saved = PathBuf::from("/x");
        assert_eq!(default_project_dir(Some(saved.clone())), Some(saved));
        if cfg!(debug_assertions) {
            assert!(default_project_dir(None).unwrap().ends_with(".."));
        } else {
            assert_eq!(default_project_dir(None), None);
        }
    }
}
