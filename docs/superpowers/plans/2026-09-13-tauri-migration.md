# Tauri Migration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Python FastAPI server and browser views (`app/server`, `app/web`) with one Rust + Tauri v2 + Svelte 5 desktop app whose session behaviour and `logs/*.json`, `data/solves.csv`, `data/sessions.csv` output are byte-compatible with the Python code.

**Architecture:** One Rust crate in `src-tauri/`. A pure engine state machine (`session/engine.rs`) is driven by one session thread (`session/driver.rs`) that owns the marker sink, the store and the beeper; commands are thin adapters; every event goes through `events.rs`. The frontend is a plain-Vite, two-page Svelte 5 app at the repo root: the control panel (`index.html`, Session and Dashboard tabs) and the subject display (`subject.html`). The Python app stays runnable until the cutover (Task 18).

**Tech Stack:** Rust 2021, Tauri 2.11, tauri-plugin-dialog, serde/serde_json, csv, chrono, crossbeam-channel, ryu, lsl 0.1 (static liblsl), rodio 0.22, mt19937 3; Svelte 5 (runes), Vite 7, TypeScript 6 strict, svelte-check, vitest 4, eslint 10, prettier 3.

**Spec:** `docs/superpowers/specs/2026-09-13-tauri-migration-design.md` (read it alongside this plan). Research the spec cites: `docs/research/output-byte-compat.md`, `lsl-from-rust.md`, `audio-cue.md`, `tauri-multiwindow.md`, `windows-packaging-ci.md`. Reference app for copied patterns: `~/dev/nirwizard`.

## Global Constraints

- Tauri 2.11: `tauri = "2.11"`, `tauri-build = "2.6"`, `@tauri-apps/cli ^2.11.0`, `@tauri-apps/api ^2.11.1`. Plugins: `tauri-plugin-dialog` only.
- Rust edition 2021, `rust-version = "1.88"`, single crate (no workspace), library name `cube_nirs_lib`.
- Svelte 5 with runes, plain Vite (no SvelteKit, no router), TypeScript `strict` checked by `svelte-check`, npm with a committed `package-lock.json`, eslint + prettier, vitest.
- Rust dependencies, and no others: `serde`, `serde_json` (feature `preserve_order`), `csv`, `chrono`, `crossbeam-channel`, `thiserror`, `tracing`, `tracing-subscriber`, `ryu`, `lsl = "0.1"` (optional, feature `streaming`, default on), `rodio = "0.22"` (`default-features = false, features = ["playback"]`), `mt19937 = "3"`, `rand_core = "0.10"`, `tauri`, `tauri-plugin-dialog`, `tauri-build`.
- Release profile: `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`. Never set `crt-static` (liblsl is compiled `/MD`).
- Output bytes: never format an output float with `{}`, `{:?}` or serde_json's default writer. Use `pyfmt` (`py_float_repr`, `py_round`, `py_sum`, `py_isoformat`, `to_py_json`). No trailing newline in JSON. CSV lines end `\r\n`.
- Ordering, verbatim from the spec: marker push **before** the JSON save; JSON saved after every marker and after each trial; a `solves.csv` row per trial after its break; a `sessions.csv` row when the session ends for any reason once `SESSION_START` was pushed.
- LSL push on the session thread: `t_wall = py_time_time()`, then `let t = lsl::local_clock(); outlet.push_sample_ex(&vec![code], t, true)`. `StreamOutlet::new(&info, 0, 360)`. The outlet is created, used and dropped on the session thread.
- Every Rust emit goes through `events::emit`; every frontend `invoke`/`listen` goes through `src/lib/ipc/` (eslint enforces it).
- The subject display imports no shared stylesheet: background `#808080`, `cursor: none`, fixation cross only during `rest_pre`/`rest_post`, no numbers or motion during trials.
- The Python app keeps working until Task 18: `.venv/bin/python -m pytest tests/` passes after every task.
- Target: Windows 11 acquisition PC, NSIS `currentUser` installer, no Python or Node at runtime.

## Decisions this plan adds to the spec

Each was needed to make the spec implementable or was found while verifying this plan's code (all Rust and TypeScript below was compiled, linted and tested before the plan was written; the byte-compat golden test passes against fixtures produced by the Python code).

1. **Engine effect delivery.** The spec's `step(now, controls) -> Vec<Effect>` cannot compute `t_plan`/`plan_s` inside the step, because marker timestamps only exist once the driver pushes. `Engine::step(now, local, controls, fx: &mut dyn Effects)` hands effects to the executor in Python order, and the executor returns the stamped `Marker` for `Effect::Mark`. The effect list is still the contract; tests record it.
2. **Extra effects:** `Republish(Snapshot)` (the Python supervisor re-broadcast state after trial-completed, DNF and end), `MarkerPushed`, `Rejected`, `DnfFlagged`.
3. **`py_sum`:** CPython ≥ 3.12 `sum()` uses Neumaier compensation (`sum([0.1]*10) == 1.0`); `mean_solve_s` needs it. Not in the byte-compat research.
4. **JSON line endings:** Rust writes `\n`. Python on Windows in text mode would write `\r\n`, but every committed log is `\n`. This plan keeps `\n`.
5. **Additions to the IPC surface:** `audio_status` (for the amber no-device note), `app_quit` and the `app-close-blocked` event (close-while-live confirmation), module `subject_window.rs`.
6. **`serde_json` feature `preserve_order`** and the **`ryu`** crate (the spec names ryu digits but not the dependency).
7. **Dev box build of liblsl** with GCC 16 needs a machine-local, uncommitted `.cargo/config.toml` (`CXXFLAGS`, same as NIRwizard's). CI sets the same flags.
8. **Timed blocks** start at the engine clock reading of the step that entered them (Python measured from after the JSON save, a sub-millisecond to few-millisecond difference).
9. **The LSL loopback test** waits 500 ms after `open_stream`; without it no samples arrive (verified on the dev box).
10. **The subject window** is declared `"visible": false` so a one-monitor machine never shows it; the adapter keeps a tick only while its state is current (no elapsed-time flicker on a DNF re-publish).

## Conventions for every task

- Work on a branch (`git switch -c tauri-migration`), one commit per task.
- Rust commands run from `src-tauri/`: `cargo test`, `cargo clippy --all-targets -- -D warnings -A dead_code`, `cargo fmt`. Frontend commands run from the repo root.
- Before committing a task: `cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cargo test` (once `src-tauri/` exists) and, once the frontend exists, `npm run format && npm run lint && npm run check && npm run test:unit`.
- Code blocks marked "implementation" go above the "tests" block in the same file.

## File map

| Path | Responsibility | Task |
|---|---|---|
| `protocol/triggers.json` | marker table, single source of truth | 1 |
| `package.json`, `vite.config.js`, `svelte.config.js`, `tsconfig.json`, `eslint.config.js`, `.prettierrc`, `.prettierignore` | frontend toolchain | 2 |
| `index.html`, `subject.html`, `src/main.ts`, `src/subject/main.ts`, `src/app.css` | page entries, control-panel tokens | 2 |
| `src-tauri/Cargo.toml`, `build.rs`, `tauri.conf.json`, `capabilities/*.json`, `icons/` | crate and app config | 2 |
| `src-tauri/src/{main,lib,error}.rs`, `src-tauri/src/utils/thread.rs` | entry, `run()`, `AppError`, `spawn_logged` | 2, 12 |
| `src-tauri/src/triggers.rs` | embedded trigger table | 3 |
| `src-tauri/src/pyfmt.rs` | CPython-exact formatting | 4 |
| `src-tauri/src/scramble.rs` | CPython `random` + scramble generator | 5 |
| `src-tauri/src/session/mod.rs` | the contract: config, states, log, rows, snapshot | 6 |
| `src-tauri/src/session/store.rs` | project-directory file I/O | 7 |
| `src-tauri/src/session/engine.rs` | pure state machine + test harness | 8 |
| `src-tauri/src/session/compat_tests.rs`, `src-tauri/tests/fixtures/`, `scripts/gen_golden_fixtures.py` | byte-compat golden tests | 9 |
| `src-tauri/src/session/{sink,outlet,beeper}.rs` | marker sinks, LSL outlet, audio cue | 10 |
| `src-tauri/src/events.rs`, `src-tauri/src/session/{state,driver}.rs` | event funnel, managed state, session thread | 11 |
| `src-tauri/src/session/commands.rs`, `src-tauri/src/subject_window.rs` | IPC commands, subject window | 12 |
| `src/lib/{types/session.ts,ipc/commands.ts,ipc/events.ts,session.ts,keys.ts,toasts.svelte.ts,Toasts.svelte}` | typed IPC and the store adapter | 13 |
| `src/App.svelte`, `src/session/*`, `src/dashboard/*` | control panel | 14 |
| `src/subject/*`, `docs/manual-display-checklist.md` | subject display, manual checks | 15 |
| `.github/workflows/{ci,release}.yml`, `scripts/release.mjs`, `README.md` | CI, release, dev docs | 16 |
| (none) | acquisition-PC gate | 17 |
| deletions, `README.md` | cutover | 18 |

---


### Task 1: Trigger table moves to `protocol/triggers.json`

**Files:**
- Create: `protocol/triggers.json`
- Create: `tests/test_triggers_json.py`
- Modify: `scripts/triggers.py` (whole file)
- Modify: `scripts/make_tables.py:1-35`
- Modify: `tests/test_cli_parity.py` (both `for d in ("scripts", "app"):` lines)

**Interfaces:**
- Consumes: nothing.
- Produces: `protocol/triggers.json`, an ordered JSON array of `{ "code": int, "name": str, "meaning": str }`. Rust embeds it in Task 3 with `include_str!("../../protocol/triggers.json")`. `scripts.triggers.TRIGGERS` keeps its shape (`{code: (name, meaning)}`) so the Python app is unchanged.

- [ ] **Step 1: Write the failing test**

`tests/test_triggers_json.py`:

```python
"""protocol/triggers.json is the single source of truth for marker codes (ADR 0003)."""
import json
import os

from scripts import make_tables, triggers

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load_json():
    with open(os.path.join(ROOT, "protocol", "triggers.json"), encoding="utf-8") as f:
        return json.load(f)


def test_python_table_is_read_from_the_json():
    expected = [(t["code"], (t["name"], t["meaning"])) for t in load_json()]
    assert list(triggers.TRIGGERS.items()) == expected


def test_json_keeps_the_protocol_order():
    assert [t["code"] for t in load_json()] == [1, 2, 10, 20, 30, 40, 50, 60, 99]


def test_latex_table_rows_follow_the_json():
    rows = [line for line in make_tables.triggers_table().splitlines() if line.startswith("  ")]
    assert [int(row.split("&")[0]) for row in rows] == [t["code"] for t in load_json()]
```

- [ ] **Step 2: Run it to verify it fails**

Run: `.venv/bin/python -m pytest tests/test_triggers_json.py -v`
Expected: FAIL with `FileNotFoundError: ... protocol/triggers.json`

- [ ] **Step 3: Create `protocol/triggers.json`**

The meanings are copied character for character from `scripts/triggers.py`; the order is the protocol order.

```json
[
  { "code": 1, "name": "SESSION_START", "meaning": "Session begins; recording should already be running" },
  { "code": 2, "name": "SESSION_END", "meaning": "Session ends; stop the recording after this" },
  { "code": 10, "name": "REST_PRE", "meaning": "Pre-trial rest onset (eyes open, cube on table, 20 s)" },
  { "code": 20, "name": "PLAN", "meaning": "Planning/inspection onset: subject picks up the cube and inspects, no turning" },
  { "code": 30, "name": "SOLVE", "meaning": "Solve onset: first turn allowed. Also marks end of PLAN" },
  { "code": 40, "name": "REST_POST", "meaning": "Post-trial rest onset: cube put down. Also marks end of SOLVE (solve time = t40 - t30)" },
  { "code": 50, "name": "BREAK", "meaning": "Inter-trial break onset (2 min). Subject scrambles the cube during this" },
  { "code": 60, "name": "DNF", "meaning": "Trial flagged as not properly solved / aborted by the subject" },
  { "code": 99, "name": "ABORT", "meaning": "Session aborted by the experimenter" }
]
```

- [ ] **Step 4: Make `scripts/triggers.py` read the JSON**

Replace the whole file:

```python
"""Trigger (event marker) table for the Rubik's Cube fNIRS project.

The single source of truth is `protocol/triggers.json` (ADR 0003): an ordered
array of {code, name, meaning} that the Rust app embeds and
`scripts/make_tables.py` renders into `protocol/tables/triggers.tex`. This
module keeps the Python session runner working until the cutover.

Convention: tens digit = phase, ones digit = sub-event.
"""
import json
import os

_TRIGGERS_JSON = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "protocol", "triggers.json")

with open(_TRIGGERS_JSON, encoding="utf-8") as _f:
    TRIGGERS = {t["code"]: (t["name"], t["meaning"]) for t in json.load(_f)}

NAME_TO_CODE = {name: code for code, (name, _) in TRIGGERS.items()}


def code(name: str) -> int:
    return NAME_TO_CODE[name]


if __name__ == "__main__":
    for c, (n, m) in TRIGGERS.items():
        print(f"{c:3d}  {n:14s} {m}")
```

- [ ] **Step 5: Make `scripts/make_tables.py` read the JSON directly**

In the module docstring replace

```python
    protocol/tables/triggers.tex   trigger code table (from triggers.py)
```

with

```python
    protocol/tables/triggers.tex   trigger code table (from protocol/triggers.json)
```

Replace the imports

```python
import csv
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from triggers import TRIGGERS  # noqa: E402
```

with

```python
import csv
import json
import os
```

Replace the start of `triggers_table()`

```python
def triggers_table():
    rows = "\n".join(f"  {c} & \\texttt{{{esc(n)}}} & {esc(m)} \\\\" for c, (n, m) in TRIGGERS.items())
```

with

```python
def triggers_table():
    with open(os.path.join(ROOT, "protocol", "triggers.json"), encoding="utf-8") as f:
        triggers = json.load(f)
    rows = "\n".join(f"  {t['code']} & \\texttt{{{esc(t['name'])}}} & {esc(t['meaning'])} \\\\" for t in triggers)
```

(`ROOT` is already defined above `esc()`; the rest of the file is unchanged.)

- [ ] **Step 6: Let the CLI parity tests copy the table**

`tests/test_cli_parity.py` copies the script tree into a temp dir; `scripts/triggers.py` now needs `protocol/` beside it. Replace both occurrences of

```python
    for d in ("scripts", "app"):
```

with

```python
    for d in ("scripts", "app", "protocol"):
```

- [ ] **Step 7: Run the whole Python suite and prove the LaTeX table is unchanged**

Run: `.venv/bin/python -m pytest tests/ -q`
Expected: `37 passed`

Run: `.venv/bin/python -c "import sys; from scripts.make_tables import triggers_table; sys.exit(open('protocol/tables/triggers.tex').read() != triggers_table())" && echo identical`
Expected: `identical`

- [ ] **Step 8: Commit**

```bash
git add protocol/triggers.json scripts/triggers.py scripts/make_tables.py tests/test_triggers_json.py tests/test_cli_parity.py
git commit -m "Move the trigger table to protocol/triggers.json (ADR 0003)"
```

---

### Task 2: Scaffold the Tauri app and the frontend toolchain

**Files:**
- Create: `package.json`, `package-lock.json` (generated), `vite.config.js`, `svelte.config.js`, `tsconfig.json`, `eslint.config.js`, `.prettierrc`, `.prettierignore`
- Create: `index.html`, `subject.html`, `src/main.ts`, `src/app.css`, `src/App.svelte` (placeholder, replaced in Task 14), `src/subject/main.ts`, `src/subject/App.svelte` (placeholder, replaced in Task 15)
- Create: `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (generated), `src-tauri/build.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/default.json`, `src-tauri/capabilities/subject.json`, `src-tauri/icons/*` (generated)
- Create: `src-tauri/src/main.rs`, `src-tauri/src/lib.rs` (minimal, replaced in Task 12), `src-tauri/src/error.rs`, `src-tauri/src/utils/mod.rs`, `src-tauri/src/utils/thread.rs`
- Create (machine-local, never committed): `.cargo/config.toml`
- Modify: `.gitignore`

**Interfaces:**
- Consumes: nothing.
- Produces: `cube_nirs_lib::run()`; `error::AppError` (`AppError::msg(impl Into<String>)`, `From<String>`, `From<tauri::Error>`, serializes as a plain string); `error::{LogErr, LogErrMap}`; `utils::thread::spawn_logged(name: &str, f: impl FnOnce() + Send + 'static) -> JoinHandle<()>` and `utils::thread::panic_message(&(dyn Any + Send)) -> String`; npm scripts `dev`, `build`, `check`, `lint`, `format`, `format:check`, `test:unit`, `tauri`, `release`.

- [ ] **Step 1: Ignore build output and the machine-local cargo config**

Append to `.gitignore`:

```gitignore
# Tauri app
node_modules/
dist/
src-tauri/target/
src-tauri/gen/
# machine-local build flags (see Task 2 Step 2)
.cargo/
```

- [ ] **Step 2: Linux dev box only: let GCC 16 build the vendored liblsl**

`lsl-sys` compiles liblsl 1.13 with an old bundled Boost that fails on GCC ≥ 14 and glibc ≥ 2.34 (`no class template named 'rebind' in std::allocator<void>`). NIRwizard uses the same workaround. Create `.cargo/config.toml` at the repo root:

```toml
# Machine-local (git-ignored): build the vendored liblsl (old Boost) with GCC 16 + modern glibc.
# -std=gnu++14      old Boost predates the C++17/20 removals (std::allocator<void>::rebind)
# -fpermissive      downgrades GCC 14+ template-body hard errors
# -DPTHREAD_STACK_MIN glibc made it non-constant; old Boost uses it in #if
[env]
CXXFLAGS = "-std=gnu++14 -fpermissive -DPTHREAD_STACK_MIN=16384"
```

Windows (MSVC) needs nothing; it needs CMake ≥ 3.12 on `PATH` and the Visual Studio "Desktop development with C++" workload.

- [ ] **Step 3: Frontend toolchain files**

`package.json` (versions copied from NIRwizard):

```json
{
  "name": "cube-nirs",
  "private": true,
  "version": "0.1.0",
  "type": "module",
  "scripts": {
    "dev": "vite",
    "build": "vite build",
    "preview": "vite preview",
    "check": "svelte-check --tsconfig ./tsconfig.json",
    "lint": "eslint src",
    "format": "prettier --write src *.json *.js",
    "format:check": "prettier --check src *.json *.js",
    "test:unit": "vitest run",
    "tauri": "tauri",
    "release": "node scripts/release.mjs"
  },
  "devDependencies": {
    "@eslint/js": "^10.0.1",
    "@sveltejs/vite-plugin-svelte": "^6.2.1",
    "@tauri-apps/cli": "^2.11.0",
    "eslint": "^10.4.1",
    "eslint-plugin-svelte": "^3.19.0",
    "globals": "^17.6.0",
    "prettier": "^3.8.4",
    "prettier-plugin-svelte": "^4.1.0",
    "svelte": "^5.45.2",
    "svelte-check": "^4.6.0",
    "typescript": "^6.0.3",
    "typescript-eslint": "^8.61.0",
    "vite": "^7.3.1",
    "vitest": "^4.1.11"
  },
  "dependencies": {
    "@tauri-apps/api": "^2.11.1",
    "@tauri-apps/plugin-dialog": "^2.7.1"
  }
}
```

`vite.config.js`:

```js
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { resolve } from "node:path";

// Two pages: the control panel (index.html) and the subject display
// (subject.html, its own minimal bundle).
export default defineConfig({
  plugins: [svelte()],
  build: {
    rollupOptions: {
      input: {
        index: resolve(import.meta.dirname, "index.html"),
        subject: resolve(import.meta.dirname, "subject.html"),
      },
    },
  },
  test: {
    include: ["src/**/*.test.ts"],
  },
  // Tauri: fixed port for devUrl; never watch the Rust build or the
  // Python/data trees (watching target/ locks files on Windows).
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**", "**/app/**", "**/logs/**", "**/data/**"],
    },
  },
});
```

`svelte.config.js`:

```js
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

/** @type {import("@sveltejs/vite-plugin-svelte").SvelteConfig} */
export default {
  preprocess: vitePreprocess(),
};
```

`tsconfig.json`:

```json
{
  "compilerOptions": {
    "moduleResolution": "bundler",
    "target": "ESNext",
    "module": "ESNext",
    "verbatimModuleSyntax": true,
    "isolatedModules": true,
    "resolveJsonModule": true,
    "sourceMap": true,
    "esModuleInterop": true,
    "types": ["vite/client"],
    "skipLibCheck": true,
    "checkJs": true,
    "strict": true,
    "noUnusedLocals": true,
    "noImplicitReturns": true,
    "noEmit": true
  },
  "include": ["src/**/*.d.ts", "src/**/*.ts", "src/**/*.js", "src/**/*.svelte"]
}
```

`eslint.config.js`:

```js
import js from "@eslint/js";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import ts from "typescript-eslint";

export default ts.config(
  {
    ignores: ["dist/", "node_modules/", "src-tauri/", "app/"],
  },
  js.configs.recommended,
  ...ts.configs.recommended,
  ...svelte.configs.recommended,
  ...svelte.configs.prettier,
  {
    languageOptions: {
      globals: { ...globals.browser },
    },
  },
  {
    files: ["**/*.svelte", "**/*.svelte.ts"],
    languageOptions: {
      parserOptions: { parser: ts.parser },
    },
  },
  {
    rules: {
      "no-empty": ["error", { allowEmptyCatch: true }],
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_", caughtErrorsIgnorePattern: "^_" },
      ],
    },
  },
  {
    // The typed IPC seam, enforced: only src/lib/ipc/ may touch invoke/listen.
    files: ["src/**/*.ts", "src/**/*.svelte", "src/**/*.svelte.ts"],
    ignores: ["src/lib/ipc/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          paths: [
            {
              name: "@tauri-apps/api",
              importNames: ["core", "event"],
              message: "Use lib/ipc/commands.ts and lib/ipc/events.ts.",
            },
            {
              name: "@tauri-apps/api/core",
              importNames: ["invoke"],
              message: "Use a typed wrapper from lib/ipc/commands.ts.",
            },
            {
              name: "@tauri-apps/api/event",
              importNames: ["listen", "once", "emit"],
              message: "Use listenTo(EVENTS.x, …) from lib/ipc/events.ts.",
            },
          ],
        },
      ],
    },
  }
);
```

`.prettierrc`:

```json
{
  "printWidth": 100,
  "singleQuote": false,
  "trailingComma": "es5",
  "plugins": ["prettier-plugin-svelte"],
  "overrides": [{ "files": "*.svelte", "options": { "parser": "svelte" } }]
}
```

`.prettierignore`:

```text
dist/
node_modules/
src-tauri/target/
src-tauri/gen/
package-lock.json
app/
```

- [ ] **Step 4: Page entries and placeholders**

`index.html`:

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>cube-nirs</title>
  </head>
  <body>
    <div id="app"></div>
    <script type="module" src="/src/main.ts"></script>
  </body>
</html>
```

`subject.html` (the mid-grey is inlined so the first paint is already the stimulus luminance):

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>cube-nirs subject display</title>
    <!-- The first paint is already the constant stimulus luminance. -->
    <style>
      html,
      body {
        margin: 0;
        height: 100%;
        background: #808080;
        color: #1a1a1a;
        cursor: none;
        overflow: hidden;
      }
    </style>
  </head>
  <body>
    <div id="app"></div>
    <script type="module" src="/src/subject/main.ts"></script>
  </body>
</html>
```

`src/main.ts`:

```ts
import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

const app = mount(App, { target: document.getElementById("app")! });

export default app;
```

`src/app.css` (control-panel tokens; the subject display never imports it):

```css
/* Control-panel tokens (never imported by the subject display). */
:root {
  --bg: #16181d;
  --bg-raised: #22252c;
  --bg-hover: #263041;
  --border: #3a3f48;
  --border-soft: #2c313a;
  --text: #e6e6e6;
  --text-muted: #9aa3ad;
  --text-faint: #6c7480;
  --heading: #9fb4c7;
  --accent: #2f6fb0;
  --ok: #6fbf73;
  --go: #3d8b40;
  --warn: #a8842c;
  --bad: #d06060;
  --danger: #7a2727;
  --link: #7aa7d0;
}

