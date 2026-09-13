//! The session engine: a pure state machine. The driver calls
//! [`Engine::step`] with a clock reading and the commands that arrived; the
//! engine hands every side effect, in the order `app/server/engine.py`
//! performed it, to an [`Effects`] executor. The executor answers only one
//! thing back: the stamped [`Marker`] for an [`Effect::Mark`]. No clock,
//! file, outlet or audio lives here.

use chrono::NaiveDateTime;

use super::{
    AdvanceMode, Marker, SessionConfig, SessionLog, SessionRow, Snapshot, SolveRow, State, Stream,
    TickPayload, TrialRecord, TriggerNames,
};
use crate::pyfmt::{py_isoformat, py_round, py_sum};
use crate::scramble;
use crate::triggers;

/// Tick cadence (~5 Hz).
pub const TICK_INTERVAL: f64 = 0.2;
/// Double-advance guard.
pub const MIN_DWELL_S: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Advance { from_state: String },
    Dnf,
    Abort,
}

/// A command plus the id its [`Effect::Reply`] carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub id: u64,
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A transition: publish the snapshot (`session-state`).
    SetState(Snapshot),
    /// Not a transition, but the snapshot changed (DNF flag, results, end).
    Republish(Snapshot),
    /// Push this marker now; the executor returns the stamped marker.
    Mark {
        code: i32,
        name: &'static str,
    },
    /// Emit `session-marker`.
    MarkerPushed(Marker),
    /// Write `logs/<base>.json`.
    SaveJson(Box<SessionLog>),
    /// Audio cue, `times` tones back to back.
    Beep(u8),
    Tick(TickPayload),
    TrialCompleted(TrialRecord),
    DnfFlagged {
        trial: u32,
    },
    Rejected {
        command: &'static str,
        reason: String,
    },
    AppendSolve(SolveRow),
    AppendSession(SessionRow),
    Reply {
        id: u64,
        accepted: bool,
        reason: String,
    },
    Ended {
        completed: bool,
        error: Option<String>,
    },
}

/// Executes effects. `Mark` must return `Ok(Some(marker))`; everything else
/// returns `Ok(None)`. An `Err` applies abort semantics with that error.
pub trait Effects {
    fn apply(&mut self, effect: Effect) -> Result<Option<Marker>, String>;
}

/// When the session was armed: naive local time and its Unix seconds.
#[derive(Debug, Clone, Copy)]
pub struct Started {
    pub local: NaiveDateTime,
    pub epoch_s: i64,
}

pub struct Engine {
    config: SessionConfig,
    advance_mode: AdvanceMode,
    dwell_s: f64,
    base: String,
    seed: i64,
    date: String,
    date_minute: String,
    log: SessionLog,
    state: State,
    state_entered: f64,
    trial_i: u32,
    scramble: String,
    current: TrialRecord,
    deadline: f64,
    next_tick: f64,
    advance_pending: bool,
    dnf_pending: bool,
    abort_pending: bool,
    session_started: bool,
    error: Option<String>,
    finished: bool,
}

impl Engine {
    pub fn new(
        config: SessionConfig,
        advance_mode: AdvanceMode,
        started: Started,
        dwell_s: f64,
    ) -> Engine {
        let seed = config.seed.unwrap_or(started.epoch_s);
        let base = format!(
            "sub-{:02}_ses-{:02}_{}",
            config.subject,
            config.session,
            started.local.format("%Y%m%d_%H%M%S")
        );
        let scramble = scramble::generate(config.scramble_len, seed);
        let log = SessionLog {
            subject: config.subject,
            session: config.session,
            started: py_isoformat(started.local),
            params: config.clone(),
            seed,
            stream: Stream {
                name: config.stream_name.clone(),
                stream_type: config.stream_type.clone(),
                source_id: config.source_id.clone(),
            },
            triggers: TriggerNames,
            markers: Vec::new(),
            trials: Vec::new(),
            completed: false,
            ended: None,
        };
        Engine {
            date: started.local.format("%Y-%m-%d").to_string(),
            date_minute: started.local.format("%Y-%m-%d %H:%M").to_string(),
            current: TrialRecord::new(0, scramble.clone()),
            config,
            advance_mode,
            dwell_s,
            base,
            seed,
            log,
            state: State::Idle,
            state_entered: 0.0,
            trial_i: 0,
            scramble,
            deadline: 0.0,
            next_tick: 0.0,
            advance_pending: false,
            dnf_pending: false,
            abort_pending: false,
            session_started: false,
            error: None,
            finished: false,
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    pub fn log(&self) -> &SessionLog {
        &self.log
    }

    /// True once `Ended` has been emitted.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            state: self.state,
            trial: self.trial_i,
            trials_planned: self.config.trials,
            scramble: self.scramble.clone(),
            dnf_pending: self.dnf_pending,
            config: Some(self.config.clone()),
            results: self.log.trials.clone(),
            base: self.base.clone(),
            started: self.log.started.clone(),
            completed: self.log.completed,
            error: self.error.clone(),
            advance_mode: self.advance_mode,
        }
    }

    /// The clock reading at which `step` next has work without a command.
    pub fn next_wakeup(&self) -> Option<f64> {
        if self.finished || self.state == State::Idle {
            None
        } else if self.state.is_timed() {
            Some(self.next_tick.min(self.deadline))
        } else {
            Some(self.next_tick)
        }
    }

