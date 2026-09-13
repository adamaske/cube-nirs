# Tauri v2: subject display as a second window (multi-window, events, state, monitors)

**Issue:** adamaske/cube-nirs#4 (part of #2). **Date:** 2026-09-13.
**Sources:** v2.tauri.app docs, docs.rs `tauri` 2.11.x, tauri source (`dev` branch, fetched 2026-09-13; head commit `461221fe`, 2026-09-02), the `@tauri-apps/api` JS reference, tao docs, MDN, and the local `~/dev/nirwizard` app (Tauri 2.11.0, `~/dev/nirwizard/src-tauri/Cargo.toml:39`).

**Question:** how does a Tauri v2 app run the subject display as a second window on the second monitor, fullscreen and chrome-free, stream engine state to both windows at ~5 Hz, and keep the session thread immune to window lifecycle?

Target-app context, as it exists today: three Vite HTML entries (`index.html`, `subject.html`, `dashboard.html`) in `app/web/vite.config.js` (`rollupOptions.input`), served by FastAPI (`app/server/main.py` serves `/subject` → `dist/subject.html`), engine on its own `threading.Thread`, ~5 Hz `tick` plus a full `state` snapshot on every transition (`docs/superpowers/specs/2026-09-02-session-gui-design.md`, "Threading model" and "WebSocket"). The spec's subject-display requirement: static fixation cross / single static word during recorded blocks, constant luminance, no layout shifts, because occipital cortex is recorded.

---

## 1. Creating the second window: runtime vs `tauri.conf.json`

### Declaring it in config