body {
  margin: 0;
  background: var(--bg);
  color: var(--text);
  font-family: system-ui, sans-serif;
}
```

`src/subject/main.ts`:

```ts
import { mount } from "svelte";
import App from "./App.svelte";

const app = mount(App, { target: document.getElementById("app")! });

export default app;
```

`src/App.svelte` (placeholder until Task 14):

```svelte
<main>
  <h1>cube-nirs</h1>
</main>
```

`src/subject/App.svelte` (placeholder until Task 15):

```svelte
<main></main>
```

- [ ] **Step 5: Install and check the frontend**

Run: `npm install`
If npm (≥ 11) reports `install scripts blocked ... esbuild`, run `npm install-scripts approve esbuild` (it adds an `allowScripts` entry to `package.json`; keep it).

Run: `npm run format && npm run lint && npm run check && npm run build`
Expected: prettier rewrites nothing or only whitespace, eslint prints nothing, svelte-check reports `0 ERRORS 0 WARNINGS`, vite writes `dist/index.html` and `dist/subject.html`.

- [ ] **Step 6: Crate configuration**

`src-tauri/Cargo.toml`:

```toml
[package]
name = "cube-nirs"
version = "0.1.0"
description = "cube-nirs: Rubik's Cube fNIRS session runner"
authors = ["Adam Emile Aske"]
edition = "2021"
rust-version = "1.88"
default-run = "cube-nirs"

[lib]
name = "cube_nirs_lib"
crate-type = ["staticlib", "cdylib", "rlib"]

[build-dependencies]
tauri-build = { version = "2.6", features = [] }

[dependencies]
tauri = { version = "2.11", features = [] }
tauri-plugin-dialog = "2.7"
serde = { version = "1.0", features = ["derive"] }
# preserve_order: session_log hands the dashboard the log in file order
serde_json = { version = "1.0", features = ["preserve_order"] }
csv = "1.4"
chrono = "0.4"
crossbeam-channel = "0.5"
thiserror = "1"
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
ryu = "1"
mt19937 = "3"
rand_core = "0.10"
rodio = { version = "0.22", default-features = false, features = ["playback"] }
# Statically links liblsl, built from source by CMake (ADR 0006).
lsl = { version = "0.1", optional = true }

[features]
default = ["streaming"]
streaming = ["dep:lsl"]

[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"
```

`src-tauri/build.rs`:

```rust
fn main() {
    tauri_build::build()
}
```

`src-tauri/tauri.conf.json`:

```json
{
  "$schema": "../node_modules/@tauri-apps/cli/config.schema.json",
  "productName": "cube-nirs",
  "version": "0.1.0",
  "identifier": "com.adamaske.cube-nirs",
  "build": {
    "frontendDist": "../dist",
    "devUrl": "http://localhost:5173",
    "beforeDevCommand": "npm run dev",
    "beforeBuildCommand": "npm run build"
  },
  "app": {
    "windows": [
      {
        "label": "main",
        "title": "cube-nirs",
        "url": "index.html",
        "width": 1400,
        "height": 900,
        "resizable": true
      },
      {
        "label": "subject",
        "title": "cube-nirs subject display",
        "url": "subject.html",
        "create": false,
        "visible": false,
        "decorations": false,
        "alwaysOnTop": true,
        "focus": false,
        "skipTaskbar": true
      }
    ],
    "security": {
      "csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; font-src 'self' data:"
    }
  },
  "bundle": {
    "active": true,
    "targets": ["nsis"],
    "publisher": "Adam Emile Aske",
    "homepage": "https://github.com/adamaske/cube-nirs",
    "icon": [
      "icons/32x32.png",
      "icons/128x128.png",
      "icons/128x128@2x.png",
      "icons/icon.icns",
      "icons/icon.ico"
    ],
    "windows": {
      "nsis": {
        "installMode": "currentUser"
      }
    }
  }
}
```

`src-tauri/capabilities/default.json`:

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "control panel: events, commands, directory picker and confirm dialogs",
  "windows": ["main"],
  "permissions": ["core:default", "dialog:default", "dialog:allow-open"]
}
```

`src-tauri/capabilities/subject.json`:

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "subject",
  "description": "subject display: events and commands only",
  "windows": ["subject"],
  "permissions": ["core:default"]
}
```

- [ ] **Step 7: Generate the icon set**

A mid-grey square with a dark fixation cross, rendered with the standard library, then expanded by the Tauri CLI:

```bash
mkdir -p src-tauri/icons
python3 - src-tauri/icons/app-icon.png <<'EOF'
import struct, sys, zlib
size, c = 1024, 512
def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
rows = bytearray()
for y in range(size):
    rows.append(0)
    for x in range(size):
        cross = (abs(x - c) < 60 and abs(y - c) < 340) or (abs(y - c) < 60 and abs(x - c) < 340)
        rows += bytes((0x1a, 0x1a, 0x1a, 0xff)) if cross else bytes((0x80, 0x80, 0x80, 0xff))
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)) \
    + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
EOF
npx tauri icon src-tauri/icons/app-icon.png -o src-tauri/icons
rm -rf src-tauri/icons/android src-tauri/icons/ios src-tauri/icons/app-icon.png
ls src-tauri/icons
```

Expected: the listing includes `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.icns`, `icon.ico`.

- [ ] **Step 8: Write the failing tests for the error type and the thread helper**

`src-tauri/src/error.rs` (tests; the implementation goes above them in Step 10):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_the_plain_sentence() {
        let json =
            serde_json::to_string(&AppError::msg("Choose a project directory first.")).unwrap();
        assert_eq!(json, "\"Choose a project directory first.\"");
    }

    #[test]
    fn log_err_map_replaces_the_message() {
        let raw: Result<(), String> = Err("EACCES".into());
        assert_eq!(
            raw.log_err_map("ctx", "Not writable."),
            Err(AppError::msg("Not writable."))
        );
        let passthrough: Result<u8, String> = Ok(1);
        assert_eq!(passthrough.log_err("ctx"), Ok(1));
    }
}
```

`src-tauri/src/utils/thread.rs` (tests):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panicking_thread_is_caught_and_named() {
        let handle = spawn_logged("panics-on-purpose", || panic!("boom"));
        assert_eq!(handle.thread().name(), Some("panics-on-purpose"));
        assert!(
            handle.join().is_ok(),
            "the panic must not escape the thread"
        );
    }

    #[test]
    fn panic_message_reads_str_and_string_payloads() {
        let s: Box<dyn Any + Send> = Box::new("static");
        let owned: Box<dyn Any + Send> = Box::new(String::from("owned"));
        assert_eq!(panic_message(s.as_ref()), "static");
        assert_eq!(panic_message(owned.as_ref()), "owned");
    }
}
```

`src-tauri/src/utils/mod.rs`:

```rust
pub mod thread;
```

`src-tauri/src/main.rs`:

```rust
// No console window for an installed release build on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cube_nirs_lib::run();
}
```

`src-tauri/src/lib.rs` (minimal; Task 12 replaces it):

```rust
pub mod error;
pub mod utils;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tao=error,wry=warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .run(tauri::generate_context!())
        .expect("error while running cube-nirs");
}
```

- [ ] **Step 9: Run them to verify they fail**

Run: `cd src-tauri && cargo test`
Expected: FAIL to compile (`cannot find type AppError`, `cannot find function spawn_logged`). The first build also compiles liblsl through CMake (1–3 minutes).

- [ ] **Step 10: Implement the error type and the thread helper**

`src-tauri/src/error.rs` (implementation, above the tests):

```rust
use serde::{Serialize, Serializer};

/// The error every `#[tauri::command]` returns: a user-facing sentence,
/// serialized as a plain string.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Message(String),
}

impl AppError {
    pub fn msg(message: impl Into<String>) -> AppError {
        AppError::Message(message.into())
    }
}

impl From<String> for AppError {
    fn from(message: String) -> AppError {
        AppError::Message(message)
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> AppError {
        AppError::Message(e.to_string())
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Log the error and pass the `Result` through unchanged.
pub trait LogErr<T> {
    fn log_err(self, context: &str) -> Self;
}

impl<T, E: std::fmt::Display> LogErr<T> for Result<T, E> {
    fn log_err(self, context: &str) -> Self {
        if let Err(ref e) = self {
            tracing::error!("{context}: {e}");
        }
        self
    }
}

/// Log the raw error and replace it with a user-facing message.
pub trait LogErrMap<T> {
    fn log_err_map(self, context: &str, user_msg: &str) -> Result<T, AppError>;
}

impl<T, E: std::fmt::Display> LogErrMap<T> for Result<T, E> {
    fn log_err_map(self, context: &str, user_msg: &str) -> Result<T, AppError> {
        self.map_err(|e| {
            tracing::error!("{context}: {e}");
            AppError::msg(user_msg)
        })
    }
}
```

`src-tauri/src/utils/thread.rs` (implementation, above the tests):

```rust
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread;

/// The text of a panic payload.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

/// Spawn a named thread whose panic is caught and logged instead of
/// vanishing silently. Use for every background thread.
pub fn spawn_logged<F>(name: &str, f: F) -> thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    let thread_name = name.to_string();
    thread::Builder::new()
        .name(thread_name.clone())
        .spawn(move || {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
                tracing::error!(
                    "thread '{thread_name}' panicked: {}",
                    panic_message(payload.as_ref())
                );
            }
        })
        .unwrap_or_else(|e| panic!("failed to spawn thread '{name}': {e}"))
}
```

- [ ] **Step 11: Run the Rust checks**

Run: `cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cargo test`
Expected: clippy clean; `test result: ok. 4 passed`. (The thread test prints a caught `panicked at ... boom` line to stderr; that is the test.)

Run: `cd src-tauri && cargo check --no-default-features --all-targets`
Expected: `Finished` (a build without CMake, as the spec's lint jobs use).

- [ ] **Step 12: Smoke-run the empty app (skip on a headless machine)**

Run: `npm run tauri dev`
Expected: Vite starts on port 5173, then a 1400×900 window titled `cube-nirs` shows the heading. Close it.

- [ ] **Step 13: Commit**

```bash
git add .gitignore package.json package-lock.json vite.config.js svelte.config.js tsconfig.json eslint.config.js .prettierrc .prettierignore index.html subject.html src src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/build.rs src-tauri/tauri.conf.json src-tauri/capabilities src-tauri/icons src-tauri/src
git commit -m "Scaffold the Tauri app and the Svelte/Vite toolchain"
```

---


### Task 3: Embedded trigger table (`triggers.rs`)

**Files:**
- Create: `src-tauri/src/triggers.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod triggers;`)

**Interfaces:**
- Consumes: `protocol/triggers.json` (Task 1).
- Produces: `triggers::Trigger { code: i32, name: String, meaning: String }`, `triggers::table() -> &'static [Trigger]` (file order), `triggers::code(name: &str) -> Option<i32>`.

- [ ] **Step 1: Write the failing tests**

Add `pub mod triggers;` to `src-tauri/src/lib.rs` under `pub mod error;`. Create `src-tauri/src/triggers.rs` with the tests:

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test triggers`
Expected: FAIL to compile (`cannot find function table in this scope`).

- [ ] **Step 3: Implement**

Above the tests in `src-tauri/src/triggers.rs`:

```rust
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
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test triggers`
Expected: `test result: ok. 3 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/triggers.rs src-tauri/src/lib.rs
git commit -m "Embed protocol/triggers.json in the Rust crate"
```

---

### Task 4: CPython-exact formatting (`pyfmt.rs`)

**Files:**
- Create: `src-tauri/src/pyfmt.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod pyfmt;`)

**Interfaces:**
- Consumes: nothing.
- Produces:
  - `py_float_repr(x: f64) -> String` (CPython `repr(float)`)
  - `py_round(x: f64, ndigits: usize) -> f64` (`round(x, n)`)
  - `py_sum(values: &[f64]) -> f64` (CPython ≥ 3.12 `sum`)
  - `py_isoformat(t: chrono::NaiveDateTime) -> String`
  - `py_time_time() -> f64`
  - `PyFormatter` (a `serde_json::ser::Formatter`)
  - `to_py_json<T: Serialize + ?Sized>(value: &T) -> Vec<u8>` (`json.dump(obj, f, indent=2)`)

The expected values in the tests were produced by CPython 3.14.7 (`repr`, `round`, `sum`, `json.dumps`). See `docs/research/output-byte-compat.md` for why each rule exists; `py_sum` is decision 3 at the top of this plan.

- [ ] **Step 1: Write the failing tests**

Add `pub mod pyfmt;` to `src-tauri/src/lib.rs`. Create `src-tauri/src/pyfmt.rs` with:

```rust
#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    #[test]
    #[allow(clippy::excessive_precision)] // the literals are the point
    fn float_repr_matches_cpython() {
        // (value, repr(value)) from CPython 3.14.7
        let cases: [(f64, &str); 17] = [
            (20.0, "20.0"),
            (0.2, "0.2"),
            (1788380253.4904058, "1788380253.4904058"),
            (1e16, "1e+16"),
            (1e-05, "1e-05"),
            (1e22, "1e+22"),
            (5e-324, "5e-324"),
            (-0.0, "-0.0"),
            (1788380253.00390625, "1788380253.0039062"),
            (0.0001, "0.0001"),
            (2.84, "2.84"),
            (123456789012345678.0, "1.2345678901234568e+17"),
            (1e-06, "1e-06"),
            (1e100, "1e+100"),
            (0.0, "0.0"),
            (1234567890123456.0, "1234567890123456.0"),
            (12345678901234567.0, "1.2345678901234568e+16"),
        ];
        for (value, expected) in cases {
            assert_eq!(py_float_repr(value), expected, "repr({value:e})");
        }
    }

    #[test]
    fn round_matches_cpython() {
        let cases: [(f64, usize, f64); 7] = [
            (2.675, 2, 2.67),
            (0.125, 2, 0.12),
            (0.25, 1, 0.2),
            (12.345, 1, 12.3),
            (1.0005, 3, 1.0),
            (0.35, 1, 0.3),
            (2.5, 0, 2.0),
        ];
        for (x, n, expected) in cases {
            assert_eq!(py_round(x, n), expected, "round({x}, {n})");
        }
    }

    #[test]
    fn sum_uses_compensated_summation() {
        // CPython 3.12+: sum([0.1] * 10) == 1.0; a naive fold gives 0.9999999999999999
        assert_eq!(py_sum(&[0.1; 10]), 1.0);
        assert_eq!(py_sum(&[2.84, 3.1, 7.77]), 13.709999999999999);
        assert_eq!(py_sum(&[]), 0.0);
    }

    #[test]
    fn isoformat_has_six_microsecond_digits_or_none() {
        let d = NaiveDate::from_ymd_opt(2026, 9, 2).unwrap();
        assert_eq!(
            py_isoformat(d.and_hms_opt(22, 17, 33).unwrap()),
            "2026-09-02T22:17:33"
        );
        assert_eq!(
            py_isoformat(d.and_hms_micro_opt(22, 17, 33, 490_000).unwrap()),
            "2026-09-02T22:17:33.490000"
        );
        assert_eq!(
            py_isoformat(d.and_hms_micro_opt(22, 17, 33, 490_173).unwrap()),
            "2026-09-02T22:17:33.490173"
        );
    }

    #[test]
    fn time_time_divides_nanoseconds_once() {
        assert_eq!(ns_to_seconds(1_788_380_253_000_000_000), 1_788_380_253.0);
        let ns = 1_788_380_253_490_405_800_i64;
        assert_eq!(ns_to_seconds(ns), ns as f64 / 1e9);
        assert!(py_time_time() > 1_700_000_000.0);
    }

    #[test]
    fn json_escapes_like_ensure_ascii() {
        // json.dumps("héllo ✓ 😀 \t\x7f\x1f\"\\") from CPython 3.14.7
        let got = to_py_json("h\u{e9}llo \u{2713} \u{1f600} \t\u{7f}\u{1f}\"\\");
        assert_eq!(
            String::from_utf8(got).unwrap(),
            r#""h\u00e9llo \u2713 \ud83d\ude00 \t\u007f\u001f\"\\""#
        );
    }

    #[test]
    fn json_layout_matches_indent_2() {
        #[derive(Serialize)]
        struct Probe {
            a: f64,
            e: Vec<u8>,
            o: std::collections::BTreeMap<String, u8>,
            s: &'static str,
            n: Option<f64>,
        }
        let got = to_py_json(&Probe {
            a: 20.0,
            e: vec![],
            o: Default::default(),
            s: "x",
            n: None,
        });
        assert_eq!(
            String::from_utf8(got).unwrap(),
            "{\n  \"a\": 20.0,\n  \"e\": [],\n  \"o\": {},\n  \"s\": \"x\",\n  \"n\": null\n}"
        );
    }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test pyfmt`
Expected: FAIL to compile (`cannot find function py_float_repr`).

- [ ] **Step 3: Implement**

Above the tests:

```rust
//! CPython-exact formatting for the session outputs (ADR 0004,
//! `docs/research/output-byte-compat.md`). Never format an output float with
//! `{}`, `{:?}` or serde_json's default writer: use these functions.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{NaiveDateTime, Timelike};
use serde::Serialize;
use serde_json::ser::{Formatter, PrettyFormatter};

/// `repr(float)`: shortest round-trip digits (ryu), CPython layout.
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let mut buf = ryu::Buffer::new();
    let s = buf.format_finite(x);
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (mant, exp) = match s.find('e') {
        Some(i) => (&s[..i], s[i + 1..].parse::<i32>().expect("ryu exponent")),
        None => (s, 0),
    };
    let (int_part, frac_part) = match mant.find('.') {
        Some(i) => (&mant[..i], &mant[i + 1..]),
        None => (mant, ""),
    };
    // value = 0.DIGITS x 10^decpt
    let all = format!("{int_part}{frac_part}");
    let mut decpt = int_part.len() as i32 + exp;
    let trimmed = all.trim_start_matches('0');
    decpt -= (all.len() - trimmed.len()) as i32;
    let digits = trimmed.trim_end_matches('0');
    let n = digits.len() as i32;
    let body = if decpt <= -4 || decpt > 16 {
        let e = decpt - 1;
        let sign = if e < 0 { '-' } else { '+' };
        let mantissa = if n == 1 {
            digits.to_string()
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        format!("{mantissa}e{sign}{:02}", e.abs())
    } else if decpt <= 0 {
        format!("0.{}{}", "0".repeat((-decpt) as usize), digits)
    } else if decpt < n {
        format!(
            "{}.{}",
            &digits[..decpt as usize],
            &digits[decpt as usize..]
        )
    } else {
        format!("{}{}.0", digits, "0".repeat((decpt - n) as usize))
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// `round(x, ndigits)`: correctly rounded, half-even on the exact value.
pub fn py_round(x: f64, ndigits: usize) -> f64 {
    format!("{:.*}", ndigits, x)
        .parse()
        .expect("a formatted float parses")
}

/// `sum(floats)` as CPython >= 3.12 computes it (Neumaier compensation).
pub fn py_sum(values: &[f64]) -> f64 {
    let mut result = 0.0_f64;
    let mut c = 0.0_f64;
    for &x in values {
        let t = result + x;
        if result.abs() >= x.abs() {
            c += (result - t) + x;
        } else {
            c += (x - t) + result;
        }
        result = t;
    }
    if c != 0.0 && c.is_finite() {
        result += c;
    }
    result
}

/// `datetime.isoformat()` for a naive datetime: six microsecond digits, or
/// none when the microsecond field is zero.
pub fn py_isoformat(t: NaiveDateTime) -> String {
    let us = t.nanosecond() / 1_000;
    let base = t.format("%Y-%m-%dT%H:%M:%S").to_string();
    if us == 0 {
        base
    } else {
        format!("{base}.{us:06}")
    }
}

/// `time.time()`: integer nanoseconds divided once, exact seconds special-cased.
pub fn py_time_time() -> f64 {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after 1970")
        .as_nanos() as i64;
    ns_to_seconds(ns)
}

fn ns_to_seconds(ns: i64) -> f64 {
    if ns % 1_000_000_000 == 0 {
        (ns / 1_000_000_000) as f64
    } else {
        ns as f64 / 1e9
    }
}

/// `json.dump(obj, f, indent=2)` layout with CPython float repr and
/// `ensure_ascii` escaping.
pub struct PyFormatter {
    pretty: PrettyFormatter<'static>,
}

impl Default for PyFormatter {
    fn default() -> Self {
        PyFormatter {
            pretty: PrettyFormatter::with_indent(b"  "),
        }
    }
}

impl Formatter for PyFormatter {
    fn write_f64<W: ?Sized + io::Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(py_float_repr(value).as_bytes())
    }

    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        for ch in fragment.chars() {
            if (' '..='~').contains(&ch) {
                writer.write_all(&[ch as u8])?;
            } else {
                let mut units = [0u16; 2];
                for unit in ch.encode_utf16(&mut units) {
                    write!(writer, "\\u{:04x}", unit)?;
                }
            }
        }
        Ok(())
    }

    fn begin_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_array(w)
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_array(w)
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.pretty.begin_array_value(w, first)
    }

    fn end_array_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_array_value(w)
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_object(w)
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_object(w)
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.pretty.begin_object_key(w, first)
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.begin_object_value(w)
    }

    fn end_object_value<W: ?Sized + io::Write>(&mut self, w: &mut W) -> io::Result<()> {
        self.pretty.end_object_value(w)
    }
}

/// Serialize exactly as `json.dump(value, f, indent=2)` would. No trailing newline.
pub fn to_py_json<T: Serialize + ?Sized>(value: &T) -> Vec<u8> {
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, PyFormatter::default());
    value
        .serialize(&mut ser)
        .expect("serializing into memory cannot fail");
    out
}
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test pyfmt`
Expected: `test result: ok. 7 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/pyfmt.rs src-tauri/src/lib.rs
git commit -m "Add CPython-exact float, round, sum, isoformat and JSON formatting"
```

---

### Task 5: Scrambles identical to `scripts/scramble.py` (`scramble.rs`)

**Files:**
- Create: `src-tauri/src/scramble.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod scramble;`)

**Interfaces:**
- Consumes: nothing.
- Produces: `scramble::PyRandom` (`new(seed: i64)`, `getrandbits(k: u32) -> u32`, `randbelow(n: u32) -> u32`, `choice(&[T]) -> &T`), `scramble::generate(length: u32, seed: i64) -> String`.

Expected values come from CPython 3.14.7 `random.Random(seed)` and `scripts/scramble.py`; seed 42 and 43 are the two scrambles in `tests/fixtures/pre_refactor_log.json`.

- [ ] **Step 1: Write the failing tests**

Add `pub mod scramble;` to `src-tauri/src/lib.rs`. Create `src-tauri/src/scramble.rs` with:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn getrandbits_matches_cpython() {
        // [random.Random(s).getrandbits(32) for _ in range(3)], CPython 3.14.7
        let cases: [(i64, [u32; 3]); 5] = [
            (42, [2746317213, 478163327, 107420369]),
            (-42, [2746317213, 478163327, 107420369]),
            (0, [3626764237, 1654615998, 3255389356]),
            (1788380253, [1394749194, 698152413, 1627628571]),
            ((1 << 40) + 5, [2166296868, 2220160828, 1153647273]),
        ];
        for (seed, expected) in cases {
            let mut r = PyRandom::new(seed);
            let got = [r.getrandbits(32), r.getrandbits(32), r.getrandbits(32)];
            assert_eq!(got, expected, "seed {seed}");
        }
    }

    #[test]
    fn randbelow_matches_cpython() {
        let mut r = PyRandom::new(42);
        let got: Vec<u32> = (0..10).map(|_| r.randbelow(6)).collect();
        assert_eq!(got, vec![5, 0, 0, 5, 2, 1, 1, 1, 5, 0]);
    }

    #[test]
    fn scrambles_match_scripts_scramble_py() {
        let cases: [(i64, &str); 5] = [
            (42, "B U2 L D B F R U D F2 U2 D2 B2 F' D' F' U B' L' D"),
            (43, "U' B R' B2 U' F' U2 R2 L2 F' R U R U F' D' F2 L2 D' U"),
            (
                0,
                "R' U' F' R' L2 D2 L U2 L2 B2 D' U2 B' R2 U' R' F2 D2 R' F'",
            ),
            (
                1788380253,
                "L R2 D' U L R2 B R' D L B' U D' B2 D2 F' B D R B'",
            ),
            (
                (1 << 40) + 5,
                "F2 L2 U2 D B2 D B' U2 D' R L' D2 U B' U R D2 F R F'",
            ),
        ];
        for (seed, expected) in cases {
            assert_eq!(generate(20, seed), expected, "seed {seed}");
        }
    }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test scramble`