    /// Enter `configured` (the first scramble is on screen).
    pub fn start(&mut self, now: f64, local: NaiveDateTime, fx: &mut dyn Effects) {
        if self.state != State::Idle {
            return;
        }
        let result = self
            .set_state(State::Configured, now, fx)
            .and_then(|()| self.tick_if_due(now, fx));
        if let Err(e) = result {
            self.finish_aborted(Some(e), now, local, fx);
        }
    }

    /// Validate and apply `controls` in order, then run the block flow at `now`.
    pub fn step(
        &mut self,
        now: f64,
        local: NaiveDateTime,
        controls: Vec<Control>,
        fx: &mut dyn Effects,
    ) {
        if let Err(e) = self.step_inner(now, local, controls, fx) {
            self.finish_aborted(Some(e), now, local, fx);
        }
    }

    /// Abort semantics after a panic outside the engine's own error paths.
    pub fn fail(&mut self, now: f64, local: NaiveDateTime, error: String, fx: &mut dyn Effects) {
        self.finish_aborted(Some(error), now, local, fx);
    }

    fn step_inner(
        &mut self,
        now: f64,
        local: NaiveDateTime,
        controls: Vec<Control>,
        fx: &mut dyn Effects,
    ) -> Result<(), String> {
        for control in controls {
            let (accepted, reason) = self.handle(control.command, now, fx)?;
            fx.apply(Effect::Reply {
                id: control.id,
                accepted,
                reason,
            })?;
        }
        if self.finished || self.state == State::Idle {
            return Ok(());
        }
        if self.abort_pending {
            self.finish_aborted(None, now, local, fx);
            return Ok(());
        }
        loop {
            let block_over = if self.state.is_self_paced() {
                self.advance_pending
            } else if self.state.is_timed() {
                now >= self.deadline
            } else {
                false
            };
            if !block_over || self.finished {
                break;
            }
            self.advance_pending = false;
            let elapsed = now - self.state_entered;
            self.end_block(now, local, elapsed, fx)?;
        }
        if !self.finished {
            self.tick_if_due(now, fx)?;
        }
        Ok(())
    }

    fn handle(
        &mut self,
        command: Command,
        now: f64,
        fx: &mut dyn Effects,
    ) -> Result<(bool, String), String> {
        let s = self.state.as_str();
        match command {
            Command::Advance { from_state } => {
                if matches!(self.state, State::Idle | State::Done | State::Aborted) {
                    return self.reject(fx, "advance", format!("no active block (state={s})"));
                }
                if from_state != s {
                    return self.reject(
                        fx,
                        "advance",
                        format!("stale state: got '{from_state}', current is '{s}'"),
                    );
                }
                if !self.state.is_self_paced() {
                    return self.reject(fx, "advance", format!("'{s}' is a timed block"));
                }
                if self.advance_pending {
                    return self.reject(fx, "advance", "advance already pending".into());
                }
                if now - self.state_entered < self.dwell_s {
                    return self.reject(
                        fx,
                        "advance",
                        format!("ignored: '{s}' entered <{:.1}s ago", self.dwell_s),
                    );
                }
                self.advance_pending = true;
                Ok((true, String::new()))
            }
            Command::Dnf => {
                if self.state != State::Solve {
                    return self.reject(
                        fx,
                        "dnf",
                        format!("DNF only valid during solve (state={s})"),
                    );
                }
                if self.advance_pending {
                    return self.reject(fx, "dnf", "solve already ending; DNF not recorded".into());
                }
                if !self.dnf_pending {
                    self.dnf_pending = true;
                    fx.apply(Effect::DnfFlagged {
                        trial: self.trial_i,
                    })?;
                    fx.apply(Effect::Republish(self.snapshot()))?;
                }
                Ok((true, String::new()))
            }
            Command::Abort => {
                if self.state.is_over() {
                    return self.reject(fx, "abort", format!("session already over (state={s})"));
                }
                self.abort_pending = true;
                Ok((true, String::new()))
            }
        }
    }

    fn reject(
        &mut self,
        fx: &mut dyn Effects,
        command: &'static str,
        reason: String,
    ) -> Result<(bool, String), String> {
        fx.apply(Effect::Rejected {
            command,
            reason: reason.clone(),
        })?;
        Ok((false, reason))
    }