`app.windows` is an array of `WindowConfig`; each entry has a `label` (default `"main"`), `url`, `fullscreen`, `decorations`, `alwaysOnTop`, `visible`, `x`/`y`, `width`/`height`, `focus`, `skipTaskbar`, `closable`, `title`, `resizable`, and a `create` flag (https://v2.tauri.app/reference/config/ — WindowConfig table; field docs in `crates/tauri-utils/src/config.rs` lines ~1930–2075 of the `dev` branch). The splashscreen guide shows the multi-window form directly (https://v2.tauri.app/learn/splashscreen/):

```json
"windows": [
  { "label": "main", "visible": false },
  { "label": "splashscreen", "url": "/splashscreen" }
]
```

`create` (default `true`): "Whether Tauri should create this window at app startup or not. When this is set to `false` you must manually grab the config object via `app.config().app.windows` and create it with `WebviewWindowBuilder::from_config`" (`crates/tauri-utils/src/config.rs`, `WindowConfig::create` doc; the example there is `tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?.build()?` inside `setup`).

### Creating it at runtime

`WebviewWindowBuilder::new(manager, label, url: WebviewUrl) -> Self` and `from_config(manager, &WindowConfig) -> Result<Self>`, with builder methods `position(x, y)`, `inner_size(w, h)`, `fullscreen(bool)`, `decorations(bool)`, `always_on_top(bool)`, `visible(bool)`, `focused(bool)`, `resizable(bool)`, `skip_taskbar(bool)`, `closable(bool)`, `title`, and `build() -> Result<WebviewWindow<R>>` (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html). The window-customization guide shows building a window inside `setup`: `WebviewWindowBuilder::new(app, "main", WebviewUrl::default()).title(..).inner_size(800.0, 600.0)` (https://v2.tauri.app/learn/window-customization/).

**Windows-specific hazard (the acquisition PC is Windows 11):** the `new`/`from_config` docs say "On Windows, this function deadlocks when used in a synchronous command and event handlers … You should use `async` commands and separate threads when creating windows" (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html#method.new). `setup` is fine; a `#[tauri::command]` that (re)creates the subject window must be `async`.

**JS alternative:** `new WebviewWindow(label, options)` with `url`, `fullscreen`, `decorations`, `alwaysOnTop`, `x`, `y`, `width`, `height`, `visible`, `focus`, `skipTaskbar`; it emits `tauri://created` / `tauri://error`, and `WebviewWindow.getByLabel(label)` fetches an existing one (https://v2.tauri.app/reference/javascript/api/namespacewebviewwindow/). Requires `core:webview:allow-create-webview-window` (https://v2.tauri.app/reference/acl/core-permissions/).

**Verdict:** declare the `subject` window in `tauri.conf.json` with `"create": false` (so its geometry/flags live in config and are inspectable), and build it from Rust in `setup` via `from_config` after choosing the monitor (§3). Reopen later from an `async` command that calls the same function. Config-only creation cannot pick the monitor; JS-only creation puts window policy in the renderer.

## 2. Loading a different page per window

`WebviewUrl::App(PathBuf)` is "The path portion of an app URL. For instance, to load `tauri://localhost/users/john`, you can simply provide `users/john`" (https://docs.rs/tauri/latest/tauri/enum.WebviewUrl.html). In dev the app URL is `build.devUrl`; in production it is the embedded `build.frontendDist` ("When a path relative to the configuration file is provided, it is read recursively and all files are embedded", https://v2.tauri.app/reference/config/). So `WebviewUrl::App("subject.html".into())` (or `"url": "subject.html"` in config) loads `<devUrl>/subject.html` in dev and the embedded `dist/subject.html` in release.

Vite's multi-page build: "During dev, simply navigate or link to `/nested/` - it works as expected, just like for a normal static file server", and for production list every HTML file under `build.rollupOptions.input` (https://vite.dev/guide/build.html#multi-page-app). Vite "disregards the naming assigned to HTML file entries and instead uses the resolved file path when generating output assets", so `dist/subject.html` keeps its name. The target app already does exactly this in `app/web/vite.config.js` (`input: { index, subject, dashboard }`), and `app/server/main.py` serves the same files — the Tauri path needs no frontend restructuring.

Alternative, single SPA branching on `getCurrentWindow().label` (https://v2.tauri.app/reference/javascript/api/namespacewindow/ — `getCurrentWindow(): Promise<Window>`; `label` is on the Window instance). This means the subject window boots the whole control-panel bundle and decides at runtime which view to mount — more JS parsed on the stimulus screen, and any control-panel CSS or theme flash leaks into a window that must have constant luminance.

**Verdict:** keep the multi-page build. `subject.html` gets its own minimal bundle with the mid-grey background inlined in the HTML head so the first paint is already the rest colour.

## 3. Monitor enumeration, placement, fullscreen, decorations, cursor

**Enumeration (Rust):** `WebviewWindow::available_monitors(&self) -> Result<Vec<Monitor>>`, `primary_monitor(&self) -> Result<Option<Monitor>>`, `current_monitor`, `monitor_from_point(x, y)` (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindow.html). The same methods exist on `AppHandle` via `Manager` ("monitor queries" — https://docs.rs/tauri/latest/tauri/struct.AppHandle.html). `Monitor` exposes `name() -> Option<&String>`, `size() -> &PhysicalSize<u32>`, `position() -> &PhysicalPosition<i32>` ("top-left corner position of the monitor relative to the larger full screen area"), `work_area()`, `scale_factor() -> f64` (https://docs.rs/tauri/latest/tauri/window/struct.Monitor.html). JS: `availableMonitors(): Promise<Monitor[]>`, `primaryMonitor()`, `currentMonitor()` with `name`, `position`, `size`, `scaleFactor` (https://v2.tauri.app/reference/javascript/api/namespacewindow/).

**Placement:** pick the first monitor whose `position() != primary.position()`; call `.position(x, y)` on the builder or `set_position` after build. The builder's `position` takes logical `f64`; the Monitor position is physical, so divide by `scale_factor()` or pass a `PhysicalPosition` to `set_position<Pos: Into<Position>>` (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindow.html#method.set_position).

**Fullscreen semantics:** `set_fullscreen(true)` maps to tao `Fullscreen::Borderless(None)` (`crates/tauri-runtime-wry/src/lib.rs`, `WindowMessage::SetFullscreen` handler, line ~3415 on `dev`), and "Providing `None` to `Borderless` will fullscreen on the current monitor" (https://docs.rs/tao/latest/tao/window/enum.Fullscreen.html). Tao's per-platform notes: Windows "Screen saver is disabled in fullscreen mode"; Linux "Window fullscreens to current monitor regardless of enum variant" (https://docs.rs/tao/latest/tao/window/struct.Window.html#method.set_fullscreen). So the order of operations matters: **position on monitor 2 first, then fullscreen**. On `dev`, when `fullscreen` and an explicit `position` are both set on the builder, wry resolves the target monitor up front (`find_monitor_for_position`, `lib.rs` ~4466–4476) — but that block is `#[cfg(any(target_os = "macos", target_os = "linux"))]`, i.e. not on Windows. Do not rely on it: create the window non-fullscreen at the monitor's origin, then call `set_fullscreen(true)` on the built handle. (Verify the block's presence in the pinned 2.11.x before assuming even the Linux behaviour.)

**Decorations / on-top / focus:** `decorations(false)` on the builder or `"decorations": false` in config ("Whether the window should have borders and bars", `config.rs`); nirwizard already ships `"decorations": false` (`~/dev/nirwizard/src-tauri/tauri.conf.json`). `always_on_top(true)` / `set_always_on_top`. `focused(false)` on the builder ("Whether the window will be initially focused or not") keeps keyboard focus on the control panel when the subject window is created; `set_focus()` brings it forward later if needed.

**Cursor:** `set_cursor_visible(false)`; on Windows "The cursor is only hidden within the confines of the window", on macOS "hidden as long as the window has input focus" (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindow.html#method.set_cursor_visible, mirrored in tao). JS: `Window.setCursorVisible` needs `core:window:allow-set-cursor-visible`. Belt-and-braces for the stimulus screen: also `cursor: none` in `subject.html` CSS, which needs no permission and survives reloads.

**Permissions the JS side would need for any of the above** (only if invoked from JS): `core:window:allow-set-fullscreen`, `allow-set-decorations`, `allow-set-always-on-top`, `allow-set-cursor-visible`, `allow-available-monitors`, `allow-primary-monitor`, `allow-current-monitor`, `allow-set-position`, `allow-set-focus` (https://v2.tauri.app/reference/acl/core-permissions/). Doing it all in Rust needs none of these.

## 4. Event delivery: `emit` vs `emit_to` vs `Channel`

**Emitter trait** (https://docs.rs/tauri/latest/tauri/trait.Emitter.html):
- `emit<S: Serialize + Clone>(&self, event: &str, payload: S)` — "Emits an event to all targets."
- `emit_to<I: Into<EventTarget>, S>(&self, target: I, event: &str, payload: S)` — "Emits an event to all targets matching the given target."
- `emit_filter<S, F: Fn(&EventTarget) -> bool>(&self, event, payload, filter)`.
- `emit_str` / `emit_str_to` take a pre-serialised JSON `String` (useful to serialise once for both windows).

`EventTarget` variants: `Any`, `AnyLabel { label }`, `App`, `Window { label }`, `Webview { label }`, `WebviewWindow { label }`; helpers `any()`, `app()`, `labeled(l)`, `window(l)`, `webview_window(l)`; `From<T: AsRef<str>>` yields `AnyLabel` (https://docs.rs/tauri/latest/tauri/enum.EventTarget.html). The guide warns "Webview-specific events are **not** triggered to regular global event listeners" (https://v2.tauri.app/develop/calling-frontend/), i.e. `emit_to("subject", ..)` is invisible to a plain `listen()` in the main window — good for isolation, but a trap if a listener is registered with the global `listen` instead of `getCurrentWebviewWindow().listen`.

**Channels:** `tauri::ipc::Channel<T>` is a command argument — its `CommandArg` impl "Grabs the Webview from the CommandItem and returns the associated Channel", so a channel is created by the JS side (`new Channel<T>()`, `onmessage`, passed to `invoke`) and bound to one webview (https://docs.rs/tauri/latest/tauri/ipc/struct.Channel.html; https://v2.tauri.app/develop/calling-frontend/ "Channels"). `Channel` is `Clone + Send + Sync` (when `T` is), so it can be moved into a thread. Messages are numbered per channel and the JS `Channel` class reorders with `#nextMessageIndex` / `#pendingMessages` so delivery is strictly in order (`packages/api/src/core.ts`, `Channel` class; `crates/tauri/src/ipc/channel.rs`, `AtomicUsize` counter). The docs position them as "designed to be fast and deliver ordered data … used internally for streaming operations such as download progress, child process output and WebSocket messages" and "the recommended mechanism for streaming data" (https://v2.tauri.app/develop/calling-rust/#channels).

**JS listening/cleanup** (https://v2.tauri.app/reference/javascript/api/namespaceevent/): `listen(event, handler, options?) -> Promise<UnlistenFn>`, `once`, `emit`, `emitTo(target, event, payload)`; `EventTarget` options `{kind:'Any'}`, `{kind:'Window', label}`, `{kind:'Webview', label}`, `{kind:'WebviewWindow', label}`; "Always call the returned `UnlistenFn` when listeners go out of scope". Window-scoped variant: `getCurrentWebviewWindow().listen(...)` (https://v2.tauri.app/develop/calling-frontend/).

**Rate check:** 5 Hz × 2 windows is 10 small JSON events per second. nirwizard already emits `ConductorRun` "a few times a second while live" and `StreamingData` sample batches through plain `app.emit` (`~/dev/nirwizard/src-tauri/src/events.rs`, `NWEvent::ConductorRun`, `NWEvent::StreamingData`) with no reported need for channels. A channel would buy ordering guarantees and one-webview binding, at the cost of a per-window `invoke("subscribe", { ch })` handshake, re-subscription on reload, and holding a `Channel` per window in Rust state.

**Recommendation for tick + snapshot:** plain `emit` for both topics — `session-tick` (~5 Hz, `{state, remaining_s, elapsed_s, t}`) and `session-state` (full snapshot on transition, and on demand). Both windows listen with the global `listen`; each window renders what it needs. The subject window's tick handler must be a no-op during REST_PRE/REST_POST (the spec forbids numbers/motion there), so the extra events cost nothing visually. Add a `get_state` command so a freshly (re)opened window fetches the snapshot instead of waiting for the next transition — the Tauri analogue of `main.py`'s "sends `snapshot()` on connect". Revisit channels only if ticks are ever raised above ~30 Hz or carry sample data.

## 5. Shared state and the session thread

`Manager::manage<T: Send + Sync + 'static>(&self, state: T) -> bool` (returns `false` if the type is already managed), `state<T>() -> State<'_, T>` (panics if unmanaged), `try_state<T>() -> Option<State<'_, T>>` (https://docs.rs/tauri/latest/tauri/trait.Manager.html). `Builder::manage` is the same thing at build time (https://docs.rs/tauri/latest/tauri/struct.Builder.html#method.manage). Managed state "is global and must be Send + Sync, [so] mutations can only happen through interior mutability" — wrap in `std::sync::Mutex`; the guide says "it is ok and often preferred to use the ordinary Mutex from the standard library in asynchronous code", `Arc` is unnecessary because `State` already shares, and a wrong type parameter "causes runtime panics, not compile errors" so alias it (`type AppState = Mutex<AppStateInner>`) (https://v2.tauri.app/develop/state-management/).

**Getting into a thread:** `AppHandle` is `Clone + Send + Sync` (https://docs.rs/tauri/latest/tauri/struct.AppHandle.html); the state guide's "Accessing State Outside Commands" pattern is `let app_handle = window.app_handle(); let state = app_handle.state::<Mutex<AppState>>();` with the handle moved into the thread (https://v2.tauri.app/develop/state-management/). A `#[tauri::command]` can take `app: AppHandle` and `webview_window: tauri::WebviewWindow` as arguments (https://v2.tauri.app/develop/calling-rust/). `run_on_main_thread<F: FnOnce() + Send + 'static>` exists for the rare call that must run on the UI thread.

**Thread choice:** the engine's timing rule (deadline waits, marker pushes, beeps on one dedicated thread; "Ticks (~5 Hz) are generated by the session thread itself") maps to `std::thread::spawn` owning the session loop, not `tauri::async_runtime::spawn`. Sync commands "are executed on the main thread unless defined with `#[tauri::command(async)]`" and async ones "on a separate async task using `async_runtime::spawn`" (https://v2.tauri.app/develop/calling-rust/) — neither is where a timer loop belongs. Commands (`advance`, `flag_dnf`, `abort`) become lock-and-signal calls into the managed session object (an `mpsc::Sender` or a `Condvar`), exactly the "thread-safe method calls on the Session" shape in `app/server/main.py`.

**nirwizard reusable seam:** `events.rs` defines one `NWEvent` enum, one `topic()` table, one `emit(&AppHandle, NWEvent)` ("The only function allowed to call `AppHandle::emit` in this crate"), and `emitter(app: &AppHandle) -> impl Fn(NWEvent) + Send + 'static` — a closure with the handle cloned in, "the production event sink injected into `run_job`. Tests pass a recording closure instead; the runner never sees an `AppHandle`" (`~/dev/nirwizard/src-tauri/src/events.rs`). That is precisely the `emit` callback the cube-nirs engine already takes (`default_session_factory(config, emit)` in `main.py`). Its unit test also pins the TS topic table to the Rust one (`frontend_invalidation_topics_are_real_backend_topics`). The frontend mirror is `src/lib/ipc/events.ts`: `EVENTS` constant, `EventPayloads` map, `listenTo(topic, handler)` wrapping `listen` with the payload type resolved.

## 6. Capabilities for the second window label

Capability files live in `src-tauri/capabilities/`, "All capabilities inside the `capabilities` directory are automatically enabled by default", and a capability's `windows` array lists the labels (glob patterns allowed) it applies to; "Each window requiring specific permissions must be explicitly referenced in a capability's `windows` array" (https://v2.tauri.app/security/capabilities/). nirwizard's file is `"windows": ["main"]` with `core:default` plus a handful of `core:window:*` and `dialog:*` permissions (`~/dev/nirwizard/src-tauri/capabilities/default.json`). A `subject` window not listed anywhere gets **no** IPC at all — no `listen`, no `invoke`.

`core:default` includes `core:event:default`, which is `allow-listen`, `allow-unlisten`, `allow-emit`, `allow-emit-to`, plus `core:window:default`, `core:webview:default` etc. (https://v2.tauri.app/reference/acl/core-permissions/).

Minimal addition — a second file, `capabilities/subject.json`:

```json
{
  "identifier": "subject",
  "description": "subject display: events + commands only",
  "windows": ["subject"],
  "permissions": ["core:default"]
}
```

Keep `close`/`destroy`/`set-fullscreen` out of it: the subject page never needs to alter its own window. Add `core:webview:allow-create-webview-window` to the *main* capability only if the subject window is ever created from JS (§1 recommends Rust). App-defined `#[tauri::command]`s are allowed for any window a capability targets, so listing `subject` is what makes `invoke("advance", …)` work from it.

## 7. Close semantics

**Intercepting.** `WindowEvent::CloseRequested { api: CloseRequestApi }` — "The window has been requested to close"; `CloseRequestApi::prevent_close(&self)` — "Prevents the window from being closed" (https://docs.rs/tauri/latest/tauri/enum.WindowEvent.html; https://docs.rs/tauri/latest/tauri/struct.CloseRequestApi.html). Register per window with `WebviewWindow::on_window_event<F: Fn(&WindowEvent) + Send + 'static>` or for all with `Builder::on_window_event<F: Fn(&Window<R>, &WindowEvent) + Send + Sync + 'static>` (https://docs.rs/tauri/latest/tauri/struct.Builder.html#method.on_window_event). `close()` "emits `WindowEvent::CloseRequested` first like a user-initiated close request so you can intercept it"; `destroy()` is "Similar to close but does not emit any events and force closes"; `hide()` just hides (https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindow.html). JS mirrors: `onCloseRequested(handler)` with `event.preventDefault()`, `close()` ("emits a closeRequested event so you can intercept it. To force window close, use Window.destroy"), `hide()`, `destroy()` (https://v2.tauri.app/reference/javascript/api/namespacewindow/).

**Hide vs destroy for the subject window.** Hiding keeps the webview alive (listeners intact, next `show()` is instant and paints the current state with no reload flash); destroying frees it and requires rebuilding via the §1 path plus a `get_state` refetch. The stimulus requirement (no flash, no layout shift) favours hide. Pattern:

```rust
// in setup, after building `subject`
subject.on_window_event({
    let h = subject.clone();
    move |ev| if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
        api.prevent_close();
        let _ = h.hide();
    }
});
```

Reopen: `app.get_webview_window("subject")` → `show()` + `set_focus()`; if `None` (it was destroyed), rebuild. `Manager::get_webview_window(&self, label) -> Option<WebviewWindow<R>>` and `webview_windows() -> HashMap<String, WebviewWindow<R>>` (https://docs.rs/tauri/latest/tauri/trait.Manager.html). Alt-F4 on the subject window therefore hides it and never touches the session.

**App exit.** The runtime requests exit only when the last window is *destroyed*: on `TaoWindowEvent::Destroyed`, "if `windows` is empty → `callback(RunEvent::ExitRequested { code: None, tx })`; if the callback did not call `prevent_exit`, `*control_flow = ControlFlow::Exit`" (`crates/tauri-runtime-wry/src/lib.rs` ~4198–4213 on `dev`). `RunEvent::ExitRequested { code: Option<i32>, api: ExitRequestApi }` — `code` is "`None` when the exit is requested by user interaction, `Some` when requested programmatically" via `AppHandle::exit`/`restart` (https://docs.rs/tauri/latest/tauri/enum.RunEvent.html); `ExitRequestApi::prevent_exit(&self)` "Prevents the app from exiting. This is ignored when using `AppHandle::restart()`" (https://docs.rs/tauri/latest/tauri/struct.ExitRequestApi.html). `App::run` "never returns. When the application finishes, the process is exited directly using `std::process::exit`" (https://docs.rs/tauri/latest/tauri/struct.App.html#method.run); `run_return` exists if code must run after the loop.

Consequences:
- Hidden windows still count as windows, so hiding `subject` never triggers exit.
- If `main` is closed while `subject` is merely hidden, the app keeps running with no visible control panel — a trap. Handle `main`'s `CloseRequested` explicitly: if a session is live, `prevent_close` and surface the abort dialog the spec already mandates ("ABORT behind a confirmation dialog"); otherwise `destroy` the subject window, then let `main` close, which empties the window set and exits.
- The session thread is a plain `std::thread`; `std::process::exit` kills it mid-block without running `Drop`. Since the spec requires the JSON log to be written after every marker and the CSVs per trial (the same crash guarantee as `main.py`), the only extra step is an `ExitRequested` handler that, when a session is live, either `prevent_exit()`s or signals abort and joins the thread with a short timeout before allowing exit. The `App::run` example already shows `RunEvent::ExitRequested { api, .. } => api.prevent_exit()` (https://docs.rs/tauri/latest/tauri/struct.App.html#method.run).

## 8. Keyboard: webview `keydown` vs global-shortcut plugin

A webview receives keys like any browser page: `keydown` "fires for all keys regardless of whether they produce a character value", bubbles to `document`/`window`, `KeyboardEvent.key === " "` for the spacebar, and `event.repeat` flags auto-repeat (https://developer.mozilla.org/en-US/docs/Web/API/Element/keydown_event). A `document.addEventListener("keydown", ...)` in the window that has OS focus is all that is needed for space (advance) and `d` (DNF), guarding `event.repeat` and ignoring events whose target is an input.

The global-shortcut plugin registers shortcuts that fire "even when the app window isn't focused", requires `global-shortcut:allow-register` / `allow-unregister` / `allow-is-registered` and states "No features are enabled by default, as we believe the shortcuts can be inherently dangerous" (https://v2.tauri.app/plugin/global-shortcut/). On Linux it is X11-only — tao "disable[d] on wayland as it's highly X11 specific and otherwise results in a segfault" (https://github.com/tauri-apps/tao/pull/543; https://github.com/tauri-apps/tauri/issues/3578). Registering a bare `Space` globally would also steal the spacebar from every other application on the acquisition PC (Aurora included).

**Verdict:** DOM `keydown` in each window; no plugin. Both windows send the same `advance { from_state, source }` command, and the engine's existing double-advance guards (`from_state` check, 500 ms dwell) handle the two-keyboards case exactly as the spec describes. The subject window's handler should only be active in `subject`/`both` advance mode, mirroring `SessionSupervisor.handle`.

## 9. What nirwizard gives us vs what must be added

Reusable as-is (paths under `~/dev/nirwizard`):
- `src-tauri/src/events.rs` — enum + `topic()` + single `emit` + `emitter()` closure; the closure is the engine's `emit` callback. Trim to the six cube-nirs events (`StateChanged`, `MarkerPushed`, `Tick`, `TrialCompleted`, `CommandRejected`, `SessionEnded`) plus a `State` snapshot.
- `src/lib/ipc/events.ts` — `EVENTS` + `EventPayloads` + `listenTo`; the cross-check test pattern that keeps TS topics honest.
- `src-tauri/tauri.conf.json` — the `build` block (`frontendDist: ../dist`, `devUrl`, `beforeDevCommand`), the CSP with `ipc:`/`http://ipc.localhost` in `connect-src`, `"decorations": false`.
- `src-tauri/capabilities/default.json` — the main-window capability shape.

Must be added for a second window:
- A second `WindowConfig` entry (`label: "subject"`, `url: "subject.html"`, `create: false`, `decorations: false`, `alwaysOnTop: true`, `focus: false`, `skipTaskbar: true`) and the `setup` code that picks the non-primary monitor, `from_config`s it, positions it, then `set_fullscreen(true)` and `set_cursor_visible(false)`.
- `capabilities/subject.json` targeting `["subject"]` with `core:default`.
- `CloseRequested` handlers for both labels (§7) and an `ExitRequested` handler.
- A `get_state` command and a `reopen_subject_display` `async` command.
- `emit` stays global (`app.emit`); nothing per-window needed unless a window-private message appears later.
- Vite: nothing — `subject.html` is already a rollup input; the FastAPI-only `/subject` route goes away when the Tauri build replaces the server.

## Recommendation

1. **Windows:** two `WindowConfig` entries in `tauri.conf.json` (`main`, `subject` with `create: false`). In `setup`, enumerate `available_monitors()`, choose the first non-primary (fall back to primary and log), build `subject` with `WebviewWindowBuilder::from_config`, `set_position` to the monitor origin, then `set_fullscreen(true)`, `set_always_on_top(true)`, `set_cursor_visible(false)`. Never set `fullscreen` in the builder on Windows — position first, then fullscreen, because `set_fullscreen(true)` is `Borderless(None)` = current monitor.
2. **Pages:** keep the Vite multi-page build; `subject.html` loads via `WebviewUrl::App("subject.html")`; mid-grey background inlined in its `<head>`; `cursor: none` in CSS as a second layer.
3. **Events:** port nirwizard's `events.rs`/`events.ts` funnel; `app.emit` (all targets) for `session-tick` (~5 Hz) and `session-state` (on transition); a `get_state` command for late joiners. No channels, no `emit_to`.
4. **State/thread:** `Builder::manage(Mutex<Supervisor>)`; the session runs on `std::thread::spawn` with an `AppHandle` clone captured in the `emitter()` closure; commands lock the supervisor and signal the thread. The thread never touches window APIs.
5. **Capabilities:** `capabilities/default.json` → `["main"]`; new `capabilities/subject.json` → `["subject"]`, `core:default` only.
6. **Close:** `subject` `CloseRequested` → `prevent_close` + `hide`; reopen via `get_webview_window("subject").show()`, rebuilding only if absent. `main` `CloseRequested` while live → `prevent_close` + abort dialog; when idle → destroy `subject`, allow close, app exits via the last-window path. `ExitRequested` while live → signal abort, join the thread with a timeout, then exit.
7. **Keys:** `document` `keydown` in both windows, `repeat`-guarded, mode-gated; no global-shortcut plugin.
