//! The session thread. Owns the engine, the marker sink and the store; waits
//! on the command channel until the next deadline or tick, steps the engine,
//! and executes its effects in order. Commands are validated on this thread,
//! so the state machine has one owner and no lock.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::Local;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};

use super::beeper::Beeper;
use super::engine::{Command, Control, Effect, Effects, Engine, Started};
use super::sink::{MarkerSink, SinkFactory};
use super::state::RunHandle;
use super::store::Store;
use super::{AdvanceMode, CommandReply, Marker, SessionConfig, Snapshot};
use crate::error::LogErr;
use crate::events::{
    AppEvent, DnfPayload, Emit, EndedPayload, RejectedPayload, TrialCompletedPayload,
};
use crate::utils::thread::{panic_message, spawn_logged};

/// A command from the IPC layer and where its reply goes.
pub struct Request {
    pub command: Command,
    pub reply: Sender<CommandReply>,
}

pub struct StartRequest {
    pub config: SessionConfig,
    pub advance_mode: AdvanceMode,
    pub store: Store,
    pub beeper: Arc<dyn Beeper>,
    pub started: Started,
    pub dwell_s: f64,
}

/// A session that armed: its handle, its `configured` snapshot, its thread.
pub struct Armed {
    pub run: RunHandle,
    pub snapshot: Snapshot,
    pub join: JoinHandle<()>,
}