    /// What `engine.py::_run` does between the end of one block and the start
    /// of the next.
    fn end_block(
        &mut self,
        now: f64,
        local: NaiveDateTime,
        elapsed: f64,
        fx: &mut dyn Effects,
    ) -> Result<(), String> {
        match self.state {
            State::Configured => {
                self.session_started = true;
                self.mark("SESSION_START", fx)?;
                self.begin_trial(1, now, fx)
            }
            State::RestPre => {
                fx.apply(Effect::Beep(1))?;
                self.set_state(State::Plan, now, fx)?;
                let m = self.mark("PLAN", fx)?;
                self.current.t_plan = m.t();
                Ok(())
            }
            State::Plan => {
                self.set_state(State::Solve, now, fx)?;
                let m = self.mark("SOLVE", fx)?;
                self.current.t_solve = m.t();
                self.dnf_pending = false;
                Ok(())
            }
            State::Solve => {
                let dnf = self.dnf_pending;
                self.dnf_pending = false;
                self.set_state(State::RestPost, now, fx)?;
                let m = self.mark("REST_POST", fx)?;
                self.current.t_rest_post = m.t();
                if dnf {
                    self.current.dnf = true;
                    self.mark("DNF", fx)?;
                }
                self.current.plan_s = py_round(self.current.t_solve - self.current.t_plan, 3);
                self.current.solve_s = py_round(self.current.t_rest_post - self.current.t_solve, 3);
                fx.apply(Effect::TrialCompleted(self.current.clone()))?;
                fx.apply(Effect::Republish(self.snapshot()))?;
                self.deadline = now + self.config.rest_post;
                Ok(())
            }
            State::RestPost => {
                let last = self.trial_i >= self.config.trials;
                fx.apply(Effect::Beep(if last { 2 } else { 1 }))?;
                self.log.trials.push(self.current.clone());
                self.save(fx)?;
                if last {
                    self.append_solve(fx)?;
                    self.end_completed(now, local, fx)
                } else {
                    self.scramble = scramble::generate(
                        self.config.scramble_len,
                        self.seed + i64::from(self.trial_i),
                    );
                    self.set_state(State::Break, now, fx)?;
                    self.mark("BREAK", fx)?;
                    Ok(())
                }
            }
            State::Break => {
                if let Some(trial) = self.log.trials.last_mut() {
                    trial.break_s = Some(py_round(elapsed, 1));
                }
                self.save(fx)?;
                self.append_solve(fx)?;
                self.begin_trial(self.trial_i + 1, now, fx)
            }
            State::Idle | State::Done | State::Aborted => Ok(()),
        }
    }

    fn begin_trial(&mut self, trial: u32, now: f64, fx: &mut dyn Effects) -> Result<(), String> {
        self.trial_i = trial;
        self.current = TrialRecord::new(trial, self.scramble.clone());
        self.set_state(State::RestPre, now, fx)?;
        let m = self.mark("REST_PRE", fx)?;
        self.current.t_rest_pre = m.t();
        self.deadline = now + self.config.rest_pre;
        Ok(())
    }

    fn end_completed(
        &mut self,
        now: f64,
        local: NaiveDateTime,
        fx: &mut dyn Effects,
    ) -> Result<(), String> {
        self.mark("SESSION_END", fx)?;
        self.log.completed = true;
        self.set_state(State::Done, now, fx)?;
        self.finalize(local, fx);
        Ok(())
    }

    /// `_finish_aborted` + the `finally` block. Best effort: a failure here is
    /// logged, never raised.
    fn finish_aborted(
        &mut self,
        error: Option<String>,
        now: f64,
        local: NaiveDateTime,
        fx: &mut dyn Effects,
    ) {
        if self.finished {
            return;
        }
        self.error = error;
        if self.session_started {
            if let Err(e) = self.mark("ABORT", fx) {
                tracing::error!("failed to push ABORT marker: {e}");
            }
        }
        if let Err(e) = self.set_state(State::Aborted, now, fx) {
            tracing::error!("failed to publish the aborted state: {e}");
        }
        self.finalize(local, fx);
    }

    fn finalize(&mut self, local: NaiveDateTime, fx: &mut dyn Effects) {
        if self.session_started {
            self.log.ended = Some(py_isoformat(local));
            if let Err(e) = self.save(fx) {
                tracing::error!("final JSON save failed: {e}");
            }
            let solved: Vec<f64> = self
                .log
                .trials
                .iter()
                .filter(|t| !t.dnf)
                .map(|t| t.solve_s)
                .collect();
            let (mean, best) = if solved.is_empty() {
                (None, None)
            } else {
                let min = solved.iter().copied().fold(f64::INFINITY, f64::min);
                (
                    Some(py_round(py_sum(&solved) / solved.len() as f64, 2)),
                    Some(py_round(min, 2)),
                )
            };
            let row = SessionRow {
                subject: self.config.subject,
                session: self.config.session,
                date: self.date_minute.clone(),
                trials_completed: self.log.trials.len() as u32,
                trials_planned: self.config.trials,
                mean_solve_s: mean,
                best_solve_s: best,
                completed: self.log.completed,
                log: self.base.clone(),
                comment: self.config.comment.clone(),
            };
            if let Err(e) = fx.apply(Effect::AppendSession(row)) {
                tracing::error!("sessions.csv append failed: {e}");
            }
        }
        self.finished = true;
        let _ = fx.apply(Effect::Ended {
            completed: self.log.completed,
            error: self.error.clone(),
        });
        let _ = fx.apply(Effect::Republish(self.snapshot()));
    }

    fn append_solve(&mut self, fx: &mut dyn Effects) -> Result<(), String> {
        let t = self
            .log
            .trials
            .last()
            .cloned()
            .ok_or("no completed trial to record")?;
        fx.apply(Effect::AppendSolve(SolveRow {
            subject: self.config.subject,
            session: self.config.session,
            trial: t.trial,
            date: self.date.clone(),
            plan_s: t.plan_s,
            solve_s: t.solve_s,
            dnf: t.dnf,
            break_s: t.break_s,
            scramble: t.scramble,
        }))?;
        Ok(())
    }

    /// Push, append to the log, save, emit: marker before disk, always.
    fn mark(&mut self, name: &'static str, fx: &mut dyn Effects) -> Result<Marker, String> {
        let code = triggers::code(name)
            .ok_or_else(|| format!("marker {name} is not in protocol/triggers.json"))?;
        let marker = fx
            .apply(Effect::Mark { code, name })?
            .ok_or_else(|| format!("marker {name} was not stamped"))?;
        self.log.markers.push(marker.clone());
        self.save(fx)?;
        fx.apply(Effect::MarkerPushed(marker.clone()))?;
        Ok(marker)
    }

