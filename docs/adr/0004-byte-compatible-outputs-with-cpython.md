---
status: accepted
---
# Session outputs stay byte-identical to what the CPython code wrote

`logs/*.json`, `data/solves.csv` and `data/sessions.csv` are analysed by tooling written against the Python output, and past sessions are committed in that format. The Rust port therefore reproduces CPython's `json.dump(indent=2)` (shortest-roundtrip floats with CPython's exponent layout, `ensure_ascii` escaping, insertion key order, no trailing newline), `round()`, `csv` excel dialect (CRLF, minimal quoting, header only on a new file), `isoformat()` (six microsecond digits or none), `time.time()`'s integer-nanosecond division, and `random.Random(seed).choice` for scrambles (MT19937 `init_by_array`). This is why `src-tauri/src/pyfmt.rs` and `scramble.rs` exist and why floats are never formatted with `{:?}`/`Display`. Verified in `docs/research/output-byte-compat.md`; decided in #5 and #13.

## Consequences

- A future CPython change to `random` would not be tracked; the Rust algorithm is pinned and fixture scrambles are tested.
- Deterministic raw-byte golden fixtures must be regenerated from the Python code before it is deleted.
