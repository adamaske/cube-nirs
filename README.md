# cube-nirs

Rubik's Cube re-learning tracked with fNIRS (prefrontal + occipital).

```
app/server/              session GUI backend: engine (state machine), FastAPI, LSL, file I/O
app/web/                 Svelte frontend source; built output committed in app/web/dist/
scripts/run_session.py   run one session in the terminal (thin CLI over app/server/engine.py)
scripts/triggers.py      marker code table (single source of truth)
scripts/scramble.py      random scramble generator
scripts/make_tables.py   regenerate LaTeX tables from triggers.py and data/*.csv
protocol/protocol.tex    experimental protocol + trigger table
report/report.tex        progress report (sessions/solves tables, notes)
logs/                    per-session json + log (committed)
data/solves.csv          one row per solve
data/sessions.csv        one row per session
data/raw/                fNIRS recordings (git-ignored)
examples/                old runner scripts used as reference
```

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

## Setup (Windows 11 acquisition PC)

```
git clone https://github.com/adamaske/cube-nirs
cd cube-nirs
python -m venv .venv
.venv\Scripts\activate
pip install -r requirements.txt
```

## Run a session (GUI)

```
python -m app.server
```

Then open `http://localhost:8765/` (experimenter control panel),
`http://localhost:8765/subject` on the second monitor (F11 for fullscreen),
and `http://localhost:8765/dashboard` for past-session stats. The acquisition
PC needs only Python; `app/web/dist/` is committed, so Node is a
dev-machine-only dependency (`cd app/web && npm install && npm run build`
after changing the frontend).

## Run a session (terminal fallback)

```
python scripts/run_session.py --subject 1 --trials 5
python scripts/run_session.py --no-lsl --no-beep --rest-pre 2 --rest-post 2   # quick dry run
python scripts/run_session.py --help
```

## Tests

```
pip install pytest httpx
python -m pytest tests/
```

Start the fNIRS recording first and select the `Trigger` LSL stream. After the session:

```
python scripts/make_tables.py
cd report && latexmk -pdf report.tex
```

Then commit `logs/` and `data/*.csv` and push.