    fn save(&self, fx: &mut dyn Effects) -> Result<(), String> {
        fx.apply(Effect::SaveJson(Box::new(self.log.clone())))?;
        Ok(())
    }

    fn set_state(&mut self, state: State, now: f64, fx: &mut dyn Effects) -> Result<(), String> {
        self.state = state;
        self.state_entered = now;
        self.advance_pending = false;
        self.next_tick = now;
        fx.apply(Effect::SetState(self.snapshot()))?;
        Ok(())
    }

    fn tick_if_due(&mut self, now: f64, fx: &mut dyn Effects) -> Result<(), String> {
        if now < self.next_tick {
            return Ok(());
        }
        let (remaining, elapsed) = if self.state.is_timed() {
            let remaining = self.deadline - now;
            if remaining <= 0.0 {
                return Ok(());
            }
            (Some(py_round(remaining, 1)), None)
        } else if self.state.is_self_paced() {
            (None, Some(py_round(now - self.state_entered, 1)))
        } else {
            return Ok(());
        };
        fx.apply(Effect::Tick(TickPayload {
            state: self.state,
            trial: self.trial_i,
            remaining,
            elapsed,
        }))?;
        self.next_tick = now + TICK_INTERVAL;
        Ok(())
    }
}

#[cfg(test)]
pub mod testing {
    //! A scripted executor and a harness that drives the engine on a fake
    //! clock. Shared by the engine tests and the byte-compat golden tests.

    use chrono::{NaiveDate, NaiveDateTime};

    use super::*;

    /// Records every effect with the clock reading of its step; stamps each
    /// marker from `stamps` (in push order) or from the clock; can refuse the
    /// n-th marker push.
    #[derive(Default)]
    pub struct Script {
        pub now: f64,
        pub log: Vec<(f64, Effect)>,
        pub marks: usize,
        pub fail_mark: Option<(usize, String)>,
        pub stamps: Vec<(f64, Option<f64>)>,
    }

    impl Effects for Script {
        fn apply(&mut self, effect: Effect) -> Result<Option<Marker>, String> {
            self.log.push((self.now, effect.clone()));
            let Effect::Mark { code, name } = effect else {
                return Ok(None);
            };
            self.marks += 1;
            if let Some((n, err)) = &self.fail_mark {
                if *n == self.marks {
                    return Err(err.clone());
                }
            }
            let (t_wall, t_lsl) = self
                .stamps
                .get(self.marks - 1)
                .copied()
                .unwrap_or((self.now, None));
            Ok(Some(Marker {
                code,
                name: name.to_string(),
                t_wall,
                t_lsl,
            }))
        }
    }