Expected: FAIL to compile (`cannot find type PyRandom`).

- [ ] **Step 3: Implement**

Above the tests:

```rust
//! Random-move scramble generator, identical to `scripts/scramble.py` for
//! every seed: CPython's `random.Random(int)` over MT19937.

const FACES: [&str; 6] = ["U", "D", "L", "R", "F", "B"];
const SUFFIX: [&str; 3] = ["", "'", "2"];

/// The subset of CPython's `random.Random` the scramble uses.
pub struct PyRandom(mt19937::MT19937);

impl PyRandom {
    /// `random.Random(seed)`: `init_by_array` over the 32-bit little-endian
    /// limbs of `abs(seed)`, at least one limb.
    pub fn new(seed: i64) -> PyRandom {
        let mut n = seed.unsigned_abs();
        let mut key = Vec::new();
        loop {
            key.push((n & 0xffff_ffff) as u32);
            n >>= 32;
            if n == 0 {
                break;
            }
        }
        PyRandom(mt19937::MT19937::new_with_slice_seed(&key))
    }

    /// `getrandbits(k)` for `1 <= k <= 32`.
    pub fn getrandbits(&mut self, k: u32) -> u32 {
        use rand_core::Rng;
        self.0.next_u32() >> (32 - k)
    }

    /// `_randbelow_with_getrandbits(n)`.
    pub fn randbelow(&mut self, n: u32) -> u32 {
        let k = 32 - n.leading_zeros();
        let mut r = self.getrandbits(k);
        while r >= n {
            r = self.getrandbits(k);
        }
        r
    }

    /// `choice(seq)`.
    pub fn choice<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.randbelow(items.len() as u32) as usize]
    }
}

fn axis(face: &str) -> u8 {
    match face {
        "U" | "D" => 0,
        "L" | "R" => 1,
        _ => 2,
    }
}

/// `scripts/scramble.py::generate(length, seed)`.
pub fn generate(length: u32, seed: i64) -> String {
    let mut rng = PyRandom::new(seed);
    let mut moves: Vec<String> = Vec::new();
    let mut prev_face: Option<&str> = None;
    let mut prev_axis: Option<u8> = None;
    for _ in 0..length {
        let face = loop {
            let face = *rng.choice(&FACES);
            if Some(face) == prev_face {
                continue;
            }
            if moves.len() >= 2
                && Some(axis(face)) == prev_axis
                && Some(axis(&moves[moves.len() - 2][..1])) == prev_axis
            {
                continue;
            }
            break face;
        };
        let suffix = *rng.choice(&SUFFIX);
        moves.push(format!("{face}{suffix}"));
        prev_face = Some(face);
        prev_axis = Some(axis(face));
    }
    moves.join(" ")
}
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test scramble`
Expected: `test result: ok. 3 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/scramble.rs src-tauri/src/lib.rs
git commit -m "Port the scramble generator with CPython-exact MT19937 seeding"
```

---

### Task 6: The session contract (`session/mod.rs`)

**Files:**
- Create: `src-tauri/src/session/mod.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod session;`)

**Interfaces:**
- Consumes: `triggers::table()` (Task 3), `pyfmt::py_float_repr` (Task 4).
- Produces, all in `crate::session`:
  - `State` (snake_case serde; methods `as_str`, `is_self_paced`, `is_timed`, `is_over`)
  - `AdvanceMode { Experimenter, Subject, Both }` (default `Both`) and `AdvanceSource { Experimenter, Subject }`, both with `as_str`
  - `SessionConfig` (Python field order, `Default`, `validate() -> Result<(), String>`)
  - `Stream`, `TriggerNames`, `Marker { code: i32, name, t_wall: f64, t_lsl: Option<f64> }` with `t()`
  - `TrialRecord` (`new(trial, scramble)`, `break_s: Option<f64>` skipped when `None`)
  - `SessionLog` (log key order; `ended: Option<String>` skipped when `None`)
  - `Snapshot` (`idle(AdvanceMode)`), `TickPayload { state, trial, remaining: Option<f64>, elapsed: Option<f64> }`, `CommandReply { accepted, reason }`
  - `SolveRow` and `SessionRow`, each with `HEADER` and `cells() -> Vec<String>`

Later tasks add their `pub mod …;` lines below this file's `//!` header (an inner doc comment must stay first).

- [ ] **Step 1: Write the failing tests**

Add `pub mod session;` to `src-tauri/src/lib.rs`. Create `src-tauri/src/session/mod.rs` with:

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test session::tests`
Expected: FAIL to compile (`cannot find struct SessionConfig`).

- [ ] **Step 3: Implement**

Above the tests:

```rust
//! The session contract: config, states, the JSON log and CSV rows, and the
//! snapshot/event payloads the windows receive. Field order in every
//! serialized struct is the Python insertion order (byte compatibility).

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
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test session::tests`
Expected: `test result: ok. 6 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/session/mod.rs src-tauri/src/lib.rs
git commit -m "Add the session contract: config, states, log, rows, snapshot"
```

---

### Task 7: Project-directory store (`session/store.rs`)

**Files:**
- Create: `src-tauri/src/session/store.rs`
- Modify: `src-tauri/src/session/mod.rs` (add `pub mod store;` below the `//!` header)

**Interfaces:**
- Consumes: `SessionLog`, `SolveRow`, `SessionRow` (Task 6); `pyfmt::to_py_json` (Task 4).
- Produces:
  - `store::Store` (`Clone`) with:
    - `open(root: &Path) -> Result<Store, String>`, which validates the directory and creates `logs/` and `data/`
    - `root()`, `solves_csv()`, `sessions_csv()`, `log_path(base)`
    - `save_json(base, &SessionLog)`, `append_solve(&SolveRow)`, `append_session(&SessionRow)`
    - `next_session_number(subject) -> Result<u32, String>`
    - `list_sessions()` and `list_solves()`, each `-> Result<Vec<CsvRow>, String>`
    - `read_log(base) -> Result<serde_json::Value, String>`
  - `store::CsvRow = HashMap<String, String>`
  - `store::testing::temp_dir(tag) -> PathBuf` (test-only)

- [ ] **Step 1: Write the failing tests**

Add `pub mod store;` below the `//!` header of `src-tauri/src/session/mod.rs`. Create `src-tauri/src/session/store.rs` with the test support and tests (ports of `tests/test_store.py` plus CSV byte checks):

```rust
#[cfg(test)]
pub mod testing {
    use std::path::PathBuf;

    /// A fresh empty directory under the system temp dir.
    pub fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cube-nirs-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::testing::temp_dir;
    use super::*;

    fn session_row(subject: u32, session: u32, log: &str) -> SessionRow {
        SessionRow {
            subject,
            session,
            date: "x".into(),
            trials_completed: 1,
            trials_planned: 1,
            mean_solve_s: Some(1.0),
            best_solve_s: Some(1.0),
            completed: true,
            log: log.into(),
            comment: String::new(),
        }
    }

    fn solve_row() -> SolveRow {
        SolveRow {
            subject: 1,
            session: 1,
            trial: 1,
            date: "d".into(),
            plan_s: 1.0,
            solve_s: 2.0,
            dnf: false,
            break_s: None,
            scramble: "R U".into(),
        }
    }

    #[test]
    fn open_creates_layout_and_rejects_missing_dir() {
        let dir = temp_dir("open");
        let store = Store::open(&dir).unwrap();
        assert!(dir.join("logs").is_dir() && dir.join("data").is_dir());
        assert_eq!(store.root(), dir.canonicalize().unwrap());
        let err = Store::open(&dir.join("missing")).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn next_session_number_empty() {
        let store = Store::open(&temp_dir("next-empty")).unwrap();
        assert_eq!(store.next_session_number(1), Ok(1));
    }

    #[test]
    fn next_session_number_increments_per_subject() {
        let store = Store::open(&temp_dir("next-inc")).unwrap();
        store.append_session(&session_row(1, 3, "a")).unwrap();
        store.append_session(&session_row(2, 7, "b")).unwrap();
        assert_eq!(store.next_session_number(1), Ok(4));
        assert_eq!(store.next_session_number(2), Ok(8));
        assert_eq!(store.next_session_number(3), Ok(1));
    }

    #[test]
    fn read_log_rejects_path_traversal() {
        let store = Store::open(&temp_dir("traversal")).unwrap();
        for bad in ["../secrets", "..", ".hidden", "a/b", "a\\b", ""] {
            assert!(store.read_log(bad).is_err(), "{bad} should be refused");
        }
        assert_eq!(store.read_log("nope"), Err("no log 'nope'".to_string()));
    }

    #[test]
    fn csv_header_written_once_with_crlf() {
        let store = Store::open(&temp_dir("header")).unwrap();
        store.append_solve(&solve_row()).unwrap();
        store.append_solve(&solve_row()).unwrap();
        let bytes = fs::read_to_string(store.solves_csv()).unwrap();
        assert_eq!(
            bytes,
            "subject,session,trial,date,plan_s,solve_s,dnf,break_s,scramble\r\n\
             1,1,1,d,1.0,2.0,0,,R U\r\n\
             1,1,1,d,1.0,2.0,0,,R U\r\n"
        );
        let rows = store.list_solves().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["scramble"], "R U");
    }

    #[test]
    fn csv_quotes_like_python_excel_dialect() {
        let store = Store::open(&temp_dir("quote")).unwrap();
        let mut row = session_row(1, 1, "l");
        row.comment = "has, comma \"and quotes\"".into();
        row.mean_solve_s = None;
        store.append_session(&row).unwrap();
        let text = fs::read_to_string(store.sessions_csv()).unwrap();
        assert!(
            text.ends_with("1,1,x,1,1,,1.0,1,l,\"has, comma \"\"and quotes\"\"\"\r\n"),
            "{text}"
        );
    }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test session::store`
Expected: FAIL to compile (`cannot find type Store`).

- [ ] **Step 3: Implement**

Above the test code:

```rust
//! File I/O for session outputs. The only module that knows the
//! project-directory layout: `logs/<base>.json`, `data/solves.csv`,
//! `data/sessions.csv`.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use super::{SessionLog, SessionRow, SolveRow};
use crate::pyfmt::to_py_json;

/// One CSV row keyed by header (what `csv.DictReader` yields).
pub type CsvRow = HashMap<String, String>;

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    log_dir: PathBuf,
    data_dir: PathBuf,
}

impl Store {
    /// Validate a project directory: it exists, `logs/` and `data/` can be
    /// created, and it is writable.
    pub fn open(root: &Path) -> Result<Store, String> {
        if !root.is_dir() {
            return Err(format!(
                "Project directory {} does not exist.",
                root.display()
            ));
        }
        let root = root
            .canonicalize()
            .map_err(|e| format!("Project directory {}: {e}", root.display()))?;
        let log_dir = root.join("logs");
        let data_dir = root.join("data");
        for dir in [&log_dir, &data_dir] {
            fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        }
        let probe = data_dir.join(".cube-nirs-write-test");
        fs::write(&probe, b"")
            .map_err(|e| format!("Project directory {} is not writable: {e}", root.display()))?;
        let _ = fs::remove_file(&probe);
        Ok(Store {
            root,
            log_dir,
            data_dir,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn solves_csv(&self) -> PathBuf {
        self.data_dir.join("solves.csv")
    }

    pub fn sessions_csv(&self) -> PathBuf {
        self.data_dir.join("sessions.csv")
    }

    pub fn log_path(&self, base: &str) -> PathBuf {
        self.log_dir.join(format!("{base}.json"))
    }

    // ---- write side (the driver) ------------------------------------------

    pub fn save_json(&self, base: &str, log: &SessionLog) -> Result<(), String> {
        let path = self.log_path(base);
        fs::write(&path, to_py_json(log))
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))
    }

    pub fn append_solve(&self, row: &SolveRow) -> Result<(), String> {
        append_csv(&self.solves_csv(), &SolveRow::HEADER, &row.cells())
    }

    pub fn append_session(&self, row: &SessionRow) -> Result<(), String> {
        append_csv(&self.sessions_csv(), &SessionRow::HEADER, &row.cells())
    }

    // ---- read side (setup zone, dashboard) --------------------------------

    pub fn next_session_number(&self, subject: u32) -> Result<u32, String> {
        let rows = read_csv(&self.sessions_csv())?;
        let max = rows
            .iter()
            .filter(|r| r.get("subject").and_then(|s| s.parse::<u32>().ok()) == Some(subject))
            .filter_map(|r| r.get("session").and_then(|s| s.parse::<u32>().ok()))
            .max();
        Ok(max.map_or(1, |m| m + 1))
    }

    pub fn list_sessions(&self) -> Result<Vec<CsvRow>, String> {
        read_csv(&self.sessions_csv())
    }

    pub fn list_solves(&self) -> Result<Vec<CsvRow>, String> {
        read_csv(&self.solves_csv())
    }

    /// Read `logs/<base>.json`; `base` may not contain a path separator or
    /// start with a dot.
    pub fn read_log(&self, base: &str) -> Result<serde_json::Value, String> {
        let not_found = || format!("no log '{base}'");
        if base.is_empty() || base.contains('/') || base.contains('\\') || base.starts_with('.') {
            return Err(not_found());
        }
        let text = fs::read_to_string(self.log_path(base)).map_err(|_| not_found())?;
        serde_json::from_str(&text).map_err(|e| format!("log '{base}' is not valid JSON: {e}"))
    }
}

/// `csv.DictWriter` append: CRLF terminators, header only for a new file.
fn append_csv(path: &Path, header: &[&str], cells: &[String]) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Cannot append to {}: {e}", path.display());
    let new = !path.exists();
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .map_err(|e| err(&e))?;
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(file);
    if new {
        writer.write_record(header).map_err(|e| err(&e))?;
    }
    writer.write_record(cells).map_err(|e| err(&e))?;
    writer.flush().map_err(|e| err(&e))
}

fn read_csv(path: &Path) -> Result<Vec<CsvRow>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let err = |e: &dyn std::fmt::Display| format!("Cannot read {}: {e}", path.display());
    let mut reader = csv::Reader::from_path(path).map_err(|e| err(&e))?;
    let headers = reader.headers().map_err(|e| err(&e))?.clone();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| err(&e))?;
        rows.push(
            headers
                .iter()
                .zip(record.iter())
                .map(|(h, v)| (h.to_string(), v.to_string()))
                .collect(),
        );
    }
    Ok(rows)
}
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test session::store`
Expected: `test result: ok. 6 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/session/store.rs src-tauri/src/session/mod.rs
git commit -m "Add the store: JSON log, CRLF CSV append, dashboard reads"
```

---


### Task 8: The engine state machine (`session/engine.rs`)

**Files:**
- Create: `src-tauri/src/session/engine.rs`
- Modify: `src-tauri/src/session/mod.rs` (add `pub mod engine;`)

**Interfaces:**
- Consumes: everything in `crate::session` (Task 6), `pyfmt::{py_isoformat, py_round, py_sum}` (Task 4), `scramble::generate` (Task 5), `triggers::code` (Task 3).
- Produces:
  - Constants `TICK_INTERVAL: f64 = 0.2` and `MIN_DWELL_S: f64 = 0.5`.
  - `Command { Advance { from_state: String }, Dnf, Abort }` and `Control { id: u64, command: Command }`.
  - `Effect`, with variants `SetState(Snapshot)`, `Republish(Snapshot)`, `Mark { code: i32, name: &'static str }`, `MarkerPushed(Marker)`, `SaveJson(Box<SessionLog>)`, `Beep(u8)`, `Tick(TickPayload)`, `TrialCompleted(TrialRecord)`, `DnfFlagged { trial: u32 }`, `Rejected { command: &'static str, reason: String }`, `AppendSolve(SolveRow)`, `AppendSession(SessionRow)`, `Reply { id: u64, accepted: bool, reason: String }`, `Ended { completed: bool, error: Option<String> }`.
  - `trait Effects { fn apply(&mut self, effect: Effect) -> Result<Option<Marker>, String>; }` must return `Ok(Some(marker))` for `Mark`; an `Err` applies abort semantics.
  - `Started { local: NaiveDateTime, epoch_s: i64 }`.
  - `Engine`:
    - `new(config, advance_mode, started, dwell_s)`
    - accessors `base()`, `state()`, `config()`, `log()`, `is_finished()`, `snapshot()`
    - `next_wakeup() -> Option<f64>`
    - `start(now, local, fx)`, `step(now, local, controls: Vec<Control>, fx)`, `fail(now, local, error: String, fx)`
  - Test-only `engine::testing`: `Script`, `Harness`, `label()`, `run_happy_path()`, `fixture_config()`, `fixture_local()` (Task 9 uses them).

How this maps to `app/server/engine.py` (read it side by side):

| `engine.py` | `engine.rs` |
|---|---|
| `_run` flow | `end_block` + `begin_trial` + `end_completed` |
| `_timed_block` | `deadline` + `tick_if_due` |
| `_self_paced_block` | `advance_pending` consumed in `step_inner` |
| `advance` / `flag_dnf` / `abort` | `handle` |
| `_mark` | `mark` |
| `_finish_aborted` + `finally` | `finish_aborted` + `finalize` |

Rejection strings are the Python ones, with `!r` rendered as single quotes.

- [ ] **Step 1: Write the harness and the failing tests**

Add `pub mod engine;` below the `//!` header of `src-tauri/src/session/mod.rs`. Create `src-tauri/src/session/engine.rs` with the test harness and tests. They cover every case in `tests/test_engine.py` plus effect ordering, abort from every live state, and the panic path:

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test session::engine`
Expected: FAIL to compile (`cannot find type Engine`, `cannot find type Effect`).

- [ ] **Step 3: Implement the engine**

Above the test code:

```rust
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
```

- [ ] **Step 4: Run them to verify they pass**

Run: `cd src-tauri && cargo test session::engine`
Expected: `test result: ok. 25 passed`

- [ ] **Step 5: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/session/engine.rs src-tauri/src/session/mod.rs
git commit -m "Port the session engine as a pure state machine with effect executor"
```

---

### Task 9: Byte-compatibility golden tests

**Files:**
- Create: `src-tauri/tests/fixtures/pre_refactor_log.json`, `pre_refactor_solves.csv`, `pre_refactor_sessions.csv` (copied; the Python copies stay until Task 18)
- Create: `scripts/gen_golden_fixtures.py`
- Create (generated by the script, committed): `src-tauri/tests/fixtures/golden_log.json`, `golden_solves.csv`, `golden_sessions.csv`
- Create: `src-tauri/src/session/compat_tests.rs`
- Modify: `src-tauri/src/session/mod.rs` (add `#[cfg(test)] mod compat_tests;`)

**Interfaces:**
- Consumes: `engine::testing::{fixture_config, run_happy_path, Harness, Script}` and `engine::{Command, Effect}` (Task 8); `store::Store`, `store::testing::temp_dir` (Task 7).
- Produces: fixtures and tests only.

Test (a) is the spec's normalized comparison from `tests/test_compat.py`, with key order asserted. Test (b) is the raw-bytes golden. `scripts/gen_golden_fixtures.py` builds a scripted two-trial session the way `engine.py` builds its dict and writes it with the Python `Store`. The Rust test drives the Rust engine through the same script and compares bytes. The stamps are chosen to exercise the rules the normalized test hides: an exact 1/256 s wall time (ties), nonlinear LSL times (rounding), a `é` and a quoted, comma-containing comment (escaping, CSV quoting), and a microsecond-zero start time.

- [ ] **Step 1: Copy the Python fixtures**

```bash
mkdir -p src-tauri/tests/fixtures
cp tests/fixtures/pre_refactor_log.json tests/fixtures/pre_refactor_solves.csv tests/fixtures/pre_refactor_sessions.csv src-tauri/tests/fixtures/
```

- [ ] **Step 2: Write the failing tests**

Add below the `//!` header of `src-tauri/src/session/mod.rs`:

```rust
#[cfg(test)]
mod compat_tests;
```

Create `src-tauri/src/session/compat_tests.rs`:

```rust
//! Byte compatibility with the Python outputs (ADR 0004).
//!
//! (a) `pre_refactor_*`: the fixture session through the engine and the real
//!     store, timestamps normalized, key order asserted (`tests/test_compat.py`).
//! (b) `golden_*`: a fully deterministic session compared byte for byte with
//!     what the Python Store wrote for the same inputs
//!     (`scripts/gen_golden_fixtures.py`).

use std::fs;
use std::path::PathBuf;

use chrono::NaiveDate;
use serde_json::Value;

use super::engine::testing::{fixture_config, run_happy_path, Harness, Script};
use super::engine::{Command, Effect};
use super::store::testing::temp_dir;
use super::store::Store;
use super::{SessionConfig, State};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// Replay every file effect of a harness run into a real store.
fn write_outputs(h: &Harness, store: &Store) {
    for effect in h.effects() {
        match effect {
            Effect::SaveJson(log) => store.save_json(h.engine.base(), &log).unwrap(),
            Effect::AppendSolve(row) => store.append_solve(&row).unwrap(),
            Effect::AppendSession(row) => store.append_session(&row).unwrap(),
            _ => {}
        }
    }
}

const TIME_KEYS: [&str; 9] = [
    "t_wall",
    "t_lsl",
    "t_rest_pre",
    "t_plan",
    "t_solve",
    "t_rest_post",
    "plan_s",
    "solve_s",
    "break_s",
];

fn normalize(value: &Value, key: Option<&str>) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), normalize(v, Some(k))))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| normalize(v, key)).collect()),
        Value::Number(_) if key.is_some_and(|k| TIME_KEYS.contains(&k)) => {
            Value::String("<t>".into())
        }
        _ if matches!(key, Some("started") | Some("ended")) => Value::String("<stamp>".into()),
        _ => value.clone(),
    }
}

/// Every object's keys, depth first, in document order.
fn key_order(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                key_order(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| key_order(v, out)),
        _ => {}
    }
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(text.as_bytes());
    reader
        .records()
        .map(|r| r.unwrap().iter().map(str::to_string).collect())
        .collect()
}

fn normalize_csv(rows: Vec<Vec<String>>, timing: &[&str]) -> Vec<Vec<String>> {
    let header = rows[0].clone();
    let idx = |name: &str| header.iter().position(|h| h == name).unwrap();
    rows.into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            if i > 0 {
                for col in timing {
                    let c = idx(col);
                    if !row[c].is_empty() {
                        row[c] = "<t>".into();
                    }
                }
                row[idx("date")] = "<date>".into();
                if let Some(c) = header.iter().position(|h| h == "log") {
                    row[c] = row[c].split_at(row[c].len() - 15).0.to_string();
                }
            }
            row
        })
        .collect()
}

#[test]
fn json_log_matches_pre_refactor_schema() {
    let mut h = Harness::new(fixture_config(), 0.0);
    run_happy_path(&mut h, &[]);
    let store = Store::open(&temp_dir("compat-json")).unwrap();
    write_outputs(&h, &store);

    let got: Value =
        serde_json::from_str(&fs::read_to_string(store.log_path(h.engine.base())).unwrap())
            .unwrap();
    let expected: Value =
        serde_json::from_str(&fs::read_to_string(fixture("pre_refactor_log.json")).unwrap())
            .unwrap();
    assert_eq!(normalize(&got, None), normalize(&expected, None));
    let (mut got_keys, mut expected_keys) = (Vec::new(), Vec::new());
    key_order(&got, &mut got_keys);
    key_order(&expected, &mut expected_keys);
    assert_eq!(got_keys, expected_keys);
}

#[test]
fn csvs_match_pre_refactor_schema() {
    let mut h = Harness::new(fixture_config(), 0.0);
    run_happy_path(&mut h, &[]);
    let store = Store::open(&temp_dir("compat-csv")).unwrap();
    write_outputs(&h, &store);

    for (got_path, fixture_name, timing) in [
        (
            store.solves_csv(),
            "pre_refactor_solves.csv",
            &["plan_s", "solve_s", "break_s"][..],
        ),
        (
            store.sessions_csv(),
            "pre_refactor_sessions.csv",
            &["mean_solve_s", "best_solve_s"][..],
        ),
    ] {
        let got = csv_rows(&fs::read_to_string(got_path).unwrap());
        let expected = csv_rows(&fs::read_to_string(fixture(fixture_name)).unwrap());
        assert_eq!(got[0], expected[0], "{fixture_name} header");
        assert_eq!(
            normalize_csv(got, timing),
            normalize_csv(expected, timing),
            "{fixture_name} rows"
        );
    }
}

/// The scripted session `scripts/gen_golden_fixtures.py` describes.
#[allow(clippy::excessive_precision)] // 1788380253.00390625 is an exact 1/256 multiple on purpose
fn golden_run() -> Harness {
    let stamps = (0..12)
        .map(|k: u32| {
            (
                1788380253.00390625 + f64::from(k) * 1.5,
                Some(5000.125 + f64::from(k * k) * 0.3701),
            )
        })
        .collect();
    let started = NaiveDate::from_ymd_opt(2026, 9, 2)
        .unwrap()
        .and_hms_opt(22, 17, 33)
        .unwrap();
    let config = SessionConfig {
        comment: "golden, \"quoted\" \u{e9}".into(),
        ..fixture_config()
    };
    let mut h = Harness::with(
        config,
        0.0,
        started,
        Script {
            stamps,
            ..Script::default()
        },
    );
    let advance = |h: &mut Harness| assert!(h.advance().0, "advance from {:?}", h.engine.state());

    // The harness clock starts at 1000.0 (configured entered there).
    h.set_now(1001.0);
    advance(&mut h); // configured -> rest_pre (deadline 1001.2)
    h.set_now(1001.3);
    h.wait(0.0); // rest_pre -> plan
    h.set_now(1002.0);
    advance(&mut h); // plan -> solve
    h.set_now(1003.0);
    advance(&mut h); // solve -> rest_post (deadline 1003.2)
    h.set_now(1003.3);
    h.wait(0.0); // rest_post -> break, entered at 1003.3
    h.set_now(1010.37);
    advance(&mut h); // break -> rest_pre, trial 2 (deadline 1010.57)
    h.set_now(1010.6);
    h.wait(0.0); // -> plan
    h.set_now(1011.0);
    advance(&mut h); // plan -> solve
    h.set_now(1011.5);
    assert!(h.cmd(Command::Dnf).0);
    h.set_now(1012.0);
    advance(&mut h); // solve -> rest_post (deadline 1012.2)
    h.local = NaiveDate::from_ymd_opt(2026, 9, 2)
        .unwrap()
        .and_hms_micro_opt(22, 18, 5, 123_456)
        .unwrap();
    h.set_now(1012.3);
    h.wait(0.0); // rest_post -> done
    assert_eq!(h.engine.state(), State::Done);
    h
}

#[test]
fn golden_outputs_are_byte_identical_to_python() {
    let h = golden_run();
    let store = Store::open(&temp_dir("compat-golden")).unwrap();
    write_outputs(&h, &store);

    let pairs = [
        (store.log_path(h.engine.base()), "golden_log.json"),
        (store.solves_csv(), "golden_solves.csv"),
        (store.sessions_csv(), "golden_sessions.csv"),
    ];
    for (got, name) in pairs {
        let got = fs::read(got).unwrap();
        let expected = fs::read(fixture(name)).unwrap();
        assert!(
            got == expected,
            "{name} differs\n--- rust ---\n{}\n--- python ---\n{}",
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(&expected)
        );
    }
}
```

