---
status: accepted
---
# `protocol/triggers.json` is the single source of truth for marker codes

`scripts/triggers.py` was the source of truth and fed both the engine and the LaTeX protocol table. With the engine in Rust, a Python module can no longer be shared, so the table moves to a language-neutral ordered JSON array embedded by Rust at compile time (`include_str!`, validated by a unit test) and read by `scripts/make_tables.py`. Order in the file is the order in the session log's `triggers` object and in `protocol.tex`. Decided in #10.