/// Arm a session. Returns only after the session thread has built the marker
/// sink: an `Err` (e.g. the LSL outlet could not open) means nothing is armed.
pub fn spawn(req: StartRequest, sinks: SinkFactory, emit: Emit) -> Result<Armed, String> {
    let engine = Engine::new(
        req.config.clone(),
        req.advance_mode,
        req.started,
        req.dwell_s,
    );
    let (tx, rx) = crossbeam_channel::unbounded::<Request>();
    let run = RunHandle::new(Snapshot::idle(req.advance_mode), tx);
    let (armed_tx, armed_rx) = crossbeam_channel::bounded::<Result<Snapshot, String>>(1);
    let thread_run = run.clone();
    let name = format!("session-{}", engine.base());
    let join = spawn_logged(&name, move || {
        run_session(engine, req, sinks, emit, rx, thread_run, armed_tx)
    });
    match armed_rx.recv() {
        Ok(Ok(snapshot)) => Ok(Armed {
            run,
            snapshot,
            join,
        }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err("the session thread exited while arming".into()),
    }
}

fn run_session(
    mut engine: Engine,
    req: StartRequest,
    sinks: SinkFactory,
    emit: Emit,
    rx: Receiver<Request>,
    run: RunHandle,
    armed: Sender<Result<Snapshot, String>>,
) {
    let mut sink = match sinks() {
        Ok(sink) => sink,
        Err(e) => {
            run.finish();
            let _ = armed.send(Err(e));
            return;
        }
    };
    let clock = Instant::now();
    let now = || clock.elapsed().as_secs_f64();
    let base = engine.base().to_string();
    let mut replies: Vec<(u64, Sender<CommandReply>)> = Vec::new();
    let mut next_id: u64 = 0;

    {
        let mut fx = Executor {
            sink: sink.as_mut(),
            store: &req.store,
            beeper: req.beeper.as_ref(),
            emit: emit.as_ref(),
            run: &run,
            base: &base,
            replies: &mut replies,
        };
        engine.start(now(), Local::now().naive_local(), &mut fx);
    }
    let _ = armed.send(Ok(engine.snapshot()));

    while !engine.is_finished() {
        let wait = engine
            .next_wakeup()
            .map_or(Duration::from_millis(200), |t| {
                Duration::from_secs_f64((t - now()).max(0.0))
            });
        let mut requests = Vec::new();
        match rx.recv_timeout(wait) {
            Ok(first) => {
                requests.push(first);
                requests.extend(rx.try_iter());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
        }
        let controls: Vec<Control> = requests
            .into_iter()
            .map(|r| {
                next_id += 1;
                replies.push((next_id, r.reply));
                Control {
                    id: next_id,
                    command: r.command,
                }
            })
            .collect();

        let (t, local) = (now(), Local::now().naive_local());
        let outcome = {
            let mut fx = Executor {
                sink: sink.as_mut(),
                store: &req.store,
                beeper: req.beeper.as_ref(),
                emit: emit.as_ref(),
                run: &run,
                base: &base,
                replies: &mut replies,
            };
            catch_unwind(AssertUnwindSafe(|| {
                engine.step(t, local, controls, &mut fx)
            }))
        };
        if let Err(payload) = outcome {
            let message = format!(
                "session thread panicked: {}",
                panic_message(payload.as_ref())
            );
            tracing::error!("{message}; applying abort semantics");
            let mut fx = Executor {
                sink: sink.as_mut(),
                store: &req.store,
                beeper: req.beeper.as_ref(),
                emit: emit.as_ref(),
                run: &run,
                base: &base,
                replies: &mut replies,
            };
            engine.fail(now(), Local::now().naive_local(), message, &mut fx);
        }
    }
    run.finish();
    tracing::info!("session {base} finished; thread exiting");
    // `sink` drops here, on this thread (the LSL outlet is !Send).
}

struct Executor<'a> {
    sink: &'a mut dyn MarkerSink,
    store: &'a Store,
    beeper: &'a dyn Beeper,
    emit: &'a (dyn Fn(AppEvent) + Send + Sync),
    run: &'a RunHandle,
    base: &'a str,
    replies: &'a mut Vec<(u64, Sender<CommandReply>)>,
}

impl Effects for Executor<'_> {
    fn apply(&mut self, effect: Effect) -> Result<Option<Marker>, String> {
        match effect {
            Effect::SetState(snapshot) | Effect::Republish(snapshot) => {
                self.run.publish(snapshot.clone());
                (self.emit)(AppEvent::SessionState(snapshot));
            }
            Effect::Mark { code, name } => return self.sink.push(code, name).map(Some),
            Effect::MarkerPushed(marker) => (self.emit)(AppEvent::SessionMarker(marker)),
            Effect::SaveJson(log) => self.store.save_json(self.base, &log).log_err("save json")?,
            Effect::Beep(times) => self.beeper.cue(times),
            Effect::Tick(tick) => (self.emit)(AppEvent::SessionTick(tick)),
            Effect::TrialCompleted(trial) => {
                (self.emit)(AppEvent::SessionTrialCompleted(TrialCompletedPayload {
                    trial,
                }))
            }
            Effect::DnfFlagged { trial } => {
                (self.emit)(AppEvent::SessionDnfFlagged(DnfPayload { trial }))
            }
            Effect::Rejected { command, reason } => {
                tracing::info!("rejected {command}: {reason}");
                (self.emit)(AppEvent::SessionCommandRejected(RejectedPayload {
                    command: command.to_string(),
                    reason,
                }));
            }
            Effect::AppendSolve(row) => self.store.append_solve(&row).log_err("append solve")?,
            Effect::AppendSession(row) => {
                self.store.append_session(&row).log_err("append session")?
            }
            Effect::Reply {
                id,
                accepted,
                reason,
            } => {
                if let Some(i) = self.replies.iter().position(|(rid, _)| *rid == id) {
                    let (_, tx) = self.replies.swap_remove(i);
                    let _ = tx.send(CommandReply { accepted, reason });
                }
            }
            Effect::Ended { completed, error } => {
                (self.emit)(AppEvent::SessionEnded(EndedPayload { completed, error }))
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::NaiveDate;

    use super::*;
    use crate::events::testing::recorder;
    use crate::session::beeper::testing::RecordingBeeper;
    use crate::session::sink::testing::RecordingSink;
    use crate::session::store::testing::temp_dir;
    use crate::session::State;

    fn request(tag: &str, beeper: Arc<RecordingBeeper>) -> (StartRequest, std::path::PathBuf) {
        let dir = temp_dir(tag);
        let local = NaiveDate::from_ymd_opt(2026, 9, 13)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        let req = StartRequest {
            config: SessionConfig {
                trials: 1,
                rest_pre: 0.05,
                rest_post: 0.05,
                seed: Some(7),
                no_lsl: true,
                no_beep: true,
                ..SessionConfig::default()
            },
            advance_mode: AdvanceMode::Both,
            store: Store::open(&dir).unwrap(),
            beeper,
            started: Started {
                local,
                epoch_s: 1_789_293_600,
            },
            dwell_s: 0.0,
        };
        (req, dir)
    }

    fn wait_state(run: &RunHandle, state: State) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while run.snapshot().state != state {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {state:?}, at {:?}",
                run.snapshot().state
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn advance(run: &RunHandle, from: State) -> CommandReply {
        run.send(Command::Advance {
            from_state: from.as_str().into(),
        })
        .expect("live session replies")
    }

    #[test]
    fn a_session_runs_to_done_on_its_own_thread() {
        let beeper = Arc::new(RecordingBeeper::default());
        let (req, dir) = request("driver-done", Arc::clone(&beeper));
        let sink = RecordingSink::default();
        let pushed = Arc::clone(&sink.pushed);
        let (emit, events) = recorder();

        let armed = spawn(req, sink.factory(), emit).expect("arms");
        assert_eq!(armed.snapshot.state, State::Configured);
        let run = armed.run.clone();
        assert!(advance(&run, State::Configured).accepted);
        wait_state(&run, State::Plan);
        assert!(advance(&run, State::Plan).accepted);
        wait_state(&run, State::Solve);
        assert!(run.send(Command::Dnf).unwrap().accepted);
        assert!(advance(&run, State::Solve).accepted);
        armed.join.join().unwrap();

        assert!(!run.is_live());
        assert_eq!(run.snapshot().state, State::Done);
        let names: Vec<String> = pushed
            .lock()
            .unwrap()
            .iter()
            .map(|(_, n)| n.clone())
            .collect();
        assert_eq!(
            names,
            [
                "SESSION_START",
                "REST_PRE",
                "PLAN",
                "SOLVE",
                "REST_POST",
                "DNF",
                "SESSION_END"
            ]
        );
        assert_eq!(*beeper.cues.lock().unwrap(), vec![1, 2]);

        let log = fs::read_to_string(
            dir.join("logs")
                .join(format!("{}.json", run.snapshot().base)),
        )
        .unwrap();
        assert!(log.contains("\"completed\": true"));
        assert!(log.contains("\"t_lsl\": 2.0"), "t_lsl from the sink");
        let sessions = fs::read_to_string(dir.join("data").join("sessions.csv")).unwrap();
        assert_eq!(sessions.lines().count(), 2);

        let events = events.lock().unwrap();
        assert!(events
            .iter()
            .any(|e| matches!(e, AppEvent::SessionDnfFlagged(DnfPayload { trial: 1 }))));
        assert!(events.iter().any(|e| matches!(e, AppEvent::SessionTick(_))));
        assert!(matches!(
            events
                .iter()
                .rev()
                .find(|e| matches!(e, AppEvent::SessionEnded(_))),
            Some(AppEvent::SessionEnded(EndedPayload {
                completed: true,
                error: None
            }))
        ));
        assert_eq!(
            run.send(Command::Abort),
            None,
            "no replies once the thread is gone"
        );
    }

    #[test]
    fn a_sink_that_cannot_open_refuses_to_arm() {
        let (req, dir) = request("driver-refuse", Arc::new(RecordingBeeper::default()));
        let (emit, events) = recorder();
        let factory: SinkFactory = Box::new(|| Err("could not create LSL outlet: test".into()));
        let err = spawn(req, factory, emit).err().expect("refused");
        assert_eq!(err, "could not create LSL outlet: test");
        assert!(events.lock().unwrap().is_empty());
        assert_eq!(fs::read_dir(dir.join("logs")).unwrap().count(), 0);
    }

    #[test]
    fn rejections_are_replied_and_emitted() {
        let (req, _dir) = request("driver-reject", Arc::new(RecordingBeeper::default()));
        let (emit, events) = recorder();
        let armed = spawn(req, RecordingSink::default().factory(), emit).unwrap();
        let reply = advance(&armed.run, State::Solve);
        assert_eq!(
            reply.reason,
            "stale state: got 'solve', current is 'configured'"
        );
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, AppEvent::SessionCommandRejected(p) if p.command == "advance")));
        assert!(armed.run.send(Command::Abort).unwrap().accepted);
        armed.join.join().unwrap();
        assert_eq!(armed.run.snapshot().state, State::Aborted);
    }

    #[test]
    fn a_panic_in_the_sink_applies_abort_semantics() {
        let (req, dir) = request("driver-panic", Arc::new(RecordingBeeper::default()));
        let sink = RecordingSink {
            panic_on: Some(2), // REST_PRE
            ..RecordingSink::default()
        };
        let pushed = Arc::clone(&sink.pushed);
        let (emit, events) = recorder();
        let armed = spawn(req, sink.factory(), emit).unwrap();
        advance(&armed.run, State::Configured);
        armed.join.join().unwrap();

        assert_eq!(armed.run.snapshot().state, State::Aborted);
        let names: Vec<String> = pushed
            .lock()
            .unwrap()
            .iter()
            .map(|(_, n)| n.clone())
            .collect();
        assert_eq!(names, ["SESSION_START", "REST_PRE", "ABORT"]);
        let ended = events
            .lock()
            .unwrap()
            .iter()
            .find_map(|e| match e {
                AppEvent::SessionEnded(p) => Some(p.clone()),
                _ => None,
            })
            .unwrap();
        assert!(!ended.completed);
        assert!(ended.error.unwrap().contains("sink exploded on push 2"));
        assert_eq!(
            fs::read_to_string(dir.join("data").join("sessions.csv"))
                .unwrap()
                .lines()
                .count(),
            2
        );
    }

    #[test]
    fn replies_arrive_while_a_timed_block_waits() {
        let beeper = Arc::new(RecordingBeeper::default());
        let (mut req, _dir) = request("driver-timed", beeper);
        req.config.rest_pre = 30.0;
        let (emit, _events) = recorder();
        let armed = spawn(req, RecordingSink::default().factory(), emit).unwrap();
        advance(&armed.run, State::Configured);
        wait_state(&armed.run, State::RestPre);
        let started = Instant::now();
        let reply = armed.run.send(Command::Abort).unwrap();
        assert!(reply.accepted);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the thread wakes for commands"
        );
        armed.join.join().unwrap();
        assert_eq!(armed.run.snapshot().state, State::Aborted);
    }
}