- [ ] **Step 3: Run them to verify the golden test fails**

Run: `cd src-tauri && cargo test compat`
Expected: `json_log_matches_pre_refactor_schema` and `csvs_match_pre_refactor_schema` PASS; `golden_outputs_are_byte_identical_to_python` FAILS with `No such file or directory` for `golden_log.json`.

- [ ] **Step 4: Write the fixture generator**

`scripts/gen_golden_fixtures.py`:

```python
#!/usr/bin/env python3
"""Write the deterministic golden fixtures for the Rust byte-compat test.

The Rust test (src-tauri/src/session/compat_tests.rs) drives the Rust engine
through a scripted two-trial session (DNF on trial 2) with fixed marker
stamps, fixed engine clock readings and fixed local datetimes. This script
builds the same session the way app/server/engine.py builds its dict and
writes it with the Python Store, so the fixture bytes are what the Python
code writes for those inputs.

Run from the repo root while the Python code still exists:

    python scripts/gen_golden_fixtures.py [--out src-tauri/tests/fixtures]
"""
import argparse
import datetime as dt
import os
import shutil
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from app.server.engine import SessionConfig  # noqa: E402
from app.server.store import Store  # noqa: E402
from scripts import scramble  # noqa: E402
from scripts.triggers import TRIGGERS, code  # noqa: E402

# Marker push order for the scripted session.
NAMES = ["SESSION_START", "REST_PRE", "PLAN", "SOLVE", "REST_POST", "BREAK",
         "REST_PRE", "PLAN", "SOLVE", "REST_POST", "DNF", "SESSION_END"]

# Engine clock readings (seconds) the Rust test uses; only the break length
# reaches the output: break entered at 1003.3, advanced at 1010.37.
BREAK_ENTERED = 1003.3
BREAK_ADVANCED = 1010.37

STARTED = dt.datetime(2026, 9, 2, 22, 17, 33)            # microsecond 0
ENDED = dt.datetime(2026, 9, 2, 22, 18, 5, 123456)


def stamp(k):
    return {"code": code(NAMES[k]), "name": NAMES[k],
            "t_wall": 1788380253.00390625 + k * 1.5,
            "t_lsl": 5000.125 + k * k * 0.3701}


def trial(i, seed, marks, first):
    t = {"trial": i, "scramble": scramble.generate(20, seed), "dnf": False,
         "t_rest_pre": marks[first]["t_lsl"], "t_plan": marks[first + 1]["t_lsl"],
         "t_solve": marks[first + 2]["t_lsl"], "t_rest_post": marks[first + 3]["t_lsl"]}
    t["plan_s"] = round(t["t_solve"] - t["t_plan"], 3)
    t["solve_s"] = round(t["t_rest_post"] - t["t_solve"], 3)
    return t


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out", default=os.path.join(ROOT, "src-tauri", "tests", "fixtures"))
    args = p.parse_args()

    cfg = SessionConfig(subject=1, session=1, trials=2, rest_pre=0.2, rest_post=0.2,
                        seed=42, no_lsl=True, no_beep=True,
                        comment='golden, "quoted" é')
    base = f"sub-01_ses-01_{STARTED.strftime('%Y%m%d_%H%M%S')}"
    marks = [stamp(k) for k in range(len(NAMES))]

    t1 = trial(1, 42, marks, 1)
    t1["break_s"] = round(BREAK_ADVANCED - BREAK_ENTERED, 1)
    t2 = trial(2, 43, marks, 6)
    t2["dnf"] = True

    log = {
        "subject": cfg.subject, "session": cfg.session,
        "started": STARTED.isoformat(),
        "params": cfg.params_dict(), "seed": 42,
        "stream": {"name": cfg.stream_name, "type": cfg.stream_type,
                   "source_id": cfg.source_id},
        "triggers": {c: n for c, (n, _) in TRIGGERS.items()},
        "markers": marks, "trials": [t1, t2], "completed": True,
        "ended": ENDED.isoformat(),
    }

    tmp = tempfile.mkdtemp()
    try:
        store = Store(tmp)
        store.save_json(base, log)
        for t in (t1, t2):
            store.append_solve({
                "subject": 1, "session": 1, "trial": t["trial"],
                "date": STARTED.strftime("%Y-%m-%d"), "plan_s": t["plan_s"],
                "solve_s": t["solve_s"], "dnf": int(t["dnf"]),
                "break_s": t.get("break_s", ""), "scramble": t["scramble"],
            })
        solved = [t for t in log["trials"] if not t["dnf"]]
        store.append_session({
            "subject": 1, "session": 1, "date": STARTED.strftime("%Y-%m-%d %H:%M"),
            "trials_completed": 2, "trials_planned": 2,
            "mean_solve_s": round(sum(t["solve_s"] for t in solved) / len(solved), 2),
            "best_solve_s": round(min(t["solve_s"] for t in solved), 2),
            "completed": 1, "log": base, "comment": cfg.comment,
        })
        os.makedirs(args.out, exist_ok=True)
        shutil.copyfile(os.path.join(tmp, "logs", base + ".json"),
                        os.path.join(args.out, "golden_log.json"))
        shutil.copyfile(store.solves_csv, os.path.join(args.out, "golden_solves.csv"))
        shutil.copyfile(store.sessions_csv, os.path.join(args.out, "golden_sessions.csv"))
    finally:
        shutil.rmtree(tmp)
    print("wrote golden_log.json, golden_solves.csv, golden_sessions.csv to", args.out)


if __name__ == "__main__":
    main()
```

- [ ] **Step 5: Generate the fixtures with the Python code**

Run: `.venv/bin/python scripts/gen_golden_fixtures.py`
Expected: `wrote golden_log.json, golden_solves.csv, golden_sessions.csv to .../src-tauri/tests/fixtures`

Run: `cat src-tauri/tests/fixtures/golden_solves.csv`
Expected:

```text
subject,session,trial,date,plan_s,solve_s,dnf,break_s,scramble
1,1,1,2026-09-02,1.85,2.591,0,7.1,B U2 L D B F R U D F2 U2 D2 B2 F' D' F' U B' L' D
1,1,2,2026-09-02,5.551,6.292,1,,U' B R' B2 U' F' U2 R2 L2 F' R U R U F' D' F2 L2 D' U
```

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cd src-tauri && cargo test compat`
Expected: `test result: ok. 3 passed`

If the golden test fails, the assertion prints both files. Fix the Rust side, never the fixture: the fixture is what Python writes.

- [ ] **Step 7: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/tests/fixtures scripts/gen_golden_fixtures.py src-tauri/src/session/compat_tests.rs src-tauri/src/session/mod.rs
git commit -m "Add byte-compat golden tests against Python-written fixtures"
```

---


### Task 10: Marker sinks, LSL outlet and audio cue

**Files:**
- Create: `src-tauri/src/session/sink.rs`
- Create: `src-tauri/src/session/outlet.rs`
- Create: `src-tauri/src/session/beeper.rs`
- Modify: `src-tauri/src/session/mod.rs` (add `pub mod beeper;`, `#[cfg(feature = "streaming")] pub mod outlet;`, `pub mod sink;`)

**Interfaces:**
- Consumes: `session::Marker` (Task 6), `pyfmt::py_time_time` (Task 4), `utils::thread::spawn_logged` (Task 2).
- Produces:
  - `sink::MarkerSink` (`fn push(&mut self, code: i32, name: &str) -> Result<Marker, String>`, deliberately not `Send`)
  - `sink::SinkFactory = Box<dyn FnOnce() -> Result<Box<dyn MarkerSink>, String> + Send>`
  - `sink::NullSink::open()` and `sink::null_factory() -> SinkFactory`
  - `sink::testing::RecordingSink { pushed: Arc<Mutex<Vec<(i32, String)>>>, panic_on: Option<usize> }` with `factory(self) -> SinkFactory` (test-only; `Default`; `t_lsl` 1.0, 2.0, …)
  - `outlet::LslOutlet::open(name, stream_type, source_id)` and `outlet::lsl_factory(name: String, stream_type: String, source_id: String) -> SinkFactory`
  - `outlet::OPERATOR_HINT`
  - `beeper::Beeper: Send + Sync` (`fn cue(&self, times: u8)`), `beeper::NullBeeper`
  - `beeper::RodioBeeper::arm()` and `device() -> AudioDevice`; `beeper::AudioDevice { Opening, Ready, Missing }`
  - `beeper::render_tone(...)`; `beeper::testing::RecordingBeeper { cues: Mutex<Vec<u8>> }` (test-only)

- [ ] **Step 1: Write the failing sink and beeper tests**

Add below the `//!` header of `src-tauri/src/session/mod.rs`:

```rust
pub mod beeper;
#[cfg(feature = "streaming")]
pub mod outlet;
pub mod sink;
```

Create `src-tauri/src/session/sink.rs` with its tests:

```rust
#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Records every push; stamps `t_lsl` 1.0, 2.0, ...; can panic on the
    /// n-th push (1-based) to exercise the driver's panic path.
    #[derive(Default)]
    pub struct RecordingSink {
        pub pushed: Arc<Mutex<Vec<(i32, String)>>>,
        pub panic_on: Option<usize>,
    }

    impl RecordingSink {
        pub fn factory(self) -> SinkFactory {
            Box::new(move || Ok(Box::new(self) as Box<dyn MarkerSink>))
        }
    }

    impl MarkerSink for RecordingSink {
        fn push(&mut self, code: i32, name: &str) -> Result<Marker, String> {
            let n = {
                let mut pushed = self.pushed.lock().unwrap();
                pushed.push((code, name.to_string()));
                pushed.len()
            };
            if self.panic_on == Some(n) {
                panic!("sink exploded on push {n}");
            }
            Ok(Marker {
                code,
                name: name.to_string(),
                t_wall: py_time_time(),
                t_lsl: Some(n as f64),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_sink_stamps_wall_time_only() {
        let mut sink = null_factory()().unwrap();
        let m = sink.push(20, "PLAN").unwrap();
        assert_eq!((m.code, m.name.as_str(), m.t_lsl), (20, "PLAN", None));
        assert!(m.t_wall > 1_700_000_000.0);
    }
}
```

Create `src-tauri/src/session/beeper.rs` with its tests:

```rust
#[cfg(test)]
pub mod testing {
    use std::sync::Mutex;

    use super::Beeper;

    #[derive(Default)]
    pub struct RecordingBeeper {
        pub cues: Mutex<Vec<u8>>,
    }

    impl Beeper for RecordingBeeper {
        fn cue(&self, times: u8) {
            self.cues.lock().unwrap().push(times);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_has_the_right_length_zero_ends_and_full_middle() {
        let tone = render_tone(FREQ_HZ, TONE_MS, RAMP_MS, RATE, VOLUME);
        assert_eq!(tone.len(), 9600);
        assert_eq!(tone[0], 0.0);
        assert!(tone[tone.len() - 1].abs() < 1e-3);
        let peak = tone[4000..5600].iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!((peak - VOLUME).abs() < 0.01, "peak {peak}");
        let first_ms_peak = tone[..48].iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(
            first_ms_peak < 0.1,
            "ramp starts quiet, got {first_ms_peak}"
        );
    }

    #[test]
    fn null_beeper_does_nothing() {
        NullBeeper.cue(2);
    }
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test -- session::sink session::beeper`
Expected: FAIL to compile (`cannot find trait MarkerSink`, `cannot find function render_tone`); also `file not found for module outlet` until Step 4.

- [ ] **Step 3: Implement the sink and the beeper**

`src-tauri/src/session/sink.rs`, above the test code:

```rust
//! Where a marker goes. The LSL outlet is `!Send`, so a session is handed a
//! [`SinkFactory`] instead of a sink: the session thread calls it, and the
//! sink is created, used and dropped on that thread.

use super::Marker;
use crate::pyfmt::py_time_time;

pub trait MarkerSink {
    /// Push one marker now and return it with its timestamps.
    fn push(&mut self, code: i32, name: &str) -> Result<Marker, String>;
}

/// Builds the sink on the session thread. An `Err` refuses to arm.
pub type SinkFactory = Box<dyn FnOnce() -> Result<Box<dyn MarkerSink>, String> + Send>;

/// The `no_lsl` dry run: markers are only logged.
pub struct NullSink;

impl NullSink {
    pub fn open() -> NullSink {
        tracing::warn!("LSL disabled (no_lsl): markers are only logged");
        NullSink
    }
}

impl MarkerSink for NullSink {
    fn push(&mut self, code: i32, name: &str) -> Result<Marker, String> {
        let t_wall = py_time_time();
        tracing::info!("MARKER {code:3} {name}");
        Ok(Marker {
            code,
            name: name.to_string(),
            t_wall,
            t_lsl: None,
        })
    }
}

pub fn null_factory() -> SinkFactory {
    Box::new(|| Ok(Box::new(NullSink::open()) as Box<dyn MarkerSink>))
}
```

`src-tauri/src/session/beeper.rs`, above the test code:

```rust
//! The 1 kHz cue (ADR 0005). `cue` is a `try_send` to a dedicated
//! `audio-cue` thread that owns the output device: microseconds, cannot
//! block, cannot fail. No device degrades to silence with one warning.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use rodio::buffer::SamplesBuffer;
use rodio::{ChannelCount, SampleRate, Source};
use serde::Serialize;

use crate::utils::thread::spawn_logged;

pub const FREQ_HZ: f32 = 1000.0;
pub const TONE_MS: u32 = 200;
pub const RAMP_MS: u32 = 5;
pub const RATE: u32 = 48_000;
/// 0.5 full scale, as `scripts/beep.py`. Confirm by ear on the acquisition PC.
pub const VOLUME: f32 = 0.5;

pub trait Beeper: Send + Sync {
    /// `times` tones back to back. Returns immediately.
    fn cue(&self, times: u8);
}

/// `no_beep`.
pub struct NullBeeper;

impl Beeper for NullBeeper {
    fn cue(&self, _times: u8) {}
}

/// Sine at `freq` for `ms`, raised-cosine attack/release of `ramp_ms`, mono.
pub fn render_tone(freq: f32, ms: u32, ramp_ms: u32, rate: u32, volume: f32) -> Vec<f32> {
    let n = (rate * ms / 1000) as usize;
    let ramp = ((rate * ramp_ms / 1000) as usize).min(n / 2);
    (0..n)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let s = (2.0 * std::f32::consts::PI * freq * t).sin();
            let edge = i.min(n - 1 - i);
            let env = if edge < ramp {
                0.5 * (1.0 - (std::f32::consts::PI * edge as f32 / ramp as f32).cos())
            } else {
                1.0
            };
            volume * env * s
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioDevice {
    Opening,
    Ready,
    Missing,
}

const OPENING: u8 = 0;
const READY: u8 = 1;
const MISSING: u8 = 2;

pub struct RodioBeeper {
    tx: Sender<u8>,
    device: Arc<AtomicU8>,
}

impl RodioBeeper {
    /// Open the default output device on the `audio-cue` thread (device open
    /// and Windows COM init are paid here, not at the first cue); wait up to
    /// 2 s for it.
    pub fn arm() -> RodioBeeper {
        let (tx, rx) = crossbeam_channel::bounded::<u8>(8);
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<()>(1);
        let device = Arc::new(AtomicU8::new(OPENING));
        let tone: Arc<[f32]> = render_tone(FREQ_HZ, TONE_MS, RAMP_MS, RATE, VOLUME).into();
        let thread_device = Arc::clone(&device);
        spawn_logged("audio-cue", move || {
            audio_thread(rx, tone, thread_device, ready_tx)
        });
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        RodioBeeper { tx, device }
    }

    pub fn device(&self) -> AudioDevice {
        match self.device.load(Ordering::Acquire) {
            READY => AudioDevice::Ready,
            MISSING => AudioDevice::Missing,
            _ => AudioDevice::Opening,
        }
    }
}

impl Beeper for RodioBeeper {
    fn cue(&self, times: u8) {
        if let Err(e) = self.tx.try_send(times) {
            tracing::warn!("audio cue dropped: {e}");
        }
    }
}

fn audio_thread(rx: Receiver<u8>, tone: Arc<[f32]>, device: Arc<AtomicU8>, ready: Sender<()>) {
    let sink = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(mut sink) => {
            sink.log_on_drop(false);
            device.store(READY, Ordering::Release);
            Some(sink)
        }
        Err(e) => {
            tracing::warn!("no audio device ({e}); cues will be silent");
            device.store(MISSING, Ordering::Release);
            None
        }
    };
    let _ = ready.send(());
    let tone_len = Duration::from_millis(u64::from(TONE_MS));
    for times in rx {
        let Some(sink) = sink.as_ref() else { continue };
        for i in 0..times {
            let source = SamplesBuffer::new(
                ChannelCount::new(1).expect("1 is non-zero"),
                SampleRate::new(RATE).expect("rate is non-zero"),
                tone.to_vec(),
            )
            .delay(tone_len * u32::from(i));
            sink.mixer().add(source);
        }
    }
}
```

- [ ] **Step 4: Add the LSL outlet**

`src-tauri/src/session/outlet.rs` (its only test is the `#[ignore]`d loopback, which needs liblsl multicast on the host):

```rust
//! The LSL marker outlet (`cfg(feature = "streaming")`): one int32 channel,
//! irregular rate, pushed with an explicit `lsl::local_clock()` timestamp.
//! `!Send`: created, used and dropped on the session thread via [`lsl_factory`].

use lsl::{ChannelFormat, ExPushable, StreamInfo, StreamOutlet};

use super::sink::{MarkerSink, SinkFactory};
use super::Marker;
use crate::pyfmt::py_time_time;

/// pylsl's default `max_buffered`.
const MAX_BUFFERED: i32 = 360;

/// liblsl's own error text only reaches stderr; this is what the operator sees.
pub const OPERATOR_HINT: &str =
    "liblsl could not open a socket in ports 16572–16604 — check the firewall / other LSL apps";

pub struct LslOutlet {
    outlet: StreamOutlet,
}

impl LslOutlet {
    pub fn open(name: &str, stream_type: &str, source_id: &str) -> Result<LslOutlet, String> {
        let info = StreamInfo::new(
            name,
            stream_type,
            1,
            lsl::IRREGULAR_RATE,
            ChannelFormat::Int32,
            source_id,
        )
        .map_err(|e| format!("could not create LSL outlet: invalid stream '{name}' ({e:?})"))?;
        let outlet = StreamOutlet::new(&info, 0, MAX_BUFFERED)
            .map_err(|e| format!("could not create LSL outlet: {OPERATOR_HINT} ({e:?})"))?;
        tracing::info!(
            "LSL outlet '{name}' ({stream_type}, int32) source_id={source_id}, liblsl {}",
            lsl::library_version()
        );
        Ok(LslOutlet { outlet })
    }
}

impl MarkerSink for LslOutlet {
    fn push(&mut self, code: i32, name: &str) -> Result<Marker, String> {
        let t_wall = py_time_time();
        let t = lsl::local_clock();
        self.outlet
            .push_sample_ex(&vec![code], t, true)
            .map_err(|e| format!("LSL push of {name} failed: {e:?}"))?;
        tracing::info!("MARKER {code:3} {name}");
        Ok(Marker {
            code,
            name: name.to_string(),
            t_wall,
            t_lsl: Some(t),
        })
    }
}

pub fn lsl_factory(name: String, stream_type: String, source_id: String) -> SinkFactory {
    Box::new(move || {
        LslOutlet::open(&name, &stream_type, &source_id).map(|o| Box::new(o) as Box<dyn MarkerSink>)
    })
}

#[cfg(test)]
mod tests {
    //! Needs liblsl multicast on the host; run by hand:
    //! `cargo test session::outlet -- --ignored`.
    use std::time::{Duration, Instant};

    use lsl::Pullable;

    use super::*;

    #[test]
    #[ignore]
    fn loopback_delivers_codes_and_timestamps_in_order() {
        let source_id = "cube-nirs-loopback-test";
        let mut sink =
            LslOutlet::open("CubeNirsLoopback", "Markers", source_id).expect("outlet opens");
        let infos = lsl::resolve_byprop("source_id", source_id, 1, 5.0).expect("resolve");
        assert!(!infos.is_empty(), "the outlet is discoverable");
        let inlet = lsl::StreamInlet::new(&infos[0], 360, 0, true).expect("inlet opens");
        inlet.open_stream(5.0).expect("stream opens");
        // The outlet registers the inlet as a consumer shortly after the
        // connection opens; samples pushed before that are not delivered.
        std::thread::sleep(Duration::from_millis(500));
        let sent: Vec<Marker> = [(10, "REST_PRE"), (20, "PLAN"), (99, "ABORT")]
            .iter()
            .map(|(code, name)| sink.push(*code, name).expect("push ok"))
            .collect();
        let mut got: Vec<(i32, f64)> = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while got.len() < 3 && Instant::now() < deadline {
            let (samples, stamps): (Vec<Vec<i32>>, Vec<f64>) = inlet.pull_chunk().expect("pull");
            got.extend(samples.iter().zip(stamps).map(|(s, t)| (s[0], t)));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            got.iter().map(|g| g.0).collect::<Vec<_>>(),
            vec![10, 20, 99]
        );
        for (g, m) in got.iter().zip(&sent) {
            assert!(
                (g.1 - m.t_lsl.unwrap()).abs() < 1e-6,
                "timestamp {} vs {:?}",
                g.1,
                m.t_lsl
            );
        }
    }
}
```

