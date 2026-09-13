# Migration to Rust + Tauri + Svelte — Design

**Date:** 2026-09-13
**Status:** design, pre-implementation. Input for `/writing-plans`.
**Decision trail:** wayfinder map [#2](https://github.com/adamaske/cube-nirs/issues/2); each decision below links its ticket. Research notes live in `docs/research/`.
**Supersedes:** the process/transport parts of `2026-09-02-session-gui-design.md`. Its engine semantics, block design, subject-display rules and output schemas are carried over unchanged and remain the contract.

## Goal

Replace the Python FastAPI server plus browser-served Svelte views (`app/server`, `app/web`) with **one desktop executable**: a Rust + Tauri v2 + Svelte 5 app that runs on the Windows 11 acquisition PC with no Python or Node at runtime. The session engine's behaviour is preserved exactly: same states and transitions, same marker codes and ordering, LSL push timing taken in the engine thread, and **byte-compatible** `logs/*.json`, `data/solves.csv`, `data/sessions.csv`.

Why: the current app needs a Python environment, a served frontend, and browser tabs arranged by hand on two monitors. The author's NIRwizard project (`~/dev/nirwizard`) already proves the Rust + Tauri stack for this exact kind of tool, including LSL marker outlets, and the migration copies its patterns rather than inventing new ones.

## Architecture overview

```
cube-nirs/
  package.json, index.html, subject.html, vite.config.js, svelte.config.js, tsconfig.json
  src/                    Svelte frontend
    App.svelte            main window: Session tab + Dashboard tab
    session/              control panel (today's control/App.svelte)
    dashboard/            past sessions (today's dashboard/App.svelte)
    subject/              subject display (own entry, subject.html)
    lib/ipc/              commands.ts, events.ts  (NIRwizard's typed IPC layer)
    lib/session.ts        transport adapter: same stores as today's ws.js
    lib/types/session.ts  DTO mirrors of the Rust contract
  src-tauri/              the Rust crate (single crate, no workspace)
    Cargo.toml, tauri.conf.json, capabilities/{default,subject}.json
    src/  (module list below)
    tests/fixtures/       moved from tests/fixtures/
  protocol/triggers.json  marker table — single source of truth
  protocol/, report/, scripts/make_tables.py, logs/, data/   unchanged
  .github/workflows/ci.yml, release.yml;  scripts/release.mjs
```

Two windows: `main` (control panel with a Dashboard tab) and `subject` (fullscreen on the second monitor). One session thread owns all timing. The webviews only render and send commands.

Decisions: [crate layout, threading, contract (#8)](https://github.com/adamaske/cube-nirs/issues/8) · [repo layout and data home (#9)](https://github.com/adamaske/cube-nirs/issues/9) · [window topology (#11)](https://github.com/adamaske/cube-nirs/issues/11).

## Toolchain (copied from NIRwizard)

Tauri 2.11 (`tauri`, `tauri-build`, `@tauri-apps/cli`, `@tauri-apps/api`), Rust edition 2021, Svelte 5 with runes, plain Vite (no SvelteKit, no router), TypeScript strict with `svelte-check`, npm with a committed lockfile, eslint + prettier, vitest. Plugins: `tauri-plugin-dialog` only. Rust deps: `serde`, `serde_json`, `csv`, `chrono`, `crossbeam-channel`, `thiserror`, `tracing` + `tracing-subscriber`, `lsl = "0.1"` (optional, feature `streaming`, default on), `rodio = "0.22"` (`default-features = false, features = ["playback"]`), `mt19937 = "3"` + `rand_core`. Release profile: `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`. Never set `crt-static` (liblsl is compiled `/MD`).

## Rust crate (`src-tauri/src`)

Layering is NIRwizard's conductor: everything below `state`/`commands`/`driver` is Tauri-free.

| module | responsibility |
|---|---|
| `lib.rs`, `main.rs` | `run()`: tracing subscriber, plugins, `.manage(SessionState)`, `generate_handler![…]`, `setup` creates the subject window, window/exit event handlers |
| `error.rs` | `AppError` (serde-serialisable, user-facing sentences) + `LogErr`/`LogErrMap` |
| `events.rs` | `enum AppEvent`, `topic()`, the **single** `emit()` funnel, `emitter(&AppHandle) -> impl Fn(AppEvent) + Send` |
| `triggers.rs` | the marker table parsed once from `include_str!("../../protocol/triggers.json")` |
| `scramble.rs` | `generate(len, seed)` with CPython-exact `PyRandom` |
| `pyfmt.rs` | `py_float_repr`, `py_round`, `py_isoformat`, `py_time_time`, the JSON `Formatter` |
| `session/mod.rs` | the contract: `SessionConfig`, `State`, `Snapshot`, `Marker`, `TrialRecord`, `SessionLog` DTOs |
| `session/engine.rs` | pure state machine: `step(now, controls) -> Vec<Effect>` |
| `session/sink.rs` | `trait MarkerSink`, `NullSink`, `testing::RecordingSink` |
| `session/outlet.rs` | `LslOutlet` (`cfg(feature = "streaming")`), NIRwizard's `outlet.rs` |
| `session/beeper.rs` | `trait Beeper`, `NullBeeper`, `RodioBeeper`, `testing::RecordingBeeper` |
| `session/store.rs` | `Store`: the only module that knows the project-dir layout |
| `session/driver.rs` | the session thread |
| `session/state.rs` | `SessionState` (project dir, saved config, advance mode, beeper, `RunHandle`) |
| `session/commands.rs` | thin `#[tauri::command]` adapters |
| `utils/thread.rs` | `spawn_logged` (named thread, panics caught and logged) |

### Engine

A pure state machine. `Session::step(now: f64, controls: Vec<Control>) -> Vec<Effect>`; the driver executes effects in order. No clock, disk, LSL or audio inside the engine, so the whole block design is testable with a scripted clock.

States: `idle → configured → (rest_pre → plan → solve → rest_post → [break]) × N → done | aborted`. Self-paced: `configured, plan, solve, break`. Timed: `rest_pre`, `rest_post`.

Controls (from commands, each carrying a reply slot): `Advance { from_state }`, `Dnf`, `Abort`.

Effects, in the order the Python engine performs them: `SetState`, `Mark(name)`, `SaveJson`, `Beep(times)`, `Tick { remaining | elapsed }`, `TrialCompleted`, `AppendSolve`, `AppendSession`, `Reply { accepted, reason }`, `Ended { completed, error }`.

Rules preserved verbatim from `app/server/engine.py`:
- `advance` is rejected when there is no active block, when `from_state` differs from the current state, in a timed block, when one is already pending, or within 500 ms of entering the state. Every rejection is logged and emitted.
- `dnf` is valid only during `solve`, refused once the solve is closing, and read atomically with the advance that ends the solve.
- `abort` from any live state; `ABORT` is pushed only if `SESSION_START` was.
- Tick every 0.2 s: `remaining` (timed, rounded to 0.1) or `elapsed` (self-paced).
- Beep once at rest_pre → plan; once after rest_post, twice after the last trial.
- Marker push **before** the JSON save; JSON saved after every marker and after each trial; `solves.csv` row per trial after its break; `sessions.csv` row when the session ends for any reason once `SESSION_START` was pushed.
- `t_rest_pre`/`t_plan`/`t_solve`/`t_rest_post` use `t_lsl` when present, else `t_wall`; `plan_s`/`solve_s` are `round(.., 3)`, `break_s` `round(.., 1)`, session means `round(.., 2)`.
- A panic in the driver applies abort semantics, saves, and emits `session-ended { error }`.

### Driver (the session thread)

One `std::thread` per session via `spawn_logged("session-<base>")`. No async runtime in the backend.

- **Arming.** `session_start` builds a `SinkFactory: Box<dyn FnOnce() -> Result<Box<dyn MarkerSink>, String> + Send>` from owned config (the LSL outlet is `!Send`; it is created, used and dropped on the session thread). The thread calls the factory first and reports the result over a one-shot channel **before** the command returns, so an outlet failure refuses to arm and no session exists. The error carries an operator hint (liblsl's own message goes only to stderr): "liblsl could not open a socket in ports 16572–16604 — check the firewall / other LSL apps".
- **Loop.** `recv_timeout` on a `crossbeam_channel::Receiver<Control>` with the next deadline (timed block end or the 200 ms tick), then `step`, then execute effects. Command validation happens on this thread, so the state machine has one owner and no lock.
- **Outlet.** `StreamInfo::new(name, type, 1, IRREGULAR_RATE, Int32, source_id)`, `StreamOutlet::new(&info, 0, 360)`; push is `let t = lsl::local_clock(); outlet.push_sample_ex(&vec![code], t, true)` and `t_wall = py_time_time()`. The push is a wait-free enqueue; the network send runs on liblsl's threads. `NullSink` logs only (`no_lsl`).
- **Beeper.** `RodioBeeper` lives in `SessionState`, created at the first arm and reused. Its `audio-cue` thread opens the default sink once (device open + Windows COM pre-paid) and serves `Cue(times)` from a bounded channel by adding pre-rendered `SamplesBuffer` sources back to back. `cue()` is `try_send`: microseconds, cannot block or fail; a missing device logs one warning and the setup zone shows an amber note.
- **Snapshot.** A `RunHandle` (`Arc<AtomicBool>` live flag + `Arc<Mutex<Snapshot>>`) lets commands read state without touching the thread; a fresh handle per session means a stale thread can never affect a newer one.
- **Exit.** `RunEvent::ExitRequested` while live → send `Abort`, join with a 2 s timeout, then exit.

Decisions: [#8](https://github.com/adamaske/cube-nirs/issues/8), [audio (#14)](https://github.com/adamaske/cube-nirs/issues/14). Research: `docs/research/lsl-from-rust.md`, `docs/research/audio-cue.md`.

### Store and the project directory

The app has one persisted setting, the **project directory**, remembered in `<app_config_dir>/project_dir.txt`. On the acquisition PC it is the git checkout, and the layout inside is unchanged: `logs/<base>.json`, `data/solves.csv`, `data/sessions.csv`. Debug builds default to the repo root so `tauri dev` needs no setup; release builds never guess and refuse to arm until a directory is chosen (dialog plugin). Arming validates the directory (exists, writable, creates `logs/` and `data/`) and the setup zone shows the resolved absolute path.

`Store` API: `save_json(base, &SessionLog)`, `append_solve(row)`, `append_session(row)`, `next_session_number(subject)`, `list_sessions()`, `list_solves()`, `read_log(base)` (path-traversal guarded). Last-used form values persist in `<app_config_dir>/config.json`.

Decision: [#9](https://github.com/adamaske/cube-nirs/issues/9).

### Byte compatibility

All rules from `docs/research/output-byte-compat.md`, in `pyfmt.rs`:

- JSON via typed structs in Python insertion order (`subject, session, started, params, seed, stream, triggers, markers, trials, completed[, ended]`; `params` in dataclass field order); `triggers` as an ordered map with string keys; `break_s` and `ended` as `Option` with `skip_serializing_if` at their fixed positions. Written with a custom `serde_json::Formatter` wrapping `PrettyFormatter` that formats `f64` with `py_float_repr` (ryu digits, CPython exponent layout: exponent iff `decpt <= -4 || decpt > 16`, `e+XX` padded) and escapes every char outside printable ASCII as `\uXXXX`. No trailing newline. Never `{:?}` or `Display` for floats.
- `round(x, n)` = `format!("{:.*}", n, x).parse::<f64>()`.
- CSV via `csv::WriterBuilder::new().terminator(Terminator::CRLF)` on a file opened append+create; header written with `write_record` only when the file did not exist; cells stringified by the caller (`py_float_repr`, bools `0/1`, missing `""`).
- `py_isoformat`: six microsecond digits, or none when the microsecond field is zero. `strftime` patterns (`%Y%m%d_%H%M%S`, `%Y-%m-%d`, `%Y-%m-%d %H:%M`) via chrono `format` on `Local::now().naive_local()`.
- `py_time_time`: integer nanoseconds, one double division, exact-second special case.
- Scrambles: `PyRandom` over the `mt19937` crate (`init_by_array` on the little-endian 32-bit limbs of `abs(seed)`, at least one limb; `getrandbits(k) = next_u32() >> (32 - k)`; `_randbelow` rejection loop; `choice`). Seed 42 reproduces the fixture scramble.

### Trigger table

`protocol/triggers.json` is the single source of truth: an ordered array of `{code, name, meaning}`. Rust embeds it with `include_str!` and parses once; a unit test asserts unique codes and the presence of `SESSION_START`, `SESSION_END`, `ABORT`. `scripts/make_tables.py` reads the same file (stdlib only). Decision: [#10](https://github.com/adamaske/cube-nirs/issues/10).

## IPC contract

### Commands (`#[tauri::command]`, all `Result<T, AppError>`)

| command | args | returns |
|---|---|---|
| `project_dir_get`, `project_dir_set` | `path?` | resolved path, writable flag |
| `config_get`, `config_set` | `SessionConfig`, `advance_mode` | saved form values |
| `next_session_number` | `subject` | `u32` from `sessions.csv` |
| `lsl_status` | | `{ available, error }` (compiled with `streaming`; no outlet self-test) |
| `session_start` | `SessionConfig`, `advance_mode` | `Snapshot` in state `configured`, or the outlet/store error |
| `session_advance` | `from_state`, `source` | `{ accepted, reason }`; the `advance_mode` gate is applied here |
| `session_dnf`, `session_abort` | | `{ accepted, reason }` |
| `session_snapshot` | | `Snapshot` (what the WebSocket `state` message carried) |
| `sessions_list` | | `{ sessions, solves }` |
| `session_log` | `base` | the JSON log |
| `monitors_list` | | `[{ name, is_primary }]` |
| `subject_window_show`, `subject_window_hide` | `monitor?` | (async command; rebuilds from config if the window was destroyed) |

`SessionConfig` mirrors today's `StartConfig` exactly (`subject, session, trials, rest_pre, rest_post, scramble_len, seed?, stream_name, stream_type, source_id, no_lsl, no_beep, comment`) with the same validation.

### Events (`events.rs`, kebab-case topics, payloads are the JSON the WebSocket sent today)

`session-state` (full `Snapshot`; on every transition and after `session_start`), `session-tick` (~5 Hz, only while live), `session-marker`, `session-command-rejected`, `session-dnf-flagged`, `session-trial-completed`, `session-ended`. Delivered with plain `app.emit` to all windows; a Rust unit test pins the TypeScript `EVENTS` table to `topic()`.

Decision: [#8](https://github.com/adamaske/cube-nirs/issues/8). Research: `docs/research/tauri-multiwindow.md`.

## Windows

### `main` — control panel

Declared in `tauri.conf.json` (`label: main`, OS decorations, 1400×900, resizable). Two tabs:

- **Session**: setup zone (project directory with Choose…, all config fields with session number prefilled from `next_session_number`, LSL status line, audio status note, advance-source mode), live zone (state banner, trial i/N, countdown/elapsed, scramble, marker/event log, per-trial results table), controls (large ADVANCE + Space, DNF only during `solve`, ABORT behind a confirmation dialog), and a **Subject display** control (monitor picker, Show / Hide).
- **Dashboard**: sessions table from `sessions.csv`, row click opens the log's marker timeline and per-trial breakdown, inline-SVG trend chart. Read-only.

Close while a session is live → `prevent_close` and the abort confirmation; idle → destroy `subject`, close, app exits.

### `subject` — subject display

Own Vite entry `subject.html` with a minimal bundle; mid-grey (`#808080`) background inlined in `<head>`; `cursor: none`. Declared with `create: false`, `decorations: false`, `alwaysOnTop: true`, `focus: false`, `skipTaskbar: true`. Built in `setup` (or the async show command) with `WebviewWindowBuilder::from_config`, positioned to the origin of the first non-primary monitor, **then** `set_fullscreen(true)` (fullscreen targets the current monitor) and `set_cursor_visible(false)`. With one monitor it is created hidden and the control panel says so. `CloseRequested` → `prevent_close` + `hide`, so Alt-F4 on monitor 2 cannot disturb a session.

Content rules unchanged from the 2026-09-02 spec: fixation cross only during `rest_pre`/`rest_post` (the tick handler is a no-op there), one static word for `plan`/`solve`, scramble + elapsed + big ADVANCE button during `break`, "Session complete." when done, constant luminance, no layout shifts. In `subject`/`both` advance mode the button also appears during `plan` and `solve` with adapted labels.

### Capabilities and keys

`capabilities/default.json` → `["main"]` with `core:default`, `dialog:default`, `dialog:allow-open`. `capabilities/subject.json` → `["subject"]` with `core:default` only. DOM `keydown` in both windows (`repeat`-guarded, ignored when the target is an input): Space = advance, `d` = DNF (main only); subject-window keys active only in `subject`/`both` mode. No global-shortcut plugin.

Decision: [#11](https://github.com/adamaske/cube-nirs/issues/11).

## Frontend

The existing Svelte 5 components are kept; only the transport changes. Decision: [#12](https://github.com/adamaske/cube-nirs/issues/12).

- `src/lib/session.ts` replaces `ws.js` with the same store surface (`state`, `tick`, `connected`, `events`; `send`/`advance` become typed `invoke` calls returning `{ accepted, reason }`). It seeds from `session_snapshot` on mount and subscribes via `listenTo`. `connected` is true once the seed resolves.
- `src/lib/ipc/commands.ts` and `events.ts` copied from NIRwizard (typed wrapper per command, `formatIpcError`, a minimal inline toast; `EVENTS` + `EventPayloads` + `listenTo`). `src/lib/types/session.ts` mirrors the Rust DTOs.
- TypeScript strict, `svelte-check`, eslint + prettier configs from NIRwizard; `main.ts` entries with `mount(App, …)`.
- Styling: plain CSS with NIRwizard's custom-property tokens for the control panel. The subject page's CSS is inline and complete and imports no shared stylesheet, so no theme can alter stimulus luminance. Dashboard chart stays inline SVG.

## Distribution

Decision: [#15](https://github.com/adamaske/cube-nirs/issues/15). Research: `docs/research/windows-packaging-ci.md`.

- NSIS only (`bundle.targets: ["nsis"]`, `installMode: currentUser`), default WebView2 bootstrapper (Windows 11 has the runtime). No MSI.
- Nothing to bundle: liblsl is statically linked by `lsl-sys`. The only runtime prerequisite is the VC++ Redistributable, checked on install day; NSIS `installerHooks` if ever missing.
- `ci.yml` (ubuntu: fmt, clippy `-D warnings`, `cargo test`, frontend checks and build; apt adds `cmake build-essential libasound2-dev` plus the Tauri GTK/WebKit list) and `release.yml` (`v*` tags → `windows-latest` → `tauri-apps/tauri-action@v1` with `--bundles nsis`, draft release, bare exe as a portable fallback artifact). `scripts/release.mjs` bumps versions and tags.
- Dev loop: `npm ci && npx tauri dev`; `cargo build --no-default-features` skips CMake for lint jobs.

## Error handling

- LSL outlet cannot be created → `session_start` returns the error with the operator hint; nothing is armed. `no_lsl` remains the explicit dry-run toggle.
- Project directory unset or unwritable → refuse to arm; shown in the setup zone.
- No audio device → session arms; one warning; amber note. Audio can never delay a marker.
- Any window closed or reloaded → the session thread is unaffected; a reopened window seeds from `session_snapshot`.
- App exit requested while live → abort marker pushed, files saved, thread joined (2 s cap).
- Driver panic → abort semantics, files saved, `session-ended { error }` shown in the event log.
- Same crash guarantee as today: JSON after every marker, CSVs per trial; at most the in-flight block is lost.

## Testing and cutover

Decision: [#13](https://github.com/adamaske/cube-nirs/issues/13).

1. **Engine tests** (inline `#[cfg(test)]`, scripted clock, no threads): every case in `tests/test_engine.py` — happy path with effect ordering, DNF rules, abort per state, stale `from_state`, pending-advance, dwell guard, timed blocks, beep points, tick cadence, panic → abort.
2. **Byte-compat golden tests** against `src-tauri/tests/fixtures/`: (a) the normalised comparison from `tests/test_compat.py` (fixture args: subject 1, session 1, 2 trials, rest 0.2/0.2, seed 42, no_lsl, no_beep, comment "fixture"), key order asserted; (b) a deterministic raw-bytes golden with a fixed clock and `started`, against fixtures regenerated once from the Python code before it is deleted; (c) unit tests for `py_float_repr`, `py_round`, `py_isoformat`, `py_time_time`, `PyRandom` (seeds 42, 0, 1788380253, 2^40+5) and the fixture scrambles.
3. **Frontend**: vitest on the adapter reducer and dashboard data shaping; the two displays are verified by `docs/manual-display-checklist.md`, updated for tabs and the Show/Hide control.
4. **Acquisition-PC gate**: CI green; installed-app dry run on both monitors through the checklist; live `no_beep` dry run with Aurora showing the `Trigger` stream and codes in order; NIRwizard's `#[ignore]`d LSL loopback test run once there.

**Cutover** is one commit after gate 4: delete `app/`, `scripts/run_session.py`, `scripts/beep.py`, `scripts/scramble.py`, `scripts/triggers.py`, `tests/*.py`, `tests/conftest.py`, `requirements.txt`; move fixtures; rewrite the README's setup/run/test sections. Until then the Python server stays runnable as the recording-day fallback.

## Out of scope

- fNIRS analysis pipeline; remote/second-device subject display; editing experiment data from the GUI; changing the protocol, block design or trigger codes; auto-updater and code signing; a terminal runner (dropped, [#10](https://github.com/adamaske/cube-nirs/issues/10)).

## Open items after this spec

- Install-day HITL task once a build exists (VC++ runtime, firewall ports UDP 16571 / TCP+UDP 16572–16604, SmartScreen, Aurora sees `Trigger`, all-adapters-disabled outlet case).
- Volume of the cue on the acquisition PC speakers (0.5 full scale matches `beep.py`; confirm by ear).
