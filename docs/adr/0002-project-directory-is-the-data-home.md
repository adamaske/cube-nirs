---
status: accepted
---
# Session data is written into a user-chosen project directory, not the app-data dir

A packaged desktop app would normally write to the OS app-data directory, but this project's workflow is "commit `logs/` and `data/*.csv` after every session". The app therefore has one persisted setting, the project directory (`<app_config_dir>/project_dir.txt`), which on the acquisition PC is the git checkout, and keeps today's `logs/` + `data/` layout inside it. Debug builds default to the repo root; release builds refuse to arm until a directory is chosen. Decided in #9.

## Considered options

- App-data dir plus an export step: a second copy of the data and a new way to lose it; the LaTeX tooling reads the repo paths.