- [ ] **Step 5: Run the tests**

Run: `cd src-tauri && cargo test -- session::sink session::beeper`
Expected: `test result: ok. 3 passed`

Run: `cd src-tauri && cargo test session::outlet -- --ignored`
Expected on a machine with a network interface: `test result: ok. 1 passed` (verified on the Linux dev box). On the acquisition PC this is part of Task 17.

Run: `cd src-tauri && cargo check --no-default-features --all-targets`
Expected: `Finished` (the outlet module is compiled out).

- [ ] **Step 6: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/session/sink.rs src-tauri/src/session/outlet.rs src-tauri/src/session/beeper.rs src-tauri/src/session/mod.rs
git commit -m "Add marker sinks, the LSL outlet and the rodio audio cue"
```

---

### Task 11: Event funnel, managed state and the session thread

**Files:**
- Create: `src-tauri/src/events.rs`
- Create: `src-tauri/src/session/state.rs`
- Create: `src-tauri/src/session/driver.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod events;`)
- Modify: `src-tauri/src/session/mod.rs` (add `pub mod driver;` and `pub mod state;`)

**Interfaces:**
- Consumes: Tasks 2–10.
- Produces:
  - `events::AppEvent`, with `topic()`. Variants and their topics:
    - `SessionState(Snapshot)`: `session-state`
    - `SessionTick(TickPayload)`: `session-tick`
    - `SessionMarker(Marker)`: `session-marker`
    - `SessionCommandRejected(RejectedPayload)`: `session-command-rejected`
    - `SessionDnfFlagged(DnfPayload)`: `session-dnf-flagged`
    - `SessionTrialCompleted(TrialCompletedPayload)`: `session-trial-completed`
    - `SessionEnded(EndedPayload)`: `session-ended`
    - `AppCloseBlocked`: `app-close-blocked`
  - `events::{RejectedPayload { command, reason }, DnfPayload { trial }, TrialCompletedPayload { trial }, EndedPayload { completed, error }}`.
  - `events::Emit = Arc<dyn Fn(AppEvent) + Send + Sync>`, `events::emit(&AppHandle, AppEvent)`, `events::emitter(&AppHandle) -> Emit`, and the test-only `events::testing::recorder()`.
  - `state::SavedConfig { config, advance_mode }`.
  - `state::RunHandle`:
    - `new(Snapshot, Sender<Request>)`
    - `is_live()`, `snapshot()`, `publish(Snapshot)`, `finish()`
    - `send(Command) -> Option<CommandReply>`, `wait_finished(Duration) -> bool`
  - Free functions in `state`:
    - `offline_reply(&Command, Option<&Snapshot>) -> CommandReply`
    - `advance_gate(AdvanceMode, AdvanceSource) -> Result<(), String>`
    - `default_project_dir(Option<PathBuf>) -> Option<PathBuf>`
    - `read_project_dir`, `write_project_dir`, `read_saved_config`, `write_saved_config`
  - `state::SessionState` (`Default`):
    - `load(config_dir: PathBuf)`
    - `project_dir()` and `set_project_dir(PathBuf)`
    - `saved_config()` and `set_saved_config(SavedConfig)`
    - `beeper() -> Arc<RodioBeeper>` and `audio_device() -> Option<AudioDevice>`
    - `run() -> Option<RunHandle>`, `is_live()`, `install_run(RunHandle)`
    - `snapshot()` and `shutdown(Duration)`
  - `driver::Request { command, reply: Sender<CommandReply> }`.
  - `driver::StartRequest { config, advance_mode, store, beeper: Arc<dyn Beeper>, started, dwell_s }`.
  - `driver::Armed { run, snapshot, join }`.
  - `driver::spawn(StartRequest, SinkFactory, Emit) -> Result<Armed, String>`. It returns only after the sink factory ran on the session thread.

`state.rs` and `driver.rs` reference each other (`RunHandle` holds a `Sender<driver::Request>`), so write both before running their tests.

- [ ] **Step 1: Write the failing tests**

Add `pub mod events;` to `src-tauri/src/lib.rs`; add `pub mod driver;` and `pub mod state;` below the `//!` header of `src-tauri/src/session/mod.rs`.

`src-tauri/src/events.rs` (tests; the Rust↔TypeScript topic pin is added in Task 13):

```rust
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
}
```

`src-tauri/src/session/state.rs` (tests):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::store::testing::temp_dir;
    use crate::session::State;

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
```

`src-tauri/src/session/driver.rs` (tests; real threads, tiny durations, `RecordingSink`, `RecordingBeeper`, a recording `Emit`):

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test -- events session::state session::driver`
Expected: FAIL to compile (`cannot find type AppEvent`, `cannot find type RunHandle`, `cannot find function spawn`).

- [ ] **Step 3: Implement the event funnel**

`src-tauri/src/events.rs`, above the test code:

```rust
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
```

- [ ] **Step 4: Implement the managed state**

`src-tauri/src/session/state.rs`, above the tests:

```rust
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
```

- [ ] **Step 5: Implement the session thread**

`src-tauri/src/session/driver.rs`, above the tests:

```rust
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
```

- [ ] **Step 6: Run them to verify they pass**

Run: `cd src-tauri && cargo test -- events session::state session::driver`
Expected: `test result: ok. 11 passed`. The panic test prints a caught `sink exploded on push 2` to stderr; that is the test.

Run: `cd src-tauri && cargo test`
Expected: every test so far passes (`ok. 71 passed; 0 failed; 1 ignored`).

- [ ] **Step 7: Commit**

```bash
cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cd ..
git add src-tauri/src/events.rs src-tauri/src/session/state.rs src-tauri/src/session/driver.rs src-tauri/src/lib.rs src-tauri/src/session/mod.rs
git commit -m "Add the event funnel, managed session state and the session thread"
```

---

### Task 12: IPC commands, the subject window and app wiring

**Files:**
- Create: `src-tauri/src/subject_window.rs`
- Create: `src-tauri/src/session/commands.rs`
- Modify: `src-tauri/src/lib.rs` (whole file)
- Modify: `src-tauri/src/session/mod.rs` (add `pub mod commands;`)

**Interfaces:**
- Consumes: Tasks 2–11.
- Produces:
  - `subject_window` module:
    - `LABEL = "subject"`
    - `MonitorInfo { index, name, is_primary, x, y, width, height }`
    - `SubjectWindowStatus { visible, monitor: Option<usize>, note: Option<String> }`
    - `pick_monitor(&[MonitorInfo], Option<usize>) -> Option<usize>`
    - `monitors(&AppHandle)`, `show(&AppHandle, Option<usize>)`, `hide(&AppHandle)`
  - Tauri commands. Argument names are what the frontend passes in Task 13; `rename_all = "snake_case"` where marked.

| command | args | returns |
|---|---|---|
| `project_dir_get` | none | `ProjectDirInfo { path, writable, error }` |
| `project_dir_set` | `path` | `ProjectDirInfo` |
| `config_get` | none | `SavedConfig` |
| `config_set` (snake_case) | `config`, `advance_mode` | `SavedConfig` |
| `next_session_number` | `subject` | `u32` |
| `lsl_status` | none | `LslStatus { available, error }` |
| `audio_status` | none | `AudioStatus { device: Option<AudioDevice> }` |
| `session_start` (async, snake_case) | `config`, `advance_mode` | `Snapshot` |
| `session_advance` (snake_case) | `from_state`, `source` | `CommandReply` |
| `session_dnf`, `session_abort` | none | `CommandReply` |
| `session_snapshot` | none | `Snapshot` |
| `sessions_list` | none | `SessionsList { sessions, solves }` |
| `session_log` | `base` | `serde_json::Value` |
| `monitors_list` | none | `Vec<MonitorInfo>` |
| `subject_window_show` (async) | `monitor` | `SubjectWindowStatus` |
| `subject_window_hide` (async) | none | `SubjectWindowStatus` |
| `app_quit` (async) | none | `()` |

- [ ] **Step 1: Write the failing tests**

Add `pub mod commands;` below the `//!` header of `src-tauri/src/session/mod.rs`, and `pub mod subject_window;` to `src-tauri/src/lib.rs`.