    pub fn fixture_local() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 9, 2)
            .unwrap()
            .and_hms_micro_opt(22, 17, 33, 490_173)
            .unwrap()
    }

    /// The Python fixture arguments: subject 1, session 1, 2 trials, rest
    /// 0.2/0.2, seed 42, no LSL, no beep, comment "fixture".
    pub fn fixture_config() -> SessionConfig {
        SessionConfig {
            subject: 1,
            session: 1,
            trials: 2,
            rest_pre: 0.2,
            rest_post: 0.2,
            seed: Some(42),
            no_lsl: true,
            no_beep: true,
            comment: "fixture".into(),
            ..SessionConfig::default()
        }
    }

    pub struct Harness {
        pub engine: Engine,
        pub fx: Script,
        pub now: f64,
        pub local: NaiveDateTime,
        next_id: u64,
    }

    impl Harness {
        pub fn new(config: SessionConfig, dwell_s: f64) -> Harness {
            Harness::with(config, dwell_s, fixture_local(), Script::default())
        }

        pub fn with(
            config: SessionConfig,
            dwell_s: f64,
            local: NaiveDateTime,
            fx: Script,
        ) -> Harness {
            let started = Started {
                local,
                epoch_s: 1_788_380_253,
            };
            let mut h = Harness {
                engine: Engine::new(config, AdvanceMode::Both, started, dwell_s),
                fx,
                now: 1000.0,
                local,
                next_id: 0,
            };
            h.fx.now = h.now;
            h.engine.start(h.now, h.local, &mut h.fx);
            h
        }

        /// Move the clock to `t` without stepping.
        pub fn set_now(&mut self, t: f64) {
            self.now = t;
            self.fx.now = t;
        }

        /// One step at the current time with these commands; their replies.
        pub fn send(&mut self, commands: Vec<Command>) -> Vec<(bool, String)> {
            let controls: Vec<Control> = commands
                .into_iter()
                .map(|command| {
                    self.next_id += 1;
                    Control {
                        id: self.next_id,
                        command,
                    }
                })
                .collect();
            let ids: Vec<u64> = controls.iter().map(|c| c.id).collect();
            let from = self.fx.log.len();
            self.engine
                .step(self.now, self.local, controls, &mut self.fx);
            ids.iter()
                .map(|id| {
                    self.fx.log[from..]
                        .iter()
                        .find_map(|(_, e)| match e {
                            Effect::Reply {
                                id: rid,
                                accepted,
                                reason,
                            } if rid == id => Some((*accepted, reason.clone())),
                            _ => None,
                        })
                        .expect("every control gets a reply")
                })
                .collect()
        }

        pub fn cmd(&mut self, command: Command) -> (bool, String) {
            self.send(vec![command]).remove(0)
        }

        /// Advance out of the current state.
        pub fn advance(&mut self) -> (bool, String) {
            let from_state = self.engine.state().as_str().to_string();
            self.cmd(Command::Advance { from_state })
        }

        /// Step with no commands after `dt` seconds.
        pub fn wait(&mut self, dt: f64) {
            self.set_now(self.now + dt);
            self.engine.step(self.now, self.local, vec![], &mut self.fx);
        }

        pub fn wait_for(&mut self, state: State) {
            for _ in 0..100_000 {
                if self.engine.state() == state {
                    return;
                }
                self.wait(0.05);
            }
            panic!(
                "never reached {state:?}; stuck in {:?}",
                self.engine.state()
            );
        }

        pub fn effects(&self) -> Vec<Effect> {
            self.fx.log.iter().map(|(_, e)| e.clone()).collect()
        }

        /// Effects since index `from`, as short labels.
        pub fn labels_since(&self, from: usize) -> Vec<String> {
            self.fx.log[from..].iter().map(|(_, e)| label(e)).collect()
        }

        pub fn markers(&self) -> Vec<String> {
            self.fx
                .log
                .iter()
                .filter_map(|(_, e)| match e {
                    Effect::MarkerPushed(m) => Some(m.name.clone()),
                    _ => None,
                })
                .collect()
        }

        pub fn states(&self) -> Vec<&'static str> {
            self.fx
                .log
                .iter()
                .filter_map(|(_, e)| match e {
                    Effect::SetState(s) => Some(s.state.as_str()),
                    _ => None,
                })
                .collect()
        }

        pub fn beeps(&self) -> Vec<u8> {
            self.fx
                .log
                .iter()
                .filter_map(|(_, e)| match e {
                    Effect::Beep(n) => Some(*n),
                    _ => None,
                })
                .collect()
        }

        pub fn last_saved(&self) -> Option<SessionLog> {
            self.fx.log.iter().rev().find_map(|(_, e)| match e {
                Effect::SaveJson(log) => Some((**log).clone()),
                _ => None,
            })
        }

        pub fn solve_rows(&self) -> Vec<SolveRow> {
            self.fx
                .log
                .iter()
                .filter_map(|(_, e)| match e {
                    Effect::AppendSolve(r) => Some(r.clone()),
                    _ => None,
                })
                .collect()
        }

        pub fn session_rows(&self) -> Vec<SessionRow> {
            self.fx
                .log
                .iter()
                .filter_map(|(_, e)| match e {
                    Effect::AppendSession(r) => Some(r.clone()),
                    _ => None,
                })
                .collect()
        }

        pub fn ended(&self) -> Option<(bool, Option<String>)> {
            self.fx.log.iter().find_map(|(_, e)| match e {
                Effect::Ended { completed, error } => Some((*completed, error.clone())),
                _ => None,
            })
        }
    }

    /// Short, stable label for asserting effect order.
    pub fn label(e: &Effect) -> String {
        match e {
            Effect::SetState(s) => format!("state:{}", s.state.as_str()),
            Effect::Republish(s) => format!("republish:{}", s.state.as_str()),
            Effect::Mark { name, .. } => format!("mark:{name}"),
            Effect::MarkerPushed(m) => format!("marker:{}", m.name),
            Effect::SaveJson(_) => "save".into(),
            Effect::Beep(n) => format!("beep:{n}"),
            Effect::Tick(t) => match (t.remaining, t.elapsed) {
                (Some(r), _) => format!("tick:remaining={r}"),
                (_, Some(el)) => format!("tick:elapsed={el}"),
                _ => "tick".into(),
            },
            Effect::TrialCompleted(t) => format!("trial_completed:{}", t.trial),
            Effect::DnfFlagged { trial } => format!("dnf_flagged:{trial}"),
            Effect::Rejected { command, .. } => format!("rejected:{command}"),
            Effect::AppendSolve(r) => format!("append_solve:{}", r.trial),
            Effect::AppendSession(_) => "append_session".into(),
            Effect::Reply { accepted, .. } => format!("reply:{accepted}"),
            Effect::Ended { completed, .. } => format!("ended:{completed}"),
        }
    }

    /// Drive a whole session; flag DNF on the trials in `dnf_on`.
    pub fn run_happy_path(h: &mut Harness, dnf_on: &[u32]) {
        assert_eq!(h.advance(), (true, String::new()), "start");
        let trials = h.engine.config().trials;
        for i in 1..=trials {
            h.wait_for(State::Plan);
            assert!(h.advance().0, "advance from plan, trial {i}");
            h.wait_for(State::Solve);
            if dnf_on.contains(&i) {
                assert!(h.cmd(Command::Dnf).0, "dnf, trial {i}");
            }
            assert!(h.advance().0, "advance from solve, trial {i}");
            if i < trials {
                h.wait_for(State::Break);
                assert!(h.advance().0, "advance from break, trial {i}");
            }
        }
        h.wait_for(State::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn happy_path_states_markers_and_beeps() {
        let mut h = Harness::new(fixture_config(), 0.0);
        run_happy_path(&mut h, &[]);
        assert_eq!(
            h.markers(),
            [
                "SESSION_START",
                "REST_PRE",
                "PLAN",
                "SOLVE",
                "REST_POST",
                "BREAK",
                "REST_PRE",
                "PLAN",
                "SOLVE",
                "REST_POST",
                "SESSION_END",
            ]
        );
        assert_eq!(
            h.states(),
            [
                "configured",
                "rest_pre",
                "plan",
                "solve",
                "rest_post",
                "break",
                "rest_pre",
                "plan",
                "solve",
                "rest_post",
                "done",
            ]
        );
        let log = h.last_saved().unwrap();
        assert!(log.completed);
        assert_eq!(log.trials.len(), 2);
        assert_eq!(h.beeps(), [1, 1, 1, 2]);
        assert_eq!(h.ended(), Some((true, None)));
        assert!(h.engine.is_finished());
    }

    #[test]
    fn start_and_first_advance_effect_order() {
        let mut h = Harness::new(fixture_config(), 0.0);
        assert_eq!(h.labels_since(0), ["state:configured", "tick:elapsed=0"]);
        let from = h.fx.log.len();
        h.advance();
        assert_eq!(
            h.labels_since(from),
            [
                "reply:true",
                "mark:SESSION_START",
                "save",
                "marker:SESSION_START",
                "state:rest_pre",
                "mark:REST_PRE",
                "save",
                "marker:REST_PRE",
                "tick:remaining=0.2",
            ]
        );
    }

    #[test]
    fn trial_boundary_effect_order() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.advance();
        h.wait_for(State::Plan);
        h.advance();
        let from = h.fx.log.len();
        h.advance(); // ends solve
        assert_eq!(
            h.labels_since(from),
            [
                "reply:true",
                "state:rest_post",
                "mark:REST_POST",
                "save",
                "marker:REST_POST",
                "trial_completed:1",
                "republish:rest_post",
                "tick:remaining=0.2",
            ]
        );
        let from = h.fx.log.len();
        h.wait_for(State::Break);
        let labels = h.labels_since(from);
        let at = labels.iter().position(|l| l == "beep:1").unwrap();
        assert_eq!(
            labels[at..],
            [
                "beep:1",
                "save",
                "state:break",
                "mark:BREAK",
                "save",
                "marker:BREAK",
                "tick:elapsed=0"
            ]
        );
        let from = h.fx.log.len();
        h.advance(); // ends break
        assert_eq!(
            h.labels_since(from)[..5],
            [
                "reply:true",
                "save",
                "append_solve:1",
                "state:rest_pre",
                "mark:REST_PRE"
            ]
        );
    }

    #[test]
    fn last_trial_ends_the_session_in_python_order() {
        let mut h = Harness::new(
            SessionConfig {
                trials: 1,
                ..fixture_config()
            },
            0.0,
        );
        h.advance();
        h.wait_for(State::Plan);
        h.advance();
        h.advance();
        let from = h.fx.log.len();
        h.wait_for(State::Done);
        let labels = h.labels_since(from);
        let at = labels.iter().position(|l| l == "beep:2").unwrap();
        assert_eq!(
            labels[at..],
            [
                "beep:2",
                "save",
                "append_solve:1",
                "mark:SESSION_END",
                "save",
                "marker:SESSION_END",
                "state:done",
                "save",
                "append_session",
                "ended:true",
                "republish:done",
            ]
        );
        assert!(h.last_saved().unwrap().ended.is_some());
    }

    #[test]
    fn trial_timing_fields() {
        let mut h = Harness::new(fixture_config(), 0.0);
        run_happy_path(&mut h, &[]);
        let log = h.last_saved().unwrap();
        let t = &log.trials[0];
        assert_eq!(t.plan_s, py_round(t.t_solve - t.t_plan, 3));
        assert_eq!(t.solve_s, py_round(t.t_rest_post - t.t_solve, 3));
        assert!(t.break_s.is_some());
        assert!(log.trials[1].break_s.is_none());
        let rows = h.solve_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].break_s, t.break_s);
        assert_eq!(rows[1].break_s, None);
        assert_eq!(rows[0].date, "2026-09-02");
        let session = &h.session_rows()[0];
        assert_eq!(session.date, "2026-09-02 22:17");
        assert_eq!(session.log, "sub-01_ses-01_20260902_221733");
        assert_eq!((session.trials_completed, session.trials_planned), (2, 2));
        assert!(session.completed);
    }

    #[test]
    fn marker_times_use_t_lsl_when_present() {
        let fx = Script {
            stamps: (0..11)
                .map(|k| (1.0e9 + f64::from(k), Some(500.0 + f64::from(k) * 2.5)))
                .collect(),
            ..Script::default()
        };
        let mut h = Harness::with(fixture_config(), 0.0, fixture_local(), fx);
        run_happy_path(&mut h, &[]);
        let t = &h.last_saved().unwrap().trials[0];
        // markers: 0 SESSION_START, 1 REST_PRE, 2 PLAN, 3 SOLVE, 4 REST_POST
        assert_eq!(
            (t.t_rest_pre, t.t_plan, t.t_solve, t.t_rest_post),
            (502.5, 505.0, 507.5, 510.0)
        );
        assert_eq!((t.plan_s, t.solve_s), (2.5, 2.5));
    }

    #[test]
    fn ticks_follow_the_block_kind_at_about_5_hz() {
        let mut h = Harness::new(
            SessionConfig {
                rest_pre: 1.0,
                ..fixture_config()
            },
            0.0,
        );
        let from = h.fx.log.len();
        h.advance();
        for _ in 0..40 {
            h.wait(0.05);
        }
        let ticks: Vec<(f64, TickPayload)> = h.fx.log[from..]
            .iter()
            .filter_map(|(t, e)| match e {
                Effect::Tick(p) => Some((*t, p.clone())),
                _ => None,
            })
            .collect();
        let timed: Vec<&(f64, TickPayload)> = ticks
            .iter()
            .filter(|(_, p)| p.remaining.is_some())
            .collect();
        let paced: Vec<&(f64, TickPayload)> =
            ticks.iter().filter(|(_, p)| p.elapsed.is_some()).collect();
        assert!(timed.len() >= 4 && !paced.is_empty(), "{ticks:?}");
        // round(remaining, 1) may legitimately reach 0.0 just before the deadline
        assert_eq!(timed[0].1.remaining, Some(1.0));
        assert!(timed
            .iter()
            .all(|(_, p)| p.remaining.unwrap() >= 0.0 && p.state == State::RestPre));
        assert!(paced.iter().all(|(_, p)| p.state == State::Plan));
        for pair in ticks.windows(2) {
            let gap = pair[1].0 - pair[0].0;
            if pair[0].1.state == pair[1].1.state {
                assert!(
                    (TICK_INTERVAL - 1e-9..=TICK_INTERVAL + 0.05 + 1e-9).contains(&gap),
                    "gap {gap}"
                );
            }
        }
    }

    #[test]
    fn next_wakeup_is_the_tick_or_the_deadline() {
        let mut h = Harness::new(
            SessionConfig {
                rest_pre: 0.1,
                ..fixture_config()
            },
            0.0,
        );
        assert_eq!(h.engine.next_wakeup(), Some(1000.0 + TICK_INTERVAL));
        h.advance();
        assert_eq!(h.engine.next_wakeup(), Some(1000.1));
    }

    #[test]
    fn abort_mid_block_pushes_abort_and_writes_session_row() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.advance();
        h.wait_for(State::Plan);
        assert_eq!(h.cmd(Command::Abort), (true, String::new()));
        assert_eq!(h.engine.state(), State::Aborted);
        assert_eq!(h.markers().last().unwrap(), "ABORT");
        assert!(!h.last_saved().unwrap().completed);
        let rows = h.session_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].trials_completed, rows[0].completed), (0, false));
        assert_eq!((rows[0].mean_solve_s, rows[0].best_solve_s), (None, None));
        assert_eq!(h.ended(), Some((false, None)));
    }

    #[test]
    fn abort_before_start_writes_nothing() {
        let mut h = Harness::new(fixture_config(), 0.0);
        assert!(h.cmd(Command::Abort).0);
        assert_eq!(h.engine.state(), State::Aborted);
        assert!(h.markers().is_empty());
        assert!(h.last_saved().is_none());
        assert!(h.session_rows().is_empty());
        assert_eq!(h.ended(), Some((false, None)));
    }

    #[test]
    fn abort_from_every_live_state_ends_with_abort_marker() {
        for target in [
            State::RestPre,
            State::Plan,
            State::Solve,
            State::RestPost,
            State::Break,
        ] {
            let mut h = Harness::new(
                SessionConfig {
                    rest_pre: 5.0,
                    rest_post: 5.0,
                    ..fixture_config()
                },
                0.0,
            );
            h.advance();
            while h.engine.state() != target {
                if h.engine.state().is_self_paced() {
                    h.advance();
                } else {
                    h.wait(0.05);
                }
            }
            assert!(h.cmd(Command::Abort).0, "abort in {target:?}");
            assert_eq!(h.markers().last().unwrap(), "ABORT", "{target:?}");
            assert_eq!(h.session_rows().len(), 1, "{target:?}");
            assert_eq!(h.engine.state(), State::Aborted);
        }
    }

    #[test]
    fn stale_from_state_rejected() {
        let mut h = Harness::new(fixture_config(), 0.0);
        let (ok, reason) = h.cmd(Command::Advance {
            from_state: "plan".into(),
        });
        assert!(!ok);
        assert_eq!(reason, "stale state: got 'plan', current is 'configured'");
        assert!(h.effects().iter().any(|e| matches!(
            e,
            Effect::Rejected {
                command: "advance",
                ..
            }
        )));
    }

    #[test]
    fn advance_rejected_during_timed_block() {
        let mut h = Harness::new(
            SessionConfig {
                rest_pre: 5.0,
                ..fixture_config()
            },
            0.0,
        );
        h.advance();
        assert_eq!(h.engine.state(), State::RestPre);
        assert_eq!(
            h.advance(),
            (false, "'rest_pre' is a timed block".to_string())
        );
    }

    #[test]
    fn dwell_time_guard() {
        let mut h = Harness::new(fixture_config(), 0.5);
        assert_eq!(
            h.advance(),
            (false, "ignored: 'configured' entered <0.5s ago".to_string())
        );
        h.set_now(1000.5);
        assert!(h.advance().0);
    }

    #[test]
    fn double_advance_in_one_step_second_rejected() {
        let mut h = Harness::new(fixture_config(), 0.0);
        let advance = Command::Advance {
            from_state: "configured".into(),
        };
        let replies = h.send(vec![advance.clone(), advance]);
        assert!(replies[0].0);
        assert_eq!(replies[1], (false, "advance already pending".to_string()));
    }

    #[test]
    fn commands_after_the_session_is_over_are_rejected() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.cmd(Command::Abort);
        assert_eq!(
            h.advance(),
            (false, "no active block (state=aborted)".to_string())
        );
        assert_eq!(
            h.cmd(Command::Abort),
            (false, "session already over (state=aborted)".to_string())
        );
        assert_eq!(
            h.cmd(Command::Dnf),
            (
                false,
                "DNF only valid during solve (state=aborted)".to_string()
            )
        );
    }

    #[test]
    fn scrambles_come_from_the_seed() {
        let mut h = Harness::new(fixture_config(), 0.0);
        assert_eq!(h.engine.snapshot().scramble, scramble::generate(20, 42));
        run_happy_path(&mut h, &[]);
        let log = h.last_saved().unwrap();
        assert_eq!(log.trials[0].scramble, scramble::generate(20, 42));
        assert_eq!(log.trials[1].scramble, scramble::generate(20, 43));
    }

    #[test]
    fn auto_seed_is_the_started_epoch() {
        let h = Harness::new(
            SessionConfig {
                seed: None,
                ..fixture_config()
            },
            0.0,
        );
        assert_eq!(h.engine.log().seed, 1_788_380_253);
        assert_eq!(h.engine.log().params.seed, None);
        assert_eq!(h.engine.base(), "sub-01_ses-01_20260902_221733");
    }

    #[test]
    fn snapshot_reflects_state() {
        let mut h = Harness::new(fixture_config(), 0.0);
        let snap = h.engine.snapshot();
        assert_eq!(snap.state, State::Configured);
        assert_eq!(snap.trials_planned, 2);
        assert_eq!(snap.config.as_ref().unwrap().subject, 1);
        assert_eq!(snap.started, "2026-09-02T22:17:33.490173");
        h.cmd(Command::Abort);
        assert_eq!(h.engine.snapshot().state, State::Aborted);
    }

    #[test]
    fn dnf_flag_is_recorded_after_rest_post() {
        let mut h = Harness::new(fixture_config(), 0.0);
        run_happy_path(&mut h, &[2]);
        let log = h.last_saved().unwrap();
        assert!(!log.trials[0].dnf);
        assert!(log.trials[1].dnf);
        let names = h.markers();
        let at = names.iter().position(|n| n == "DNF").unwrap();
        assert_eq!(names[at - 1], "REST_POST");
        assert!(h
            .effects()
            .iter()
            .any(|e| matches!(e, Effect::DnfFlagged { trial: 2 })));
        assert!(h.solve_rows()[1].dnf);
    }

    #[test]
    fn second_dnf_is_accepted_without_a_second_flag() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.advance();
        h.wait_for(State::Plan);
        h.advance();
        assert!(h.cmd(Command::Dnf).0);
        assert!(h.cmd(Command::Dnf).0);
        let flags = h
            .effects()
            .iter()
            .filter(|e| matches!(e, Effect::DnfFlagged { .. }))
            .count();
        assert_eq!(flags, 1);
        assert!(h.engine.snapshot().dnf_pending);
    }

    #[test]
    fn dnf_rejected_outside_solve() {
        let mut h = Harness::new(fixture_config(), 0.0);
        assert_eq!(
            h.cmd(Command::Dnf),
            (
                false,
                "DNF only valid during solve (state=configured)".to_string()
            )
        );
    }

    #[test]
    fn dnf_after_the_ending_advance_is_rejected_not_lost() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.advance();
        h.wait_for(State::Plan);
        h.advance();
        let replies = h.send(vec![
            Command::Advance {
                from_state: "solve".into(),
            },
            Command::Dnf,
        ]);
        assert!(replies[0].0);
        assert_eq!(
            replies[1],
            (false, "solve already ending; DNF not recorded".to_string())
        );
        h.wait_for(State::Break);
        assert!(!h.last_saved().unwrap().trials[0].dnf);
    }

    #[test]
    fn crash_in_marker_push_applies_abort_semantics() {
        let fx = Script {
            fail_mark: Some((3, "sink exploded".into())), // the PLAN marker
            ..Script::default()
        };
        let mut h = Harness::with(fixture_config(), 0.0, fixture_local(), fx);
        h.advance();
        h.wait_for(State::Aborted);
        assert_eq!(h.markers(), ["SESSION_START", "REST_PRE", "ABORT"]);
        assert_eq!(h.ended(), Some((false, Some("sink exploded".to_string()))));
        assert_eq!(h.engine.snapshot().error.as_deref(), Some("sink exploded"));
        assert_eq!(h.session_rows().len(), 1);
    }

    #[test]
    fn fail_after_a_panic_applies_abort_semantics_once() {
        let mut h = Harness::new(fixture_config(), 0.0);
        h.advance();
        h.engine
            .fail(h.now, h.local, "driver panicked: boom".into(), &mut h.fx);
        h.engine.fail(h.now, h.local, "again".into(), &mut h.fx);
        assert_eq!(h.markers().last().unwrap(), "ABORT");
        assert_eq!(
            h.ended(),
            Some((false, Some("driver panicked: boom".to_string())))
        );
        let ended = h
            .effects()
            .iter()
            .filter(|e| matches!(e, Effect::Ended { .. }))
            .count();
        assert_eq!(ended, 1);
    }
}