`src-tauri/src/subject_window.rs` (tests):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(index: usize, is_primary: bool) -> MonitorInfo {
        MonitorInfo {
            index,
            name: format!("m{index}"),
            is_primary,
            x: index as i32 * 1920,
            y: 0,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn picks_the_first_non_primary_monitor() {
        let two = [monitor(0, true), monitor(1, false)];
        assert_eq!(pick_monitor(&two, None), Some(1));
        let primary_second = [monitor(0, false), monitor(1, true)];
        assert_eq!(pick_monitor(&primary_second, None), Some(0));
    }

    #[test]
    fn one_monitor_means_no_placement_unless_requested() {
        let one = [monitor(0, true)];
        assert_eq!(pick_monitor(&one, None), None);
        assert_eq!(pick_monitor(&one, Some(0)), Some(0));
        assert_eq!(pick_monitor(&one, Some(3)), None);
    }
}
```

`src-tauri/src/session/commands.rs` (tests; the commands themselves need a running app and are covered by Task 15's manual checklist):

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cd src-tauri && cargo test -- subject_window session::commands`
Expected: FAIL to compile (`cannot find type MonitorInfo`, `cannot find function project_info`).

- [ ] **Step 3: Implement the subject window**

`src-tauri/src/subject_window.rs`, above the tests. The window is placed at the monitor origin **before** `set_fullscreen(true)`, because fullscreen targets the window's current monitor on Windows:

```rust
//! The subject display window: built from its `tauri.conf.json` entry,
//! placed at the origin of the chosen monitor, then made fullscreen
//! (fullscreen targets the window's current monitor).

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "subject";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectWindowStatus {
    pub visible: bool,
    pub monitor: Option<usize>,
    pub note: Option<String>,
}

/// The requested monitor if it exists, else the first non-primary one.
pub fn pick_monitor(monitors: &[MonitorInfo], requested: Option<usize>) -> Option<usize> {
    if let Some(i) = requested.filter(|i| *i < monitors.len()) {
        return Some(i);
    }
    monitors.iter().find(|m| !m.is_primary).map(|m| m.index)
}

pub fn monitors(app: &AppHandle) -> Result<Vec<MonitorInfo>, String> {
    let primary = app.primary_monitor().map_err(|e| e.to_string())?;
    let primary_position = primary.as_ref().map(|m| *m.position());
    let list = app.available_monitors().map_err(|e| e.to_string())?;
    Ok(list
        .iter()
        .enumerate()
        .map(|(index, m)| MonitorInfo {
            index,
            name: m
                .name()
                .cloned()
                .unwrap_or_else(|| format!("Monitor {}", index + 1)),
            is_primary: primary_position == Some(*m.position()),
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
        })
        .collect())
}

fn window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window(LABEL) {
        return Ok(existing);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == LABEL)
        .cloned()
        .ok_or("tauri.conf.json has no 'subject' window")?;
    WebviewWindowBuilder::from_config(app, &config)
        .and_then(|b| b.build())
        .map_err(|e| e.to_string())
}

/// Create if needed, place, fullscreen, hide the cursor. With one monitor
/// and no explicit choice the window stays hidden.
pub fn show(app: &AppHandle, requested: Option<usize>) -> Result<SubjectWindowStatus, String> {
    let win = window(app)?;
    let monitors = monitors(app)?;
    let err = |e: tauri::Error| e.to_string();
    let Some(index) = pick_monitor(&monitors, requested) else {
        win.hide().map_err(err)?;
        return Ok(SubjectWindowStatus {
            visible: false,
            monitor: None,
            note: Some("Only one monitor is connected; the subject display stays hidden.".into()),
        });
    };
    let m = &monitors[index];
    win.set_fullscreen(false).map_err(err)?;
    win.set_position(PhysicalPosition::new(m.x, m.y))
        .map_err(err)?;
    win.show().map_err(err)?;
    win.set_fullscreen(true).map_err(err)?;
    win.set_cursor_visible(false).map_err(err)?;
    Ok(SubjectWindowStatus {
        visible: true,
        monitor: Some(index),
        note: None,
    })
}

pub fn hide(app: &AppHandle) -> Result<SubjectWindowStatus, String> {
    if let Some(win) = app.get_webview_window(LABEL) {
        win.hide().map_err(|e| e.to_string())?;
    }
    Ok(SubjectWindowStatus {
        visible: false,
        monitor: None,
        note: None,
    })
}
```

- [ ] **Step 4: Implement the commands**

`src-tauri/src/session/commands.rs`, above the tests:

```rust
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
```

- [ ] **Step 5: Wire the app**

Replace `src-tauri/src/lib.rs`:

```rust
pub mod error;
pub mod events;
pub mod pyfmt;
pub mod scramble;
pub mod session;
pub mod subject_window;
pub mod triggers;
pub mod utils;

use std::time::Duration;

use tauri::{Manager, RunEvent, WindowEvent};

use session::commands;
use session::state::SessionState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tao=error,wry=warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(SessionState::default())
        .invoke_handler(tauri::generate_handler![
            commands::project_dir_get,
            commands::project_dir_set,
            commands::config_get,
            commands::config_set,
            commands::next_session_number,
            commands::lsl_status,
            commands::audio_status,
            commands::session_start,
            commands::session_advance,
            commands::session_dnf,
            commands::session_abort,
            commands::session_snapshot,
            commands::sessions_list,
            commands::session_log,
            commands::monitors_list,
            commands::subject_window_show,
            commands::subject_window_hide,
            commands::app_quit,
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            app.state::<SessionState>().load(config_dir);
            if let Err(e) = subject_window::show(app.handle(), None) {
                tracing::warn!("subject display not shown: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let app = window.app_handle();
            match window.label() {
                // Alt-F4 on monitor 2 must not disturb a session.
                subject_window::LABEL => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                "main" => {
                    if app.state::<SessionState>().is_live() {
                        api.prevent_close();
                        events::emit(app, events::AppEvent::AppCloseBlocked);
                    } else if let Some(subject) = app.get_webview_window(subject_window::LABEL) {
                        let _ = subject.destroy();
                    }
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building cube-nirs")
        .run(|app, event| {
            if let RunEvent::ExitRequested { .. } = event {
                app.state::<SessionState>().shutdown(Duration::from_secs(2));
            }
        });
}
```

- [ ] **Step 6: Run the Rust checks**

Run: `cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cargo test`
Expected: clippy clean; `ok. 75 passed; 0 failed; 1 ignored`.

Run: `cd src-tauri && cargo check --no-default-features --all-targets`
Expected: `Finished`.

- [ ] **Step 7: Smoke-run (skip on a headless machine)**

Run: `npm run tauri dev`
Expected: the control-panel placeholder opens. The terminal logs no panic. With a second monitor, a borderless mid-grey window covers it; with one monitor no second window appears. Close the main window: the app exits.

- [ ] **Step 8: Commit**

```bash
git add src-tauri/src/subject_window.rs src-tauri/src/session/commands.rs src-tauri/src/lib.rs src-tauri/src/session/mod.rs
git commit -m "Add IPC commands, subject window placement and app lifecycle wiring"
```

---


### Task 13: Typed IPC layer and the store adapter

**Files:**
- Create: `src/lib/types/session.ts`
- Create: `src/lib/toasts.svelte.ts`, `src/lib/Toasts.svelte`
- Create: `src/lib/ipc/commands.ts`, `src/lib/ipc/commands.test.ts`
- Create: `src/lib/ipc/events.ts`
- Create: `src/lib/session.ts`, `src/lib/session.test.ts`
- Create: `src/lib/keys.ts`, `src/lib/keys.test.ts`
- Modify: `src-tauri/src/events.rs` (add the topic pin test)

**Interfaces:**
- Consumes: the Task 12 commands and the Task 11 events.
- Produces:
  - `types/session.ts`: TypeScript mirrors of every Rust DTO, plus `DEFAULT_CONFIG` and `idleSnapshot(mode?)`.
  - `ipc/commands.ts`:
    - `formatIpcError(err: unknown): string`
    - one wrapper per command: `projectDirGet`, `projectDirSet(path)`, `configGet`, `configSet(config, advance_mode)`, `nextSessionNumber(subject)`, `lslStatus`, `audioStatus`, `sessionStart(config, advance_mode)`, `sessionAdvance(from_state, source)`, `sessionDnf`, `sessionAbort`, `sessionSnapshot`, `sessionsList`, `sessionLog(base)`, `monitorsList`, `subjectWindowShow(monitor)`, `subjectWindowHide`, `appQuit`
    - failures are toasted and re-thrown
  - `ipc/events.ts`: `EVENTS`, `EventPayloads`, `EventTopic`, `listenTo(topic, handler)`.
  - `session.ts`:
    - stores `state` (the current `Snapshot`), `tick`, `connected`, `events`
    - `connect(): Promise<() => void>`, `advance(fromState, source)`, `dnf()`, `abort()`
    - pure helpers `markerLine`, `rejectedLine`, `dnfLine`, `endedLine`, `tickAfterState`, `appendLog`, and `LOG_CAP`
  - `keys.ts`: `keyAction(e: KeyLike, window: "main" | "subject"): "advance" | "dnf" | null` and `isTypingTarget`.
  - `toasts.svelte.ts`: `toasts.error(msg)`, `toasts.info(msg)`, `toasts.dismiss(id)`; `Toasts.svelte` renders them.

`session.ts` replaces `app/web/src/lib/ws.js`, keeping its store surface and its log wording. The one behaviour change is decision 10 at the top of this plan: a tick is kept only while its state is current.

- [ ] **Step 1: Write the failing unit tests**

`src/lib/ipc/commands.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { formatIpcError } from "./commands";

describe("formatIpcError", () => {
  it("passes the backend's plain sentence through", () => {
    expect(formatIpcError("Choose a project directory first.")).toBe(
      "Choose a project directory first."
    );
  });

  it("unwraps a single-key error object and Error instances", () => {
    expect(formatIpcError({ Message: "a session is already running" })).toBe(
      "a session is already running"
    );
    expect(formatIpcError(new Error("boom"))).toBe("boom");
  });

  it("never returns an empty string", () => {
    expect(formatIpcError(null)).toBe("Unknown error");
    expect(formatIpcError({ a: 1, b: 2 })).toBe('{"a":1,"b":2}');
  });
});
```

`src/lib/session.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import {
  LOG_CAP,
  appendLog,
  dnfLine,
  endedLine,
  markerLine,
  rejectedLine,
  tickAfterState,
  type LogEntry,
} from "./session";
import { idleSnapshot, type Tick } from "./types/session";

describe("event log lines keep the WebSocket client's wording", () => {
  it("markers, rejections and DNF flags", () => {
    expect(markerLine({ code: 20, name: "PLAN", t_wall: 1, t_lsl: null }).text).toBe(
      "marker 20 PLAN"
    );
    expect(rejectedLine({ command: "advance", reason: "advance already pending" })).toEqual({
      kind: "rejected",
      text: "advance rejected: advance already pending",
    });
    expect(dnfLine({ trial: 3 }).text).toBe("trial 3 flagged DNF");
  });

  it("session endings", () => {
    expect(endedLine({ completed: true, error: null }).text).toBe("session completed");
    expect(endedLine({ completed: false, error: null }).text).toBe("session aborted");
    expect(endedLine({ completed: false, error: "sink exploded" }).text).toBe(
      "session ended with error: sink exploded"
    );
  });
});

describe("tickAfterState", () => {
  const tick: Tick = { state: "rest_pre", trial: 1, remaining: 12.3, elapsed: null };

  it("keeps the tick while the state is unchanged", () => {
    expect(tickAfterState(tick, { ...idleSnapshot(), state: "rest_pre" })).toBe(tick);
  });

  it("drops it on a transition", () => {
    expect(tickAfterState(tick, { ...idleSnapshot(), state: "plan" })).toBeNull();
    expect(tickAfterState(null, idleSnapshot())).toBeNull();
  });
});

describe("appendLog", () => {
  it("keeps the newest entries up to the cap", () => {
    let log: LogEntry[] = [];
    for (let i = 0; i < LOG_CAP + 5; i++) {
      log = appendLog(log, { t: "", kind: "marker", text: String(i) });
    }
    expect(log).toHaveLength(LOG_CAP);
    expect(log[0].text).toBe("5");
    expect(log[LOG_CAP - 1].text).toBe(String(LOG_CAP + 4));
  });
});
```

`src/lib/keys.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { keyAction, type KeyLike } from "./keys";

const key = (over: Partial<KeyLike>): KeyLike => ({
  code: "",
  key: "",
  repeat: false,
  target: null,
  ...over,
});

describe("keyAction", () => {
  it("maps Space to advance in both windows", () => {
    expect(keyAction(key({ code: "Space", key: " " }), "main")).toBe("advance");
    expect(keyAction(key({ code: "Space", key: " " }), "subject")).toBe("advance");
  });

  it("maps d to DNF only in the control panel", () => {
    expect(keyAction(key({ code: "KeyD", key: "d" }), "main")).toBe("dnf");
    expect(keyAction(key({ code: "KeyD", key: "D" }), "main")).toBe("dnf");
    expect(keyAction(key({ code: "KeyD", key: "d" }), "subject")).toBeNull();
  });

  it("ignores auto-repeat and typing in form fields", () => {
    expect(keyAction(key({ code: "Space", repeat: true }), "main")).toBeNull();
    const input = { tagName: "INPUT" } as unknown as EventTarget;
    expect(keyAction(key({ code: "Space", target: input }), "main")).toBeNull();
  });
});
```

Add the Rust topic pin at the end of the `mod tests` block in `src-tauri/src/events.rs` (just before its closing `}`):

```rust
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
```

- [ ] **Step 2: Run them to verify they fail**

Run: `npm run test:unit`
Expected: FAIL: the three test files cannot import `./commands`, `./session` and `./keys` (they do not exist yet).

Run: `cd src-tauri && cargo test events`
Expected: FAIL: `cannot read .../src/lib/ipc/events.ts`.

- [ ] **Step 3: DTO mirrors**

`src/lib/types/session.ts`:

```ts
// Mirrors of the Rust DTOs (src-tauri/src/session/mod.rs, state.rs,
// commands.rs, beeper.rs, events.rs, subject_window.rs).

export type SessionStateName =
  | "idle"
  | "configured"
  | "rest_pre"
  | "plan"
  | "solve"
  | "rest_post"
  | "break"
  | "done"
  | "aborted";

export type AdvanceMode = "experimenter" | "subject" | "both";
export type AdvanceSource = "experimenter" | "subject";

export interface SessionConfig {
  subject: number;
  session: number;
  trials: number;
  rest_pre: number;
  rest_post: number;
  scramble_len: number;
  seed: number | null;
  stream_name: string;
  stream_type: string;
  source_id: string;
  no_lsl: boolean;
  no_beep: boolean;
  comment: string;
}

export const DEFAULT_CONFIG: SessionConfig = {
  subject: 1,
  session: 1,
  trials: 5,
  rest_pre: 20,
  rest_post: 45,
  scramble_len: 20,
  seed: null,
  stream_name: "Trigger",
  stream_type: "Markers",
  source_id: "cube-nirs",
  no_lsl: false,
  no_beep: false,
  comment: "",
};

export interface TrialRecord {
  trial: number;
  scramble: string;
  dnf: boolean;
  t_rest_pre: number;
  t_plan: number;
  t_solve: number;
  t_rest_post: number;
  plan_s: number;
  solve_s: number;
  /** Absent on the last trial. */
  break_s?: number;
}

export interface Marker {
  code: number;
  name: string;
  t_wall: number;
  t_lsl: number | null;
}

export interface Snapshot {
  state: SessionStateName;
  trial: number;
  trials_planned: number;
  scramble: string;
  dnf_pending: boolean;
  config: SessionConfig | null;
  results: TrialRecord[];
  base: string;
  started: string;
  completed: boolean;
  error: string | null;
  advance_mode: AdvanceMode;
}

export function idleSnapshot(advance_mode: AdvanceMode = "both"): Snapshot {
  return {
    state: "idle",
    trial: 0,
    trials_planned: 0,
    scramble: "",
    dnf_pending: false,
    config: null,
    results: [],
    base: "",
    started: "",
    completed: false,
    error: null,
    advance_mode,
  };
}

export interface Tick {
  state: SessionStateName;
  trial: number;
  remaining: number | null;
  elapsed: number | null;
}

export interface CommandReply {
  accepted: boolean;
  reason: string;
}

export interface SavedConfig {
  config: SessionConfig;
  advance_mode: AdvanceMode;
}

export interface ProjectDirInfo {
  path: string | null;
  writable: boolean;
  error: string | null;
}

export interface LslStatus {
  available: boolean;
  error: string | null;
}

export type AudioDevice = "opening" | "ready" | "missing";

export interface AudioStatus {
  device: AudioDevice | null;
}

/** One CSV row keyed by header; every value is the cell text. */
export type CsvRow = Record<string, string>;

export interface SessionsList {
  sessions: CsvRow[];
  solves: CsvRow[];
}

export interface SessionLog {
  subject: number;
  session: number;
  started: string;
  params: SessionConfig;
  seed: number;
  stream: { name: string; type: string; source_id: string };
  triggers: Record<string, string>;
  markers: Marker[];
  trials: TrialRecord[];
  completed: boolean;
  ended?: string;
}

export interface MonitorInfo {
  index: number;
  name: string;
  is_primary: boolean;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SubjectWindowStatus {
  visible: boolean;
  monitor: number | null;
  note: string | null;
}

export interface RejectedPayload {
  command: string;
  reason: string;
}

export interface DnfPayload {
  trial: number;
}

export interface TrialCompletedPayload {
  trial: TrialRecord;
}

export interface EndedPayload {
  completed: boolean;
  error: string | null;
}
```

- [ ] **Step 4: Toasts**

`src/lib/toasts.svelte.ts`:

```ts
// Global toast notifications, rendered once by <Toasts /> in App.svelte.
//   toasts.error("...")  sticky until dismissed
//   toasts.info("...")   auto-dismisses after 6 s

export type ToastKind = "error" | "info";

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
}

const DEFAULT_TIMEOUT_MS = 6000;
const TOAST_CAP = 6;

class ToastStore {
  items = $state<Toast[]>([]);
  #nextId = 1;

  show(kind: ToastKind, message: string): void {
    if (this.items.some((t) => t.message === message)) return;
    const capped = this.items.length >= TOAST_CAP ? this.items.slice(1) : this.items;
    const id = this.#nextId++;
    this.items = [...capped, { id, kind, message }];
    if (kind !== "error") setTimeout(() => this.dismiss(id), DEFAULT_TIMEOUT_MS);
  }

  error(message: string): void {
    this.show("error", message);
  }

  info(message: string): void {
    this.show("info", message);
  }

  dismiss(id: number): void {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new ToastStore();
```

`src/lib/Toasts.svelte`:

```svelte
<script lang="ts">
  import { toasts } from "./toasts.svelte";
</script>

<div class="toast-stack">
  {#each toasts.items as toast (toast.id)}
    <div class="toast {toast.kind}" role="alert">
      <span class="msg">{toast.message}</span>
      <button class="dismiss" onclick={() => toasts.dismiss(toast.id)} aria-label="Dismiss"
        >✕</button
      >
    </div>
  {/each}
</div>

<style>
  .toast-stack {
    position: fixed;
    right: 16px;
    bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    max-width: 420px;
    z-index: 1000;
  }
  .toast {
    display: flex;
    gap: 0.5rem;
    align-items: flex-start;
    padding: 0.6rem 0.8rem;
    border-radius: 6px;
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-left: 4px solid var(--ok);
    font-size: 0.85rem;
  }
  .toast.error {
    border-left-color: var(--bad);
  }
  .msg {
    flex: 1;
    word-break: break-word;
  }
  .dismiss {
    background: none;
    border: none;
    color: var(--text-muted);
    cursor: pointer;
  }
</style>
```

- [ ] **Step 5: Command wrappers and the event table**

`src/lib/ipc/commands.ts`:

```ts
// Typed wrappers around `invoke`, one per command registered in
// src-tauri/src/lib.rs. A failure is shown as a toast and re-thrown.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { toasts } from "../toasts.svelte";
import type {
  AdvanceMode,
  AdvanceSource,
  AudioStatus,
  CommandReply,
  LslStatus,
  MonitorInfo,
  ProjectDirInfo,
  SavedConfig,
  SessionConfig,
  SessionLog,
  SessionsList,
  Snapshot,
  SubjectWindowStatus,
} from "../types/session";

/** The sentence inside an IPC error, whatever shape it arrived in. */
export function formatIpcError(err: unknown): string {
  if (err == null) return "Unknown error";
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  if (typeof err === "object") {
    const keys = Object.keys(err as Record<string, unknown>);
    if (keys.length === 1) {
      const inner = (err as Record<string, unknown>)[keys[0]];
      if (typeof inner === "string") return inner;
    }
    try {
      return JSON.stringify(err);
    } catch {
      return String(err);
    }
  }
  return String(err);
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await tauriInvoke<T>(command, args);
  } catch (err) {
    console.error(`[ipc] ${command} failed:`, err);
    toasts.error(formatIpcError(err));
    throw err;
  }
}

export const projectDirGet = () => invoke<ProjectDirInfo>("project_dir_get");
export const projectDirSet = (path: string) => invoke<ProjectDirInfo>("project_dir_set", { path });
export const configGet = () => invoke<SavedConfig>("config_get");
export const configSet = (config: SessionConfig, advance_mode: AdvanceMode) =>
  invoke<SavedConfig>("config_set", { config, advance_mode });
export const nextSessionNumber = (subject: number) =>
  invoke<number>("next_session_number", { subject });
export const lslStatus = () => invoke<LslStatus>("lsl_status");
export const audioStatus = () => invoke<AudioStatus>("audio_status");
export const sessionStart = (config: SessionConfig, advance_mode: AdvanceMode) =>
  invoke<Snapshot>("session_start", { config, advance_mode });
export const sessionAdvance = (from_state: string, source: AdvanceSource) =>
  invoke<CommandReply>("session_advance", { from_state, source });
export const sessionDnf = () => invoke<CommandReply>("session_dnf");
export const sessionAbort = () => invoke<CommandReply>("session_abort");
export const sessionSnapshot = () => invoke<Snapshot>("session_snapshot");
export const sessionsList = () => invoke<SessionsList>("sessions_list");
export const sessionLog = (base: string) => invoke<SessionLog>("session_log", { base });
export const monitorsList = () => invoke<MonitorInfo[]>("monitors_list");
export const subjectWindowShow = (monitor: number | null) =>
  invoke<SubjectWindowStatus>("subject_window_show", { monitor });
export const subjectWindowHide = () => invoke<SubjectWindowStatus>("subject_window_hide");
export const appQuit = () => invoke<void>("app_quit");
```

`src/lib/ipc/events.ts`:

```ts
// Typed mirror of the backend event registry (src-tauri/src/events.rs).
// Subscribe with listenTo(EVENTS.x, handler); a Rust test pins this table
// to AppEvent::topic(), so a renamed event fails `cargo test`.

import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  DnfPayload,
  EndedPayload,
  Marker,
  RejectedPayload,
  Snapshot,
  Tick,
  TrialCompletedPayload,
} from "../types/session";

export const EVENTS = {
  sessionState: "session-state",
  sessionTick: "session-tick",
  sessionMarker: "session-marker",
  sessionCommandRejected: "session-command-rejected",
  sessionDnfFlagged: "session-dnf-flagged",
  sessionTrialCompleted: "session-trial-completed",
  sessionEnded: "session-ended",
  appCloseBlocked: "app-close-blocked",
} as const;

export interface EventPayloads {
  "session-state": Snapshot;
  "session-tick": Tick;
  "session-marker": Marker;
  "session-command-rejected": RejectedPayload;
  "session-dnf-flagged": DnfPayload;
  "session-trial-completed": TrialCompletedPayload;
  "session-ended": EndedPayload;
  "app-close-blocked": null;
}

export type EventTopic = keyof EventPayloads;

// Every EVENTS value is a topic with a payload type.
const _topicsAreTyped: Record<string, EventTopic> = EVENTS;
void _topicsAreTyped;

/** `listen` with the payload type resolved from the topic. */
export async function listenTo<K extends EventTopic>(
  topic: K,
  handler: (payload: EventPayloads[K]) => void
): Promise<UnlistenFn> {
  return listen<EventPayloads[K]>(topic, (event) => handler(event.payload));
}
```

- [ ] **Step 6: The store adapter and keys**

`src/lib/session.ts`:

```ts
// The transport adapter: the same stores app/web/src/lib/ws.js exposed
// (state, tick, connected, events), fed by Tauri events instead of a
// WebSocket. Components render from these and nothing else.

import { writable } from "svelte/store";
import { sessionAbort, sessionAdvance, sessionDnf, sessionSnapshot } from "./ipc/commands";
import { EVENTS, listenTo } from "./ipc/events";
import {
  idleSnapshot,
  type AdvanceSource,
  type CommandReply,
  type DnfPayload,
  type EndedPayload,
  type Marker,
  type RejectedPayload,
  type Snapshot,
  type Tick,
} from "./types/session";

export type LogKind = "marker" | "rejected" | "dnf" | "ended";

export interface LogEntry {
  t: string;
  kind: LogKind;
  text: string;
}

export type LogLine = Omit<LogEntry, "t">;

export const state = writable<Snapshot>(idleSnapshot());
export const tick = writable<Tick | null>(null);
export const connected = writable(false);
export const events = writable<LogEntry[]>([]);

export const LOG_CAP = 200;

export const markerLine = (m: Marker): LogLine => ({
  kind: "marker",
  text: `marker ${m.code} ${m.name}`,
});

export const rejectedLine = (r: RejectedPayload): LogLine => ({
  kind: "rejected",
  text: `${r.command} rejected: ${r.reason}`,
});

export const dnfLine = (d: DnfPayload): LogLine => ({
  kind: "dnf",
  text: `trial ${d.trial} flagged DNF`,
});

export const endedLine = (e: EndedPayload): LogLine => ({
  kind: "ended",
  text: e.error
    ? `session ended with error: ${e.error}`
    : e.completed
      ? "session completed"
      : "session aborted",
});

/** A tick belongs to the state it was emitted in; drop it on a transition. */
export function tickAfterState(current: Tick | null, next: Snapshot): Tick | null {
  return current && current.state === next.state ? current : null;
}

/** Append, keeping the newest LOG_CAP entries. */
export function appendLog(log: LogEntry[], entry: LogEntry): LogEntry[] {
  return [...log.slice(-(LOG_CAP - 1)), entry];
}

function log(line: LogLine): void {
  const t = new Date().toLocaleTimeString();
  events.update((l) => appendLog(l, { t, ...line }));
}

/** Subscribe, then seed from session_snapshot. Returns the disconnect function. */
export async function connect(): Promise<() => void> {
  const unlisten = await Promise.all([
    listenTo(EVENTS.sessionState, (s) => {
      state.set(s);
      tick.update((t) => tickAfterState(t, s));
    }),
    listenTo(EVENTS.sessionTick, (t) => tick.set(t)),
    listenTo(EVENTS.sessionMarker, (m) => log(markerLine(m))),
    listenTo(EVENTS.sessionCommandRejected, (r) => log(rejectedLine(r))),
    listenTo(EVENTS.sessionDnfFlagged, (d) => log(dnfLine(d))),
    listenTo(EVENTS.sessionEnded, (e) => log(endedLine(e))),
  ]);
  state.set(await sessionSnapshot());
  connected.set(true);
  return () => {
    unlisten.forEach((u) => u());
    connected.set(false);
  };
}

export const advance = (fromState: string, source: AdvanceSource): Promise<CommandReply> =>
  sessionAdvance(fromState, source);
export const dnf = (): Promise<CommandReply> => sessionDnf();
export const abort = (): Promise<CommandReply> => sessionAbort();
```

`src/lib/keys.ts`:

```ts
// Keyboard shortcuts for both windows: Space = advance, d = DNF (control
// panel only). Auto-repeat and keys typed into form fields are ignored.

export type KeyAction = "advance" | "dnf" | null;
export type WindowKind = "main" | "subject";

export interface KeyLike {
  code: string;
  key: string;
  repeat: boolean;
  target: EventTarget | null;
}

const TYPING_TAGS = ["INPUT", "TEXTAREA", "SELECT"];

export function isTypingTarget(target: EventTarget | null): boolean {
  const tag = (target as { tagName?: unknown } | null)?.tagName;
  return typeof tag === "string" && TYPING_TAGS.includes(tag);
}

export function keyAction(e: KeyLike, window: WindowKind): KeyAction {
  if (e.repeat || isTypingTarget(e.target)) return null;
  if (e.code === "Space") return "advance";
  if (window === "main" && e.key.toLowerCase() === "d") return "dnf";
  return null;
}
```

- [ ] **Step 7: Run everything**

Run: `npm run test:unit`
Expected: `Test Files 3 passed`, `Tests 11 passed`

Run: `npm run format && npm run lint && npm run check`
Expected: eslint silent, `0 ERRORS 0 WARNINGS`.

Run: `cd src-tauri && cargo test events`
Expected: `test result: ok. 3 passed`

- [ ] **Step 8: Commit**

```bash
git add src/lib src-tauri/src/events.rs
git commit -m "Add the typed IPC layer and the session store adapter"
```

---

### Task 14: Control panel (Session and Dashboard tabs)

**Files:**
- Create: `src/session/labels.ts`, `src/session/labels.test.ts`
- Create: `src/session/SubjectDisplayControl.svelte`
- Create: `src/session/SessionTab.svelte` (port of `app/web/src/control/App.svelte`)
- Create: `src/dashboard/chart.ts`, `src/dashboard/chart.test.ts`
- Create: `src/dashboard/DashboardTab.svelte` (port of `app/web/src/dashboard/App.svelte`)
- Modify: `src/App.svelte` (whole file)

**Interfaces:**
- Consumes: everything from Task 13.
- Produces:
  - `labels.ts`: `STATE_LABELS`, `ADVANCE_LABELS`, `SELF_PACED`, `isLive(state)`, `fmt(x, digits?)`.
  - `chart.ts`: `ChartPoint`, `chartPoints(solves)`, `yMax(points)`, `sessionStarts(points)`, `linePath(points, key, xs, ys)`, `markerOffset(m, first)`.
  - `SessionTab` takes the prop `active: boolean` (keys only act on the visible tab).

Port notes, all against the Python-served views:
- **Transport:** `fetch('/api/...')` became the `commands.ts` wrappers, and `send({cmd})` became `advance`, `dnf` and `abort`.
- **Setup zone:** it gains the project directory (Choose… opens the dialog plugin), the audio note and the Subject display control.
- **Dialogs:** the abort `confirm()` uses the dialog plugin.
- **Keys:** `d` flags DNF during `solve`.
- **Dashboard:** table rows open the log through a button in the date cell, so the row is keyboard-accessible.
- **Tabs:** the Session tab stays mounted, so the live view survives a switch to the Dashboard.

- [ ] **Step 1: Write the failing unit tests**

`src/session/labels.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { fmt, isLive } from "./labels";

describe("fmt", () => {
  it("formats numbers and numeric CSV text", () => {
    expect(fmt(2.84)).toBe("2.8");
    expect(fmt("12.345", 2)).toBe("12.35");
    expect(fmt(0)).toBe("0.0");
  });

  it("shows a dash for missing values", () => {
    expect(fmt(null)).toBe("—");
    expect(fmt(undefined)).toBe("—");
    expect(fmt("")).toBe("—");
  });
});

describe("isLive", () => {
  it("is false before arming and after the end", () => {
    expect(isLive("idle")).toBe(false);
    expect(isLive("done")).toBe(false);
    expect(isLive("aborted")).toBe(false);
    expect(isLive("configured")).toBe(true);
    expect(isLive("rest_post")).toBe(true);
  });
});
```

`src/dashboard/chart.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { chartPoints, linePath, markerOffset, sessionStarts, yMax } from "./chart";

const rows = [
  { subject: "1", session: "1", trial: "1", plan_s: "4.2", solve_s: "30.5", dnf: "0" },
  { subject: "1", session: "1", trial: "2", plan_s: "3.1", solve_s: "0.0", dnf: "1" },
  { subject: "1", session: "2", trial: "1", plan_s: "2.0", solve_s: "25.25", dnf: "0" },
];

describe("chartPoints", () => {
  it("parses the CSV text cells", () => {
    const points = chartPoints(rows);
    expect(points[0]).toEqual({ x: 0, session: 1, trial: 1, solve: 30.5, plan: 4.2, dnf: false });
    expect(points[1].dnf).toBe(true);
  });

  it("finds session boundaries and the axis top", () => {
    const points = chartPoints(rows);
    expect(sessionStarts(points)).toEqual([2]);
    expect(yMax(points)).toBeCloseTo(33.55);
    expect(yMax([])).toBeCloseTo(11);
  });

  it("draws only non-DNF points", () => {
    const d = linePath(
      chartPoints(rows),
      "solve",
      (x) => x * 10,
      (v) => v
    );
    expect(d).toBe("M0,30.5 L20,25.25");
  });
});

describe("markerOffset", () => {
  it("uses the LSL clock when present, else wall time", () => {
    const first = { code: 1, name: "SESSION_START", t_wall: 100, t_lsl: 5000 };
    expect(markerOffset({ code: 10, name: "REST_PRE", t_wall: 101, t_lsl: 5012.34 }, first)).toBe(
      "12.3"
    );
    const wall = { code: 1, name: "SESSION_START", t_wall: 100, t_lsl: null };
    expect(markerOffset({ code: 10, name: "REST_PRE", t_wall: 102.5, t_lsl: null }, wall)).toBe(
      "2.5"
    );
  });
});
```

- [ ] **Step 2: Run them to verify they fail**

Run: `npm run test:unit`
Expected: FAIL: the new test files cannot import `./labels` and `./chart`.

- [ ] **Step 3: Pure helpers**

`src/session/labels.ts`:

```ts
import type { SessionStateName } from "../lib/types/session";

export const STATE_LABELS: Record<SessionStateName, string> = {
  idle: "IDLE",
  configured: "READY — scramble the cube",
  rest_pre: "REST (pre)",
  plan: "PLAN",
  solve: "SOLVE",
  rest_post: "REST (post)",
  break: "BREAK — scramble for next trial",
  done: "SESSION COMPLETE",
  aborted: "ABORTED",
};

export const ADVANCE_LABELS: Partial<Record<SessionStateName, string>> = {
  configured: "START SESSION (Aurora recording?)",
  plan: "ADVANCE — first turn made",
  solve: "ADVANCE — cube is down",
  break: "ADVANCE — start next trial",
};

export const SELF_PACED: SessionStateName[] = ["configured", "plan", "solve", "break"];

export function isLive(state: SessionStateName): boolean {
  return !["idle", "done", "aborted"].includes(state);
}

/** A number with `digits` decimals, or an em dash when there is none. */
export function fmt(x: number | string | null | undefined, digits = 1): string {
  return x == null || x === "" ? "—" : Number(x).toFixed(digits);
}
```

`src/dashboard/chart.ts`:

```ts
// Data shaping for the dashboard: solves.csv rows -> trend-chart points,
// and marker times relative to the first marker.

import type { CsvRow, Marker } from "../lib/types/session";

export interface ChartPoint {
  x: number;
  session: number;
  trial: number;
  solve: number;
  plan: number;
  dnf: boolean;
}

export function chartPoints(solves: CsvRow[]): ChartPoint[] {
  return solves.map((r, i) => ({
    x: i,
    session: Number(r.session),
    trial: Number(r.trial),
    solve: Number(r.solve_s),
    plan: Number(r.plan_s),
    dnf: r.dnf === "1",
  }));
}

/** Top of the y axis: 10 % above the largest time, never below 11 s. */
export function yMax(points: ChartPoint[]): number {
  return Math.max(10, ...points.map((p) => Math.max(p.solve, p.plan))) * 1.1;
}

/** x of every point that starts a new session (vertical separators). */
export function sessionStarts(points: ChartPoint[]): number[] {
  return points.filter((p, i) => i > 0 && points[i - 1].session !== p.session).map((p) => p.x);
}

/** SVG path through the non-DNF points of one series. */
export function linePath(
  points: ChartPoint[],
  key: "solve" | "plan",
  xs: (x: number) => number,
  ys: (v: number) => number
): string {
  return points
    .filter((p) => !p.dnf)
    .map((p, i) => `${i === 0 ? "M" : "L"}${xs(p.x)},${ys(p[key])}`)
    .join(" ");
}

/** Seconds since the first marker, one decimal (LSL clock when present). */
export function markerOffset(m: Marker, first: Marker): string {
  return ((m.t_lsl ?? m.t_wall) - (first.t_lsl ?? first.t_wall)).toFixed(1);
}
```

- [ ] **Step 4: Run them to verify they pass**

Run: `npm run test:unit`
Expected: `Test Files 5 passed`, `Tests 18 passed`

- [ ] **Step 5: Subject display control**

`src/session/SubjectDisplayControl.svelte`:

```svelte
<script lang="ts">
  import { onMount } from "svelte";
  import { monitorsList, subjectWindowHide, subjectWindowShow } from "../lib/ipc/commands";
  import type { MonitorInfo, SubjectWindowStatus } from "../lib/types/session";

  let monitors = $state<MonitorInfo[]>([]);
  let choice = $state<number | null>(null);
  let status = $state<SubjectWindowStatus | null>(null);

  onMount(refresh);

  async function refresh() {
    try {
      monitors = await monitorsList();
      if (choice === null || choice >= monitors.length) {
        choice = monitors.find((m) => !m.is_primary)?.index ?? null;
      }
    } catch {}
  }

  async function show() {
    try {
      status = await subjectWindowShow(choice);
    } catch {}
  }

  async function hide() {
    try {
      status = await subjectWindowHide();
    } catch {}
  }
</script>

<section class="subject-display">
  <h2>Subject display</h2>
  <div class="row">
    <select bind:value={choice} onfocus={refresh} aria-label="Monitor for the subject display">
      {#each monitors as m (m.index)}
        <option value={m.index}>
          {m.name} ({m.width}×{m.height}){m.is_primary ? " — primary" : ""}
        </option>
      {/each}
    </select>
    <button onclick={show}>Show</button>
    <button onclick={hide}>Hide</button>
    {#if status}
      <span class="state">{status.visible ? "shown" : "hidden"}</span>
    {/if}
  </div>
  {#if status?.note}
    <p class="note">{status.note}</p>
  {:else if monitors.length === 1}
    <p class="note">Only one monitor is connected.</p>
  {/if}
</section>

<style>
  .subject-display {
    margin: 0.5rem 0 1rem;
  }
  h2 {
    font-size: 1rem;
    color: var(--heading);
  }
  .row {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }
  select,
  button {
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0.35rem 0.6rem;
    font-size: 0.9rem;
  }
  button {
    cursor: pointer;
  }
  .state,
  .note {
    color: var(--text-muted);
    font-size: 0.85rem;
  }
</style>
```

- [ ] **Step 6: Session tab**

`src/session/SessionTab.svelte`:

```svelte
<script lang="ts">
  import { onMount } from "svelte";
  import { confirm, open } from "@tauri-apps/plugin-dialog";
  import {
    audioStatus,
    configGet,
    configSet,
    lslStatus,
    nextSessionNumber,
    projectDirGet,
    projectDirSet,
    sessionStart,
  } from "../lib/ipc/commands";
  import { keyAction } from "../lib/keys";
  import { abort, advance, dnf, events, state as snap, tick } from "../lib/session";
  import {
    DEFAULT_CONFIG,
    type AdvanceMode,
    type AudioStatus,
    type LslStatus,
    type ProjectDirInfo,
    type SessionConfig,
  } from "../lib/types/session";
  import SubjectDisplayControl from "./SubjectDisplayControl.svelte";
  import { ADVANCE_LABELS, SELF_PACED, STATE_LABELS, fmt, isLive } from "./labels";

  let { active }: { active: boolean } = $props();

  // The seed field is blank for "derive from the start time".
  let cfg = $state<Omit<SessionConfig, "seed"> & { seed: number | string | null }>({
    ...DEFAULT_CONFIG,
    seed: "",
  });
  let advanceMode = $state<AdvanceMode>("both");
  let lsl = $state<LslStatus | null>(null);
  let audio = $state<AudioStatus | null>(null);
  let project = $state<ProjectDirInfo | null>(null);
  let sessionTouched = $state(false);
  let arming = $state(false);

  const live = $derived(isLive($snap.state));
  const inSession = $derived($snap.state !== "idle");
  const advanceLabel = $derived(ADVANCE_LABELS[$snap.state] ?? "ADVANCE");
  const stateLabel = $derived(STATE_LABELS[$snap.state] ?? $snap.state);

  onMount(async () => {
    try {
      const saved = await configGet();
      cfg = { ...saved.config, seed: saved.config.seed ?? "" };
      advanceMode = saved.advance_mode;
    } catch {}
    try {
      lsl = await lslStatus();
    } catch {}
    try {
      audio = await audioStatus();
    } catch {}
    try {
      project = await projectDirGet();
    } catch {}
    await refreshSessionNumber();
  });

  function toConfig(): SessionConfig {
    return {
      ...cfg,
      subject: Number(cfg.subject),
      session: Number(cfg.session),
      trials: Number(cfg.trials),
      rest_pre: Number(cfg.rest_pre),
      rest_post: Number(cfg.rest_post),
      scramble_len: Number(cfg.scramble_len),
      seed: cfg.seed === "" || cfg.seed === null ? null : Number(cfg.seed),
    };
  }

  async function refreshSessionNumber() {
    if (sessionTouched || !project?.writable) return;
    try {
      cfg.session = await nextSessionNumber(Number(cfg.subject));
    } catch {}
  }

  async function chooseProjectDir() {
    const picked = await open({ directory: true, multiple: false, title: "Project directory" });
    if (typeof picked !== "string") return;
    try {
      project = await projectDirSet(picked);
      await refreshSessionNumber();
    } catch {}
  }

  async function start() {
    arming = true;
    try {
      const config = toConfig();
      await configSet(config, advanceMode);
      await sessionStart(config, advanceMode);
      audio = await audioStatus();
    } catch {
      // commands.ts has already shown the reason
    } finally {
      arming = false;
    }
  }

  function doAdvance() {
    void advance($snap.state, "experimenter");
  }

  async function doAbort() {
    const yes = await confirm("Abort the session? The recording cannot be resumed.", {
      title: "Abort session",
      kind: "warning",
    });
    if (yes) await abort();
  }

  function onKey(e: KeyboardEvent) {
    if (!active || !live) return;
    const action = keyAction(e, "main");
    if (action === "advance") {
      e.preventDefault();
      doAdvance();
    } else if (action === "dnf" && $snap.state === "solve") {
      e.preventDefault();
      void dnf();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<SubjectDisplayControl />

{#if !live}
  <section class="setup">
    <h2>New session</h2>
    <div class="project">
      <span class="label">Project directory</span>
      <code class:bad={!project?.writable}>{project?.path ?? "not chosen"}</code>
      <button onclick={chooseProjectDir}>Choose…</button>
    </div>
    {#if project?.error}
      <p class="bad">{project.error}</p>
    {/if}
    <div class="grid">
      <label
        >subject
        <input type="number" min="1" bind:value={cfg.subject} onchange={refreshSessionNumber} />
      </label>
      <label
        >session
        <input
          type="number"
          min="1"
          bind:value={cfg.session}
          oninput={() => (sessionTouched = true)}
        />
      </label>
      <label>trials <input type="number" min="1" bind:value={cfg.trials} /></label>
      <label>rest pre (s) <input type="number" min="0" step="1" bind:value={cfg.rest_pre} /></label>
      <label
        >rest post (s) <input type="number" min="0" step="1" bind:value={cfg.rest_post} /></label
      >
      <label>scramble length <input type="number" min="1" bind:value={cfg.scramble_len} /></label>
      <label>seed (blank = auto) <input type="number" bind:value={cfg.seed} /></label>
      <label>stream name <input type="text" bind:value={cfg.stream_name} /></label>
      <label
        >advance source
        <select bind:value={advanceMode}>
          <option value="both">both</option>
          <option value="experimenter">experimenter only</option>
          <option value="subject">subject only</option>
        </select>
      </label>
      <label class="wide">comment <input type="text" bind:value={cfg.comment} /></label>
      <label class="check"
        ><input type="checkbox" bind:checked={cfg.no_lsl} /> no LSL (dry run)</label
      >
      <label class="check"><input type="checkbox" bind:checked={cfg.no_beep} /> no beep</label>
    </div>
    <p class="status">
      LSL:
      {#if lsl == null}checking…{:else if lsl.available}<span class="ok"
          >outlet support built in</span
        >{:else}<span class="bad">unavailable — {lsl.error}</span>{/if}
    </p>
    {#if audio?.device === "missing"}
      <p class="status warn">No audio output device: the cues will be silent.</p>
    {/if}
    <button class="big start" onclick={start} disabled={arming || !project?.writable}>
      {arming ? "ARMING…" : "ARM SESSION"}
    </button>
    {#if $snap.state === "done" || $snap.state === "aborted"}
      <p class="note">Previous session {$snap.state}. Results below.</p>
    {/if}
  </section>
{/if}

{#if inSession}
  <section class="live">
    <div class="banner state-{$snap.state}">
      <div class="statename">{stateLabel}</div>
      <div class="trial">
        {#if $snap.trial > 0}trial {$snap.trial} / {$snap.trials_planned}{/if}
      </div>
      <div class="clock">
        {#if $tick?.remaining != null}{fmt($tick.remaining)} s left{/if}
        {#if $tick?.elapsed != null}{fmt($tick.elapsed)} s{/if}
      </div>
    </div>

    {#if $snap.state === "configured" || $snap.state === "break"}
      <div class="scramble">
        <h3>Scramble</h3>
        <code>{$snap.scramble}</code>
        {#if $snap.state === "configured"}
          <p class="note">
            Scramble the cube, confirm Aurora is recording with the '{cfg.stream_name}' stream
            selected, then start.
          </p>
        {/if}
      </div>
    {/if}

    {#if live}
      <div class="controls">
        <button class="big" disabled={!SELF_PACED.includes($snap.state)} onclick={doAdvance}>
          {advanceLabel}<small>(spacebar)</small>
        </button>
        <button class="dnf" disabled={$snap.state !== "solve"} onclick={() => void dnf()}>
          DNF {#if $snap.dnf_pending}✓{/if}<small>(d)</small>
        </button>
        <button class="abort" onclick={doAbort}>ABORT</button>
      </div>
    {/if}

    <div class="results">
      <h3>Trials</h3>
      <table>
        <thead>
          <tr><th>#</th><th>plan (s)</th><th>solve (s)</th><th>DNF</th><th>break (s)</th></tr>
        </thead>
        <tbody>
          {#each $snap.results as t (t.trial)}
            <tr class:dnfrow={t.dnf}>
              <td>{t.trial}</td>
              <td>{fmt(t.plan_s)}</td>
              <td>{fmt(t.solve_s)}</td>
              <td>{t.dnf ? "DNF" : ""}</td>
              <td>{fmt(t.break_s)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <div class="eventlog">
      <h3>Events</h3>
      <ul>
        {#each [...$events].reverse() as e, i (i)}
          <li class={e.kind}><span class="t">{e.t}</span> {e.text}</li>
        {/each}
      </ul>
    </div>
  </section>
{/if}

<style>
  h2,
  h3 {
    font-size: 1rem;
    color: var(--heading);
  }
  .project {
    display: flex;
    gap: 0.6rem;
    align-items: center;
    margin-bottom: 0.8rem;
  }
  .project .label {
    font-size: 0.8rem;
    color: var(--text-muted);
  }
  .project code {
    background: var(--bg-raised);
    padding: 0.3rem 0.5rem;
    border-radius: 4px;
    font-size: 0.85rem;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.6rem 1rem;
  }
  label {
    display: flex;
    flex-direction: column;
    font-size: 0.8rem;
    color: var(--text-muted);
    gap: 0.2rem;
  }
  label.wide {
    grid-column: span 2;
  }
  label.check {
    flex-direction: row;
    align-items: center;
    gap: 0.4rem;
    margin-top: 1rem;
  }
  input,
  select {
    background: var(--bg-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0.35rem 0.5rem;
    font-size: 0.95rem;
  }
  .status {
    font-size: 0.85rem;
  }
  .ok {
    color: var(--ok);
  }
  .bad {
    color: var(--bad);
  }
  .warn {
    color: var(--warn);
  }
  .note {
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  button {
    cursor: pointer;
    border: none;
    border-radius: 6px;
    font-size: 1rem;
    color: white;
    background: var(--bg-raised);
    padding: 0.35rem 0.8rem;
  }
  button:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .big {
    padding: 1rem 2rem;
    font-size: 1.25rem;
    font-weight: 600;
    background: var(--accent);
    display: flex;
    flex-direction: column;
    align-items: center;
  }
  small {
    font-size: 0.7rem;
    font-weight: 400;
    opacity: 0.7;
  }
  .start {
    margin-top: 1rem;
    background: var(--go);
  }
  .controls {
    display: flex;
    gap: 1rem;
    margin: 1.2rem 0;
    align-items: stretch;
  }
  .dnf {
    background: var(--warn);
    padding: 0 1.5rem;
    display: flex;
    flex-direction: column;
    justify-content: center;
    align-items: center;
  }
  .abort {
    background: var(--danger);
    padding: 0 1.5rem;
    margin-left: auto;
  }

  .banner {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    background: var(--bg-raised);
    border-left: 6px solid var(--accent);
    padding: 0.8rem 1rem;
    margin: 1rem 0;
    border-radius: 4px;
  }
  .banner.state-solve {
    border-color: var(--go);
  }
  .banner.state-plan {
    border-color: var(--warn);
  }
  .banner.state-rest_pre,
  .banner.state-rest_post {
    border-color: #666;
  }
  .banner.state-aborted {
    border-color: var(--bad);
  }
  .statename {
    font-size: 1.4rem;
    font-weight: 700;
  }
  .clock {
    font-variant-numeric: tabular-nums;
    font-size: 1.4rem;
  }

  .scramble code {
    display: block;
    font-size: 1.3rem;
    background: var(--bg-raised);
    padding: 0.8rem;
    border-radius: 4px;
    letter-spacing: 0.08em;
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 0.9rem;
  }
  th,
  td {
    text-align: right;
    padding: 0.3rem 0.6rem;
    border-bottom: 1px solid var(--border-soft);
  }
  th:first-child,
  td:first-child {
    text-align: left;
  }
  .dnfrow {
    color: var(--bad);
  }

  .eventlog ul {
    list-style: none;
    padding: 0;
    max-height: 14rem;
    overflow-y: auto;
    font-family: ui-monospace, monospace;
    font-size: 0.78rem;
  }
  .eventlog .t {
    color: var(--text-faint);
    margin-right: 0.5rem;
  }
  .eventlog .rejected {
    color: #d0a060;
  }
  .eventlog .ended {
    color: var(--heading);
  }
  .eventlog .dnf {
    color: var(--bad);
  }
</style>
```

- [ ] **Step 7: Dashboard tab**

`src/dashboard/DashboardTab.svelte`:

```svelte
<script lang="ts">
  import { onMount } from "svelte";
  import { sessionLog, sessionsList } from "../lib/ipc/commands";
  import type { CsvRow, SessionLog } from "../lib/types/session";
  import { chartPoints, linePath, markerOffset, sessionStarts, yMax } from "./chart";

  let sessions = $state<CsvRow[]>([]);
  let solves = $state<CsvRow[]>([]);
  let selected = $state<SessionLog | null>(null);
  let selectedLog = $state<string | null>(null);

  onMount(async () => {
    try {
      const d = await sessionsList();
      sessions = d.sessions;
      solves = d.solves;
    } catch {}
  });

  async function openLog(row: CsvRow) {
    try {
      selected = await sessionLog(row.log);
      selectedLog = row.log;
    } catch {}
  }

  const W = 860;
  const H = 300;
  const PAD = 40;
  const points = $derived(chartPoints(solves));
  const ymax = $derived(yMax(points));
  const xs = (x: number) =>
    PAD + (points.length < 2 ? 0 : (x * (W - 2 * PAD)) / (points.length - 1));
  const ys = (v: number) => H - PAD - (v / ymax) * (H - 2 * PAD);
  const starts = $derived(sessionStarts(points));
</script>

{#if points.length}
  <section>
    <h2>Solve time per trial (all sessions)</h2>
    <svg viewBox="0 0 {W} {H}" role="img" aria-label="Solve and plan time per trial">
      {#each [0, 0.25, 0.5, 0.75, 1] as f (f)}
        <line x1={PAD} x2={W - PAD} y1={ys(f * ymax)} y2={ys(f * ymax)} class="grid" />
        <text x={PAD - 6} y={ys(f * ymax) + 4} class="ylab">{(f * ymax).toFixed(0)}</text>
      {/each}
      {#each starts as x (x)}
        <line x1={xs(x)} x2={xs(x)} y1={PAD} y2={H - PAD} class="sep" />
      {/each}
      <path d={linePath(points, "plan", xs, ys)} class="plan" />
      <path d={linePath(points, "solve", xs, ys)} class="solve" />
      {#each points as p (p.x)}
        {#if p.dnf}
          <text x={xs(p.x)} y={ys(p.solve)} class="dnfmark">✕</text>
        {:else}
          <circle cx={xs(p.x)} cy={ys(p.solve)} r="3" class="solvedot" />
          <circle cx={xs(p.x)} cy={ys(p.plan)} r="2.5" class="plandot" />
        {/if}
      {/each}
      <text x={W - PAD} y={PAD - 8} class="legend solve-t">— solve</text>
      <text x={W - PAD - 90} y={PAD - 8} class="legend plan-t">— plan</text>
      <text x={W - PAD - 170} y={PAD - 8} class="legend dnf-t">✕ DNF</text>
    </svg>
  </section>
{/if}

<section>
  <h2>Sessions</h2>
  {#if sessions.length === 0}
    <p class="note">No sessions recorded yet.</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>subject</th><th>session</th><th>date</th><th>trials</th>
          <th>mean solve (s)</th><th>best (s)</th><th>completed</th><th>comment</th>
        </tr>
      </thead>
      <tbody>
        {#each sessions as r (r.log)}
          <tr class:sel={r.log === selectedLog}>
            <td>{r.subject}</td>
            <td>{r.session}</td>
            <td><button class="link" onclick={() => openLog(r)}>{r.date}</button></td>
            <td>{r.trials_completed}/{r.trials_planned}</td>
            <td>{r.mean_solve_s}</td>
            <td>{r.best_solve_s}</td>
            <td>{r.completed === "1" ? "yes" : "no"}</td>
            <td class="comment">{r.comment}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

{#if selected}
  <section>
    <h2>
      Session detail — sub {selected.subject} ses {selected.session} ({selected.started.slice(
        0,
        16
      )})
    </h2>
    <h3>Trials</h3>
    <table>
      <thead>
        <tr
          ><th>#</th><th>plan (s)</th><th>solve (s)</th><th>DNF</th><th>break (s)</th><th
            >scramble</th
          ></tr
        >
      </thead>
      <tbody>
        {#each selected.trials as t (t.trial)}
          <tr class:dnfrow={t.dnf}>
            <td>{t.trial}</td>
            <td>{t.plan_s}</td>
            <td>{t.solve_s}</td>
            <td>{t.dnf ? "DNF" : ""}</td>
            <td>{t.break_s ?? ""}</td>
            <td class="scr">{t.scramble}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    <h3>Marker timeline</h3>
    <table>
      <thead><tr><th>t (s)</th><th>code</th><th>name</th></tr></thead>
      <tbody>
        {#each selected.markers as m, i (i)}
          <tr>
            <td>{markerOffset(m, selected.markers[0])}</td>
            <td>{m.code}</td>
            <td>{m.name}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </section>
{/if}

<style>
  h2,
  h3 {
    font-size: 1rem;
    color: var(--heading);
  }
  .note {
    color: var(--text-muted);
  }
  svg {
    width: 100%;
    height: auto;
    background: #1b1e24;
    border-radius: 6px;
  }
  .grid {
    stroke: var(--border-soft);
    stroke-width: 1;
  }
  .sep {
    stroke: var(--border);
    stroke-dasharray: 3 3;
  }
  .ylab {
    fill: var(--text-faint);
    font-size: 10px;
    text-anchor: end;
  }
  path {
    fill: none;
    stroke-width: 2;
  }
  .solve {
    stroke: #5b9bd5;
  }
  .plan {
    stroke: var(--warn);
  }
  .solvedot {
    fill: #5b9bd5;
  }
  .plandot {
    fill: var(--warn);
  }
  .dnfmark {
    fill: var(--bad);
    font-size: 12px;
    text-anchor: middle;
  }
  .legend {
    font-size: 11px;
    text-anchor: end;
  }
  .solve-t {
    fill: #5b9bd5;
  }
  .plan-t {
    fill: var(--warn);
  }
  .dnf-t {
    fill: var(--bad);
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 0.85rem;
  }
  th,
  td {
    text-align: right;
    padding: 0.3rem 0.6rem;
    border-bottom: 1px solid var(--border-soft);
  }
  th:first-child,
  td:first-child {
    text-align: left;
  }
  td.comment,
  td.scr {
    text-align: left;
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  tr.sel {
    background: var(--bg-hover);
  }
  .dnfrow {
    color: var(--bad);
  }
  .link {
    background: none;
    border: none;
    color: var(--link);
    cursor: pointer;
    font: inherit;
    padding: 0;
  }
</style>
```

- [ ] **Step 8: Main window shell**

Replace `src/App.svelte`:

```svelte
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { confirm } from "@tauri-apps/plugin-dialog";
  import Toasts from "./lib/Toasts.svelte";
  import { appQuit } from "./lib/ipc/commands";
  import { EVENTS, listenTo } from "./lib/ipc/events";
  import { connect, connected } from "./lib/session";
  import DashboardTab from "./dashboard/DashboardTab.svelte";
  import SessionTab from "./session/SessionTab.svelte";

  let tab = $state<"session" | "dashboard">("session");
  const cleanups: (() => void)[] = [];

  onMount(async () => {
    cleanups.push(await connect());
    cleanups.push(
      await listenTo(EVENTS.appCloseBlocked, async () => {
        const quit = await confirm(
          "A session is live. Abort it and quit? The recording cannot be resumed.",
          {
            title: "Quit cube-nirs",
            kind: "warning",
            okLabel: "Abort and quit",
            cancelLabel: "Keep running",
          }
        );
        if (quit) await appQuit();
      })
    );
  });

  onDestroy(() => cleanups.forEach((c) => c()));
</script>

<main>
  <header>
    <h1>cube-nirs</h1>
    <nav>
      <button class:active={tab === "session"} onclick={() => (tab = "session")}>Session</button>
      <button class:active={tab === "dashboard"} onclick={() => (tab = "dashboard")}>
        Dashboard
      </button>
    </nav>
    <span class="conn" class:ok={$connected}>{$connected ? "connected" : "connecting…"}</span>
  </header>

  <!-- The session tab stays mounted so its live view and keys survive a tab switch. -->
  <div hidden={tab !== "session"}>
    <SessionTab active={tab === "session"} />
  </div>
  {#if tab === "dashboard"}
    <DashboardTab />
  {/if}
</main>

<Toasts />

<style>
  main {
    max-width: 920px;
    margin: 0 auto;
    padding: 1rem 1.5rem 3rem;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 1.5rem;
  }
  h1 {
    font-size: 1.2rem;
    letter-spacing: 0.05em;
  }
  nav {
    display: flex;
    gap: 0.25rem;
  }
  nav button {
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--text-muted);
    font-size: 0.95rem;
    padding: 0.3rem 0.8rem;
    cursor: pointer;
  }
  nav button.active {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .conn {
    margin-left: auto;
    color: var(--bad);
    font-size: 0.85rem;
  }
  .conn.ok {
    color: var(--ok);
  }
</style>
```

- [ ] **Step 9: Run the frontend checks and build**

Run: `npm run format && npm run lint && npm run check && npm run test:unit && npm run build`
Expected: eslint silent, `0 ERRORS 0 WARNINGS`, `Tests 18 passed`, `dist/index.html` built.

- [ ] **Step 10: Dry run in the app (skip on a headless machine)**

Run: `npm run tauri dev`. In the Session tab:
1. Tick "no LSL (dry run)" and "no beep", set rest pre and rest post to 2, then ARM SESSION. The banner reads READY, and the scramble shows.
2. Press Space through one trial. The countdown ticks, the event log lists markers, and the trials table fills in.
3. Press ABORT and confirm. The log reads `session aborted`.
4. Open the Dashboard tab. The aborted session is listed, and clicking its date shows the marker timeline.

- [ ] **Step 11: Commit**

```bash
git add src/App.svelte src/session src/dashboard
git commit -m "Port the control panel: session tab, subject display control, dashboard"
```

---

### Task 15: Subject display and the manual checklist

**Files:**
- Create: `src/subject/display.ts`, `src/subject/display.test.ts`
- Modify: `src/subject/App.svelte` (whole file)
- Modify: `docs/manual-display-checklist.md` (whole file)

**Interfaces:**
- Consumes: `session.ts`, `keys.ts` (Task 13).
- Produces: `display.ts` exports `SUBJECT_ADVANCE_STATES`, `SUBJECT_BUTTON_LABELS`, `subjectCanAdvance(mode, state)` and `breakElapsedText(state, tick)`.

Content rules are unchanged from the 2026-09-02 spec:
- **Rest:** a fixation cross only during `rest_pre` and `rest_post`, and ticks are ignored there.
- **Plan and solve:** one static word.
- **Break:** the scramble plus whole elapsed seconds.
- **Subject advance:** the button and Space work in `subject` or `both` mode, during `plan`, `solve` and `break`.
- **Luminance:** constant.

- [ ] **Step 1: Write the failing unit tests**

`src/subject/display.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { breakElapsedText, subjectCanAdvance } from "./display";
import type { Tick } from "../lib/types/session";

describe("subjectCanAdvance", () => {
  it("allows the subject in subject and both modes during plan, solve and break", () => {
    for (const state of ["plan", "solve", "break"] as const) {
      expect(subjectCanAdvance("subject", state)).toBe(true);
      expect(subjectCanAdvance("both", state)).toBe(true);
      expect(subjectCanAdvance("experimenter", state)).toBe(false);
    }
  });

  it("never during rest or setup", () => {
    for (const state of ["configured", "rest_pre", "rest_post", "done"] as const) {
      expect(subjectCanAdvance("both", state)).toBe(false);
    }
  });
});

describe("breakElapsedText", () => {
  const tick = (state: Tick["state"], elapsed: number | null): Tick => ({
    state,
    trial: 1,
    remaining: null,
    elapsed,
  });

  it("shows whole seconds during a break", () => {
    expect(breakElapsedText("break", tick("break", 12.9))).toBe("12 s");
  });

  it("shows nothing otherwise, including a stale tick", () => {
    expect(breakElapsedText("rest_pre", tick("rest_pre", null))).toBe("");
    expect(breakElapsedText("break", tick("plan", 3))).toBe("");
    expect(breakElapsedText("break", null)).toBe("");
  });
});
```

- [ ] **Step 2: Run them to verify they fail**

Run: `npm run test:unit`
Expected: FAIL: `display.test.ts` cannot import `./display`.

- [ ] **Step 3: Implement the rules**

`src/subject/display.ts`:

```ts
// What the subject display may show and when the subject may advance.

import type { AdvanceMode, SessionStateName, Tick } from "../lib/types/session";

export const SUBJECT_ADVANCE_STATES: SessionStateName[] = ["plan", "solve", "break"];

export const SUBJECT_BUTTON_LABELS: Partial<Record<SessionStateName, string>> = {
  plan: "PRESS AT FIRST TURN",
  solve: "PRESS WHEN CUBE IS DOWN",
  break: "START NEXT TRIAL",
};

/** The subject's button and Space key work only in subject/both mode, in plan/solve/break. */
export function subjectCanAdvance(mode: AdvanceMode, state: SessionStateName): boolean {
  return (mode === "subject" || mode === "both") && SUBJECT_ADVANCE_STATES.includes(state);
}

/** Whole seconds during a break; nothing in any other state (no numbers during trials). */
export function breakElapsedText(state: SessionStateName, tick: Tick | null): string {
  if (state !== "break" || tick?.state !== "break" || tick.elapsed == null) return "";
  return `${Math.floor(tick.elapsed)} s`;
}
```

- [ ] **Step 4: The display**

Replace `src/subject/App.svelte`:

```svelte
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { keyAction } from "../lib/keys";
  import { advance, connect, state as snap, tick } from "../lib/session";
  import { SUBJECT_BUTTON_LABELS, breakElapsedText, subjectCanAdvance } from "./display";

  // The display is a visual stimulus (occipital recording): constant
  // mid-grey, no motion, no numbers during trials. Its CSS is complete here
  // and in subject.html; it imports no shared stylesheet.

  let disconnect: (() => void) | null = null;

  onMount(async () => {
    disconnect = await connect();
  });
  onDestroy(() => disconnect?.());

  const showButton = $derived(subjectCanAdvance($snap.advance_mode, $snap.state));
  const buttonLabel = $derived(SUBJECT_BUTTON_LABELS[$snap.state] ?? "ADVANCE");
  const elapsed = $derived(breakElapsedText($snap.state, $tick));

  function doAdvance() {
    void advance($snap.state, "subject");
  }

  function onKey(e: KeyboardEvent) {
    if (!showButton) return;
    if (keyAction(e, "subject") === "advance") {
      e.preventDefault();
      doAdvance();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<main>
  {#if $snap.state === "rest_pre" || $snap.state === "rest_post"}
    <div class="cross">+</div>
  {:else if $snap.state === "plan"}
    <div class="word">PLAN</div>
  {:else if $snap.state === "solve"}
    <div class="word">SOLVE</div>
  {:else if $snap.state === "break"}
    <div class="break">
      <div class="scramble">{$snap.scramble}</div>
      <div class="elapsed">{elapsed}</div>
    </div>
  {:else if $snap.state === "done"}
    <div class="word small">Session complete.</div>
  {:else if $snap.state === "configured"}
    <div class="word small">Waiting to start…</div>
  {:else if $snap.state === "aborted"}
    <div class="word small">Session stopped.</div>
  {:else}
    <div class="cross dim">+</div>
  {/if}

  {#if showButton}
    <button onclick={doAdvance}>{buttonLabel}</button>
  {/if}
</main>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: #808080;
    color: #1a1a1a;
    font-family: system-ui, sans-serif;
    cursor: none;
    overflow: hidden;
  }
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4vh;
  }
  .cross {
    font-size: 12vh;
    font-weight: 300;
  }
  .cross.dim {
    opacity: 0.4;
  }
  .word {
    font-size: 14vh;
    font-weight: 700;
    letter-spacing: 0.06em;
  }
  .word.small {
    font-size: 6vh;
    font-weight: 400;
  }
  .break {
    text-align: center;
  }
  .scramble {
    font-family: ui-monospace, monospace;
    font-size: 6vh;
    max-width: 90vw;
    line-height: 1.4;
  }
  .elapsed {
    margin-top: 3vh;
    font-size: 4vh;
    font-variant-numeric: tabular-nums;
    min-height: 5vh;
  }
  button {
    font-size: 4.5vh;
    padding: 3vh 8vw;
    border: 2px solid #1a1a1a;
    border-radius: 12px;
    background: #8f8f8f;
    color: #1a1a1a;
    cursor: none;
  }
  button:active {
    background: #999;
  }
</style>
```

- [ ] **Step 5: Run the frontend checks and build**

Run: `npm run format && npm run lint && npm run check && npm run test:unit && npm run build`
Expected: `0 ERRORS 0 WARNINGS`, `Test Files 6 passed`, `Tests 22 passed`, `dist/subject.html` built.

- [ ] **Step 6: Rewrite the manual checklist for the desktop app**

Replace `docs/manual-display-checklist.md`:

```markdown
# Manual checklist — control panel & subject display

The frontend is deliberately too thin to carry logic, so it is verified by
hand before a recording day. Run the installed app (or `npm run tauri dev`)
with two monitors and walk through a dry run: tick "no LSL (dry run)" and
leave "no beep" unticked so the cue is heard.

## Control panel — Session tab

- [ ] The project directory shows the resolved absolute path; Choose… changes
      it and survives an app restart; an unwritable folder shows the error and
      disables ARM SESSION.
- [ ] Session number prefills from `data/sessions.csv` and updates when the
      subject changes; typing a session number stops the auto-prefill.
- [ ] LSL status line reads "outlet support built in" on a release build.
- [ ] With no audio output device, arming shows the amber "cues will be
      silent" note and the session still runs.
- [ ] ARM SESSION → banner shows READY with the first scramble; the same
      scramble appears in the JSON log afterwards.
- [ ] Unticking "no LSL" with LSL blocked (e.g. firewall) refuses to arm and
      shows "could not create LSL outlet: liblsl could not open a socket …".
- [ ] START SESSION button and Space both advance; two rapid presses produce
      one advance plus a logged rejection in the event log.
- [ ] REST countdowns tick down (~5 Hz) and match the configured durations;
      the cue sounds once at the end of REST pre, once after REST post, twice
      after the last trial.
- [ ] DNF button and `d` work only during SOLVE; the ✓ appears and the trial
      row turns red when completed.
- [ ] ABORT asks for confirmation; cancel does nothing; confirm pushes the
      ABORT marker and ends the session.
- [ ] Trial table fills in live (plan_s, solve_s, DNF, break_s).
- [ ] Reload the window (Ctrl+R) mid-session: it re-seeds from the snapshot
      and the session is unaffected.
- [ ] Switching to the Dashboard tab and back mid-session keeps the live view;
      Space does nothing while the Dashboard tab is showing.

## Subject display control

- [ ] The monitor list names both monitors and marks the primary one.
- [ ] Show places the subject display fullscreen on the chosen monitor with no
      cursor; Hide hides it; Show again restores it without a flash.
- [ ] With one monitor connected, the note says so and nothing covers the
      control panel at startup.

## Subject display window

- [ ] REST (pre/post): static fixation cross on mid-grey; no numbers, no motion.
- [ ] PLAN / SOLVE: single static word; background luminance unchanged.
- [ ] BREAK: scramble in large type, whole elapsed seconds, big ADVANCE button.
- [ ] Advance-source mode: in `experimenter` mode no buttons appear and Space
      on the subject display does nothing; in `subject`/`both` mode buttons
      appear during PLAN ("press at first turn"), SOLVE ("press when cube is
      down"), BREAK, and Space advances exactly one block.
- [ ] Touch on the subject button advances exactly one block (the mouse
      cursor is hidden on this window by design).
- [ ] DONE shows "Session complete."; no flashes or layout shifts between states.
- [ ] Alt-F4 on the subject display only hides it; the session continues.

## Dashboard tab

- [ ] Sessions table lists `data/sessions.csv`; clicking a date opens the
      marker timeline and per-trial breakdown from the JSON log.
- [ ] Trend chart shows solve and plan series; DNF trials marked with ✕.
- [ ] Opening the dashboard during a live session does not disturb it.

## App lifecycle

- [ ] Closing the control panel while idle closes the subject display and
      exits the app.
- [ ] Closing the control panel while live asks "Abort it and quit?"; Keep
      running leaves everything untouched; Abort and quit pushes ABORT, the
      JSON log and `sessions.csv` row are written, and the app exits.
```

- [ ] **Step 7: Walk the subject-display part of the checklist once (skip on a headless machine)**

Run: `npm run tauri dev` on a machine with two monitors and tick through "Subject display window".

- [ ] **Step 8: Commit**

```bash
git add src/subject docs/manual-display-checklist.md
git commit -m "Port the subject display and update the manual display checklist"
```

---


### Task 16: CI, release workflow and developer docs

**Files:**
- Create: `.github/workflows/ci.yml`
- Create: `.github/workflows/release.yml`
- Create: `scripts/release.mjs`
- Modify: `README.md` (the "Planned migration" section)

**Interfaces:**
- Consumes: the npm scripts (Task 2), `cargo test` (Tasks 2–13).
- Produces:
  - `npm run release -- X.Y.Z` bumps `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.lock`, commits, and creates tag `vX.Y.Z`.
  - A `v*` tag triggers `release.yml`, which uploads a draft GitHub release with `cube-nirs_X.Y.Z_x64-setup.exe` and a portable `cube-nirs.exe` artifact.

- [ ] **Step 1: CI workflow**

`.github/workflows/ci.yml`:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:
  workflow_dispatch:

jobs:
  rust:
    name: Rust (fmt, clippy, test)
    runs-on: ubuntu-latest
    defaults:
      run:
        working-directory: src-tauri
    env:
      # liblsl's vendored Boost predates C++17/20 and modern glibc; same flags as the dev box.
      CXXFLAGS: -std=gnu++14 -fpermissive -DPTHREAD_STACK_MIN=16384
    steps:
      - uses: actions/checkout@v4

      - name: Install system dependencies (Tauri, liblsl, ALSA)
        run: |
          sudo apt-get update
          sudo apt-get install -y \
            cmake \
            build-essential \
            libasound2-dev \
            libgtk-3-dev \
            libwebkit2gtk-4.1-dev \
            librsvg2-dev \
            libsoup-3.0-dev \
            libjavascriptcoregtk-4.1-dev

      - uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy

      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: src-tauri

      - name: Format check
        run: cargo fmt --check

      # dead_code stays a warning: unused API surface is reviewed by humans.
      - name: Clippy
        run: cargo clippy --all-targets -- -D warnings -A dead_code

      - name: Tests
        run: cargo test

      - name: Build without LSL (no CMake)
        run: cargo check --no-default-features --all-targets

  frontend:
    name: Frontend (format, lint, check, test, build)
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - uses: actions/setup-node@v4
        with:
          node-version: 22
          cache: npm

      - run: npm ci

      - name: Prettier check
        run: npm run format:check

      - name: ESLint
        run: npm run lint

      - name: Type check (svelte-check)
        run: npm run check

      - name: Unit tests (vitest)
        run: npm run test:unit

      - name: Build
        run: npm run build
```

- [ ] **Step 2: Release workflow**

`.github/workflows/release.yml`:

```yaml
name: release

on:
  push:
    tags: ["v*"]
  workflow_dispatch:

jobs:
  windows:
    runs-on: windows-latest
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@v4

      - uses: actions/setup-node@v4
        with:
          node-version: 22
          cache: npm

      - uses: dtolnay/rust-toolchain@stable

      - uses: Swatinem/rust-cache@v2
        with:
          workspaces: "./src-tauri -> target"

      - run: npm ci

      - uses: tauri-apps/tauri-action@v1
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
        with:
          tagName: ${{ github.ref_name }}
          releaseName: "cube-nirs ${{ github.ref_name }}"
          releaseDraft: true
          args: --bundles nsis

      - name: Upload the bare exe (portable fallback)
        uses: actions/upload-artifact@v4
        with:
          name: cube-nirs-portable-exe
          path: src-tauri/target/release/cube-nirs.exe
```

- [ ] **Step 3: Release script**

`scripts/release.mjs`:

```js
#!/usr/bin/env node
// Local release-bump script for cube-nirs.
//
//   npm run release -- X.Y.Z
//
// Bumps the version in package.json, src-tauri/Cargo.toml,
// src-tauri/tauri.conf.json and the cube-nirs block of src-tauri/Cargo.lock,
// then commits "Bump version to X.Y.Z" and creates an annotated tag vX.Y.Z.
// It does not push: pushing the tag starts .github/workflows/release.yml.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..");

function die(msg) {
  console.error(`\x1b[31merror:\x1b[0m ${msg}`);
  process.exit(1);
}

function git(...args) {
  return execFileSync("git", args, { cwd: repoRoot, encoding: "utf8" }).trim();
}

const version = process.argv[2];
if (!version) {
  console.log("usage: npm run release -- X.Y.Z");
  process.exit(0);
}
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  die(`"${version}" is not a valid semver (expected X.Y.Z, digits only)`);
}
const tag = `v${version}`;

if (git("status", "--porcelain")) {
  die("working tree is not clean — commit or stash your changes first");
}
if (git("tag", "--list", tag)) {
  die(`tag ${tag} already exists`);
}

const edits = [
  { file: "package.json", re: /("version"\s*:\s*")\d+\.\d+\.\d+(")/ },
  { file: "src-tauri/Cargo.toml", re: /(^version\s*=\s*")\d+\.\d+\.\d+(")/m },
  { file: "src-tauri/tauri.conf.json", re: /("version"\s*:\s*")\d+\.\d+\.\d+(")/ },
  { file: "src-tauri/Cargo.lock", re: /(name = "cube-nirs"\r?\nversion = ")\d+\.\d+\.\d+(")/ },
];

const touched = [];
for (const { file, re } of edits) {
  const path = join(repoRoot, file);
  const before = readFileSync(path, "utf8");
  if (!re.test(before)) die(`could not find a version to bump in ${file}`);
  const after = before.replace(re, `$1${version}$2`);
  if (after === before) die(`version in ${file} is already ${version}`);
  writeFileSync(path, after);
  touched.push(file);
  console.log(`  bumped ${file}`);
}

git("add", ...touched);
git("commit", "-m", `Bump version to ${version}`);
git("tag", "-a", tag, "-m", `Release ${tag}`);

console.log(`\n\x1b[32m✓\x1b[0m committed and tagged ${tag}\n`);
console.log("next steps:");
console.log("  git push origin HEAD");
console.log(`  git push origin ${tag}     # builds the NSIS installer into a draft GitHub release`);
console.log("  then publish the draft release on GitHub");
```

- [ ] **Step 4: Check the files parse**

Run: `npx prettier --check .github/workflows/ci.yml .github/workflows/release.yml scripts/release.mjs`
Expected: `All matched files use Prettier code style!` (run `npx prettier --write` on them first if it lists a file; a YAML syntax error fails here instead).

Run: `node scripts/release.mjs`
Expected: `usage: npm run release -- X.Y.Z`

- [ ] **Step 5: Document the dev loop during the migration**

In `README.md`, replace the whole `## Planned migration (Rust + Tauri + Svelte)` section with:

````markdown
## Desktop app (Rust + Tauri + Svelte, in development)

The Python server and browser views are being replaced by a single desktop app
(`src/`, `src-tauri/`). Design: `docs/superpowers/specs/2026-09-13-tauri-migration-design.md`;
plan: `docs/superpowers/plans/2026-09-13-tauri-migration.md`; decisions in `docs/adr/`.
Until the cutover commit lands, the Python sections below are still how a session is run.

Linux dev box (Arch/CachyOS): `sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl librsvg xdotool cmake`,
then create the machine-local `.cargo/config.toml` described in the plan (Task 2, Step 2).

```
npm ci
npm run tauri dev                      # control panel + subject display
cd src-tauri && cargo test             # engine, byte-compat golden tests, driver
npm run test:unit && npm run check && npm run lint
```
````

- [ ] **Step 6: Commit**

```bash
git add .github/workflows/ci.yml .github/workflows/release.yml scripts/release.mjs README.md
git commit -m "Add CI, the Windows release workflow and the release script"
```

- [ ] **Step 7: Push the branch and confirm CI is green**

Run: `git push -u origin tauri-migration && gh pr create --fill --draft`
Then: `gh pr checks --watch`
Expected: both `Rust (fmt, clippy, test)` and `Frontend (format, lint, check, test, build)` pass. If the Rust job fails compiling `lsl-sys`, compare the compiler error with Task 2 Step 2 before changing anything else.

---

### Task 17: Acquisition-PC gate (human task)

**Files:** none (results go in the PR description).

**Interfaces:**
- Consumes: a green CI run (Task 16) and the Task 15 checklist.
- Produces: the go/no-go for Task 18.

This task needs the acquisition PC, its two monitors, the Aurora software and the experimenter. An agent prepares the release and records results. It does not tick boxes it did not observe.

- [ ] **Step 1: Build an installer**

On the branch: `npm run release -- 0.1.0`, then `git push origin HEAD v0.1.0`.
Expected: the `release` workflow finishes, and a draft release lists `cube-nirs_0.1.0_x64-setup.exe`.

- [ ] **Step 2: Install on the acquisition PC**

1. Check the Visual C++ 2015-2022 x64 runtime (Apps → Installed apps). If it is missing, run `vc_redist.x64.exe /install /passive /norestart`.
2. Run the setup exe. No admin rights are needed; accept SmartScreen's "More info → Run anyway" once.
3. Start cube-nirs and choose the git checkout as the project directory.

- [ ] **Step 3: Installed-app dry run on both monitors**

Walk every section of `docs/manual-display-checklist.md` with "no LSL" ticked. Record any unticked item in the PR.

- [ ] **Step 4: Live LSL dry run with Aurora**

1. Open the firewall for UDP 16571 and TCP+UDP 16572–16604 if Windows prompts or Aurora cannot see the stream.
2. In Aurora, start a recording with the `Trigger` stream selected.
3. In cube-nirs, untick "no LSL", tick "no beep", and run 2 trials with rests of 5 s.
4. Confirm Aurora shows codes `1, 10, 20, 30, 40, 50, 10, 20, 30, 40, 2` in order.
5. Confirm the JSON log's `t_lsl` values are present, not `null`.

- [ ] **Step 5: LSL loopback and the no-network case on the acquisition PC**

With the Rust toolchain on the PC (or a Windows dev machine on the same network):
1. Run `cd src-tauri && cargo test session::outlet -- --ignored`. Expected: `1 passed`.
2. Disable all network adapters and arm a session without "no LSL". Record whether it arms, or refuses with the operator hint. Either outcome is acceptable; record it.

- [ ] **Step 6: Cue volume**

Run a session without "no beep" and confirm the cue is clearly audible and not startling on the room speakers. If it is not, change `VOLUME` in `src-tauri/src/session/beeper.rs` in a follow-up commit and repeat Step 1.

- [ ] **Step 7: Record the gate**

Paste into the PR description:
- the checklist results
- the Aurora code sequence
- the loopback result
- the no-network outcome
- the volume decision

Continue to Task 18 only when Steps 3–6 pass.

---

### Task 18: Cutover

**Files:**
- Delete:
  - `app/`
  - `scripts/run_session.py`, `scripts/beep.py`, `scripts/scramble.py`, `scripts/triggers.py`
  - `scripts/gen_golden_fixtures.py` (it imports the Python app; the fixtures it wrote stay)
  - `tests/` (every `*.py`, `conftest.py` and `tests/fixtures/`, whose copies live in `src-tauri/tests/fixtures/`)
  - `requirements.txt`
- Modify: `README.md` (whole file)
- Modify: `.gitignore` (drop the Python-only entries)
- Modify: `src-tauri/src/session/compat_tests.rs`, `src-tauri/src/session/engine.rs`, `src-tauri/src/session/store.rs`, `src-tauri/src/session/mod.rs`, `src-tauri/src/pyfmt.rs` (doc comments only, when they point at deleted Python files)

**Interfaces:**
- Consumes: Task 17's go decision.
- Produces: a repository with one runnable app.

- [ ] **Step 1: Delete the Python app**

```bash
git rm -r app tests requirements.txt scripts/run_session.py scripts/beep.py scripts/scramble.py scripts/triggers.py scripts/gen_golden_fixtures.py
```

- [ ] **Step 2: Keep `make_tables.py` working**

Run: `python3 scripts/make_tables.py && git status --short protocol report`
Expected: it writes the three tables. `protocol/tables/triggers.tex` is unchanged, and the report tables change only if `data/*.csv` did. It needs only the standard library.

- [ ] **Step 3: Point doc comments at what still exists**

Run: `git grep -n "app/server\|scripts/scramble.py\|scripts/triggers.py\|run_session\|test_engine.py\|test_compat.py\|test_store.py\|gen_golden_fixtures" -- src-tauri src`
Every hit is a doc comment or a test comment. Reword each to describe the behaviour without the deleted path. For example, "identical to `scripts/scramble.py` for every seed" becomes "identical to the original Python scramble generator (CPython `random.Random`) for every seed". Keep the fixture file names as they are.

Then run: `cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings -A dead_code && cargo test`
Expected: clippy clean; `ok. 76 passed; 0 failed; 1 ignored`.

- [ ] **Step 4: Trim `.gitignore`**

Remove the lines `__pycache__/`, `.venv/`, `app/web/node_modules/` and `.pytest_cache/`. Keep `data/raw/`, the LaTeX block and the Tauri block.

- [ ] **Step 5: Rewrite the README**

Replace `README.md`:

````markdown
# cube-nirs

Rubik's Cube re-learning tracked with fNIRS (prefrontal + occipital).

```
src/                     Svelte frontend: control panel (index.html) and subject display (subject.html)
src-tauri/               Rust app: session engine, LSL outlet, audio cue, file I/O, Tauri commands
protocol/triggers.json   marker code table (single source of truth)
protocol/protocol.tex    experimental protocol + trigger table
scripts/make_tables.py   regenerate LaTeX tables from triggers.json and data/*.csv
scripts/release.mjs      bump versions and tag a release
report/report.tex        progress report (sessions/solves tables, notes)
logs/                    per-session json (committed)
data/solves.csv          one row per solve
data/sessions.csv        one row per session
data/raw/                fNIRS recordings (git-ignored)
examples/                old runner scripts used as reference
docs/                    spec, ADRs, research, manual display checklist
```

## Install (Windows 11 acquisition PC)

1. Download `cube-nirs_X.Y.Z_x64-setup.exe` from the GitHub release and run it
   (no admin rights needed; accept SmartScreen's "Run anyway" once).
2. `git clone https://github.com/adamaske/cube-nirs` for the data.
3. Start cube-nirs and choose the checkout as the project directory
   (Session tab → Project directory → Choose…).

Firewall: LSL uses UDP 16571 and TCP/UDP 16572–16604.

## Run a session

Start the fNIRS recording first and select the `Trigger` LSL stream. Open
cube-nirs: the control panel is on monitor 1 and the subject display opens
fullscreen on monitor 2 (Session tab → Subject display to move, show or hide
it). Fill in the setup, ARM SESSION, scramble the cube, confirm Aurora is
recording, then press Space to start. `docs/manual-display-checklist.md` is
the pre-recording-day check.

After the session:

```
python scripts/make_tables.py
cd report && latexmk -pdf report.tex
```

Then commit `logs/` and `data/*.csv` and push.

## Develop

Linux dev box (Arch/CachyOS):

```
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl librsvg xdotool cmake
```

GCC 16 needs a machine-local `.cargo/config.toml` to build the vendored liblsl:

```toml
[env]
CXXFLAGS = "-std=gnu++14 -fpermissive -DPTHREAD_STACK_MIN=16384"
```

```
npm ci
npm run tauri dev
cd src-tauri && cargo test
npm run test:unit && npm run check && npm run lint
```

Release: `npm run release -- X.Y.Z`, then `git push origin HEAD vX.Y.Z`; the
release workflow builds the NSIS installer into a draft GitHub release.
````

- [ ] **Step 6: Final verification**

Run: `cd src-tauri && cargo test && cd .. && npm run format:check && npm run lint && npm run check && npm run test:unit && npm run build`
Expected: all green.

Run: `git grep -n "python -m app.server\|pytest\|requirements.txt" -- . ':!docs'`
Expected: no output.

- [ ] **Step 7: Commit (one cutover commit, per the spec)**

```bash
git add -A
git commit -m "Cut over to the desktop app: remove the Python server, views and tests"
```

Push, wait for CI (`gh pr checks --watch`), then mark the PR ready for review.
