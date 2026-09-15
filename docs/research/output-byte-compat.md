# Byte-compatible JSON/CSV output and CPython-seeded scramble parity in Rust

Resolves GitHub issue #5 (part of #2). Question: what must a Rust port do so
that `logs/*.json`, `data/solves.csv` and `data/sessions.csv` are byte-identical
to what the Python code (`app/server/store.py`, `app/server/engine.py`,
`scripts/scramble.py`) writes, and can scrambles be reproduced for a given seed?

Toolchain used for the empirical checks: CPython 3.14.7, cargo 1.97.1,
serde_json 1.0.151 (float backend `zmij` 1.0.23), ryu 1.0.23, csv 1.4.0
(csv-core 0.1.13), chrono 0.4.45, pyrand 0.2.0, mt19937 3.3.0. Scratch code
lived outside the repo; every result below was reproduced by running it.

Short version: **exact byte parity is achievable for all three outputs and for
scrambles.** There are nine real divergences (table in section 6); all are fixed
with either a crate feature, a builder option, or a small formatting function.
The two that are easy to miss are (a) `time.time()`'s ns-to-float conversion,
which differs from `Duration::as_secs_f64` in the last bit for ~27 % of
timestamps, and (b) Rust's `{:?}` float formatting, which breaks exact-half
ties differently from CPython (ryu/zmij do not).

---

## 1. What the Python code actually writes

### 1.1 JSON log (`logs/<base>.json`)

`Store.save_json` does `json.dump(session, f, indent=2)` with the file opened
in text mode `"w"` (`app/server/store.py`, lines 24-26). Everything else is
default: `ensure_ascii=True`, `separators=None`, `sort_keys=False`,
`allow_nan=True`.

The dict is built in `Session.__init__` (`app/server/engine.py` lines 179-187)
with this insertion order:

```
subject, session, started, params, seed, stream, triggers, markers, trials, completed[, ended]
```

- `params` is `dataclasses.asdict(SessionConfig)` (engine.py 134-135), so its
  key order is the dataclass field order: `subject, session, trials, rest_pre,
  rest_post, scramble_len, seed, stream_name, stream_type, source_id, no_lsl,
  no_beep, comment`. `rest_pre`/`rest_post` are Python floats (`20.0`, `45.0`
  defaults; `0.2` in the fixture), `seed` is `None` -> `null` when auto-derived.
- `triggers` is `{c: n for c, (n, _) in TRIGGERS.items()}` (engine.py 185)
  with **int keys** in the insertion order of `scripts/triggers.py`:
  `1, 2, 10, 20, 30, 40, 50, 60, 99`. `json` coerces them to the strings
  `"1"`, `"2"`, `"10"`, ... in that same order (fixture lines 24-34).
- `markers[]` entries: `code` (int), `name`, `t_wall` (raw `time.time()`
  float, e.g. `1788380253.4904058`), `t_lsl` (`null` with `--no-lsl`).
- `trials[]` entries: `trial`, `scramble`, `dnf` (bool), `t_rest_pre`,
  `t_plan`, `t_solve`, `t_rest_post` (raw wall floats), `plan_s` and `solve_s`
  (`round(..., 3)`, engine.py 381-382), and `break_s` (`round(..., 1)`, engine.py
  394) **only on non-final trials** (fixture: trial 2 has no `break_s`).
- `completed` is bool; `ended` is `datetime.now().isoformat()` appended at the
  end (engine.py 414). Because the log is re-dumped after every marker, the
  penultimate dumps lack `ended`; the final file has it last.
- `json.dump` writes **no trailing newline**: `Lib/json/__init__.py` `dump()`
  is just `for chunk in iterable: fp.write(chunk)`
  (https://github.com/python/cpython/blob/3.14/Lib/json/__init__.py), and
  `encode()`/`iterencode()` end with the closing `}`
  (https://github.com/python/cpython/blob/3.14/Lib/json/encoder.py). Verified:
  `tests/fixtures/pre_refactor_log.json` ends in `}` with no `\n` (`cat -A`).

### 1.2 CSVs (`data/solves.csv`, `data/sessions.csv`)

`Store._append_csv` (store.py 28-34): `open(path, "a", newline="")`,
`csv.DictWriter(f, fieldnames=list(row.keys()))`, `writeheader()` only if the
file did not exist, then `writerow(row)`. Default dialect is `excel`.

Row dicts (engine.py 398-402 and 417-425):

- solves: `subject, session, trial, date (strftime "%Y-%m-%d"), plan_s, solve_s,
  dnf (int(bool) -> 0/1), break_s (float or "" on the last trial), scramble`.
- sessions: `subject, session, date (strftime "%Y-%m-%d %H:%M"),
  trials_completed, trials_planned, mean_solve_s, best_solve_s (round(...,2) or
  "" when no solved trials), completed (0/1), log (basename), comment`.

Observed bytes (`cat -A`): every line, header included, ends in `^M$`
(`\r\n`); empty cells are literally empty (`1,1,2026-09-02 22:40,0,5,,,0,...`
in `data/sessions.csv`); floats appear as `0.0`, `2.84`; the `comment` cell
is empty when the comment is `""`.

### 1.3 Timestamps

- `self.started = datetime.now()`; `stamp = started.strftime("%Y%m%d_%H%M%S")`
  (engine.py 174-175) used in the log basename `sub-01_ses-01_20260902_221733`.
- `"started": started.isoformat()` and `"ended": datetime.now().isoformat()`:
  naive local time, `T` separator, six-digit microseconds **unless the
  microsecond field is 0, in which case the fraction is omitted entirely**.
- `t_wall` etc. = `time.time()` (engine.py `RealClock.now`, 139-141).
- `seed = int(started.timestamp())` when not given (engine.py 177).

### 1.4 Scramble

`scripts/scramble.py`: `rng = random.Random(seed)`; each move is
`rng.choice(FACES)` (retried while it repeats the previous face or would make a
third move on one axis) followed by `rng.choice(SUFFIX)`. Every `choice` is
`seq[self._randbelow(len(seq))]`.

---

## 2. JSON: CPython behaviour vs serde_json

### 2.1 Layout (`indent=2`)

CPython docs: "If `None` (the default), *separators* defaults to `(', ', ': ')`
if *indent* is `None`, and `(',', ': ')` otherwise"
(https://docs.python.org/3/library/json.html#json.dump). The encoder builds
`newline_indent = '\n' + _indent * _current_indent_level` and
`item_separator = _item_separator + newline_indent`
(https://github.com/python/cpython/blob/3.14/Lib/json/encoder.py). Empty
containers are emitted as `[]` / `{}` with no inner newline (verified:
`json.dumps({"e":{},"l":[]}, indent=2)` -> `'{\n  "e": {},\n  "l": []\n}'`).

serde_json `PrettyFormatter::new()` uses `with_indent(b"  ")`,
`begin_object_value` writes `b": "`, `begin_array_value`/`begin_object_key`
write `b",\n"` between items, and `end_array`/`end_object` skip the newline
when `!self.has_value` so empties print as `[]`/`{}`
(https://github.com/serde-rs/json/blob/master/src/ser.rs). `to_string_pretty`
does not append a newline.

Verified side by side: `json.dumps(obj, indent=2)` and
`serde_json::to_string_pretty` produced identical text for the nested test
object (section 5) except for the two items below. **Layout: no divergence.**

### 2.2 `ensure_ascii` escaping

CPython: "If `True` (the default), the output is guaranteed to have all
incoming non-ASCII and non-printable characters escaped"
(https://docs.python.org/3/library/json.html). The encoder regex is
`ESCAPE_ASCII = re.compile(r'([\\"]|[^\ -~])')`: everything outside
`0x20..0x7E` except `\b \f \n \r \t \" \\` becomes `\uXXXX` (lower-case hex),
with surrogate pairs above U+FFFF
(https://github.com/python/cpython/blob/3.14/Lib/json/encoder.py).

serde_json's escape table gives short escapes to `\b \f \n \r \t \" \\`,
`\u00XX` to the other C0 controls, and **leaves all other bytes, including
non-ASCII UTF-8 and U+007F, unescaped**
(https://github.com/serde-rs/json/blob/master/src/ser.rs).

Observed: Python `"héllo ✓ ☃ 😀 \t"`,
serde_json `"héllo ✓ ☃ 😀 \t\x7f"` (DEL raw). The only free-text fields
are `params.comment` and (in CSV) `comment`, so this matters only when the
experimenter types non-ASCII. Both agree on `\t` and ``.

**Fix:** a custom `serde_json::ser::Formatter` (wrap `PrettyFormatter`,
override `write_string_fragment`/`write_char_escape`, or simplest:
post-process each string value) that escapes any char `c` with
`!(' '..='~').contains(&c)` as `\u{:04x}` using UTF-16 code units. Six lines.

### 2.3 Float formatting

CPython `json` emits floats with `float.__repr__`
(`floatstr` in encoder.py). `repr` is `PyOS_double_to_string(x, 'r', 0,
Py_DTSF_ADD_DOT_0)`: shortest round-trip digits from `_Py_dg_dtoa(mode 0)`,
then in `format_float_short`: `if (decpt <= -4 || decpt > 16) use_exp = 1;`
("convert to exponential format at 1e16"), integral values get `.0`, and the
exponent is printed with `"%+.02d"` (sign always, at least two digits)
(https://github.com/python/cpython/blob/3.14/Python/pystrtod.c). Observed:
`20.0`, `0.2`, `1788380253.4904058`, `1e+16`, `1e-05`, `1e+22`, `5e-324`,
`-0.0`.

serde_json 1.0.151 `write_f64` uses `zmij::Buffer::format_finite`
(`Cargo.toml`: `zmij = "1.0"`; ser.rs line 1720). zmij's f64 fixed range is
`FIXED_DEC_EXP = -5..=15` on the scientific exponent
(`~/.cargo/registry/src/*/zmij-1.0.23/src/lib.rs:320`), i.e. fixed for
`1e-5 <= |x| < 1e16`, and it writes exponents as `e+16` / `e-6` (sign always,
**no** zero padding). Observed: `20.0`, `0.2`, `1788380253.4904058` (same),
`1e+16` (same), `0.00001` (Python `1e-05`), `1e-6` (Python `1e-06`), `1e+22`
(same). NaN/inf serialize as `null` (Python: `NaN`/`Infinity`; irrelevant, the
engine never produces them).

**Digit choice is identical.** Over 300 000 random floats (wall-clock
magnitudes, durations, differences, random magnitudes, random bit patterns)
serde_json/zmij never chose different digits from CPython; all 4 490
mismatches were exponent-layout only (values below 1e-4). ryu 1.0.23 matches
CPython's digits too. Note that ryu's own layout differs as well (`1e16`,
`0.00001`; `ryu/src/pretty/mod.rs`: fixed iff `-5 < kk && kk <= 16`).

**Rust's `format!("{:?}")` is NOT safe.** Its thresholds coincide with
CPython's (`core/src/fmt/float.rs`: exponential iff
`(abs != 0.0 && abs < 1e-4) || abs >= 1e16`), but its shortest-digit
generator resolves exact-half ties by rounding up, whereas CPython's dtoa
(and ryu, zmij) round half to even. 133 of the 300 000 samples differed, e.g.
`1788380253.00390625` -> Python/ryu/zmij `1788380253.0039062`, `{:?}`
`1788380253.0039063`. Any `t_wall` that is an exact multiple of 1/256 s hits
this, so it would eventually show up in a real log.

**Fix:** implement `py_float_repr(f64) -> String` = ryu (or zmij) digits laid
out with CPython's rules (`decpt <= -4 || decpt > 16` -> `d.ddde±XX`, else
fixed with `.0` for integers). A 30-line function, validated at 0/300 000
mismatches against `repr()`. Install it via a custom `Formatter::write_f64`
so `to_writer_pretty` uses it. For the values this project writes (seconds
since epoch ~1.8e9; durations rounded to >= 0.001; `20.0`, `45.0`, `0.2`) the
zmij default already matches, but the custom function costs nothing and
removes the sub-1e-4 edge.

### 2.4 `round(x, n)`

`plan_s`/`solve_s` are `round(diff, 3)`, `break_s` `round(..., 1)`,
`mean_solve_s`/`best_solve_s` `round(..., 2)`. CPython's `float.__round__`
calls `double_round`, which is *correctly rounded*: `_Py_dg_dtoa(x, 3,
ndigits, ...)` (mode 3, round-half-even on the exact binary value) then
`_Py_dg_strtod` back (https://github.com/python/cpython/blob/3.14/Objects/floatobject.c).
The naive Rust `(x * 1000.0).round() / 1000.0` is not the same operation
(double rounding; e.g. Python `round(2.675, 2) == 2.67`).

**Fix:** `format!("{:.*}", n, x).parse::<f64>()`. Rust's fixed-precision
formatting is exact (Dragon/Grisu with exact fallback) and rounds half-even
on the exact value. Validated: 0 mismatches for n = 1, 2, 3 over the 300 000
samples against `round()`.

### 2.5 `null`, bools, ints, key order, int keys

- `None` -> `null`, `True/False` -> `true/false`, ints via `int.__repr__`;
  serde_json: `Option::None` -> `null`, `bool`, `i64` via itoa. Identical.
- Key order: CPython dicts preserve insertion order and `json` walks them in
  that order (`sort_keys=False`). serde_json's `Map` "By default ... is backed
  by a `BTreeMap`. Enable the `preserve_order` feature" for insertion order
  (`src/map.rs` doc; feature defined in
  https://github.com/serde-rs/json/blob/master/Cargo.toml as "Make
  serde_json::Map use a representation which maintains insertion order").
  Without it `"10"` would sort before `"2"` and `subject` after `session`.
  Verified: with `preserve_order`, `{"z":1,"a":2,"10":3,"2":4}` round-trips
  in insertion order. **Fix:** either `features = ["preserve_order"]`, or
  serialize typed structs (`#[derive(Serialize)]` emits fields in declaration
  order, no feature needed) and model `triggers` as an ordered
  `Vec<(u32, &str)>` serialized as a map with `serialize_map`, converting keys
  with `key.to_string()`. Struct-based is the more robust choice because the
  optional `break_s`/`ended` become `#[serde(skip_serializing_if =
  "Option::is_none")]` fields whose position is fixed by the struct.
- `float_roundtrip` is a **parsing** feature ("Use sufficient precision when
  parsing fixed precision floats from JSON", Cargo.toml) and affects only
  `de.rs`; it is irrelevant to output.
- `arbitrary_precision` is irrelevant.
- Trailing newline: neither writes one. Do not add `writeln!`.

---

## 3. CSV: `csv.DictWriter` (excel dialect) vs the `csv` crate

CPython `excel` dialect: `delimiter=','`, `quotechar='"'`, `doublequote=True`,
`lineterminator='\r\n'`, `quoting=QUOTE_MINIMAL`, `escapechar=None`.
`QUOTE_MINIMAL`: "only quote those fields which contain special characters
such as *delimiter*, *quotechar*, `'\r'`, `'\n'` or any of the characters in
*lineterminator*". `None` "is written as the empty string"; "All other
non-string data are stringified with `str()`"
(https://docs.python.org/3/library/csv.html). Observed (`csv.writer` on
`StringIO`):

```
subject,mean_solve_s,comment\r\n
1,,plain\r\n
1,,"has, comma"\r\n
1,,"has ""quote"""\r\n
1,,"has\nnewline"\r\n
1,,"has\rcr"\r\n
1,, leading space\r\n
1,,\r\n
""\r\n                      <- a record consisting of one empty field
1,2.84,,True,0.0\r\n        <- [1, 2.84, None, True, 0.0]
```

csv crate 1.4.0 (`WriterBuilder` docs, https://docs.rs/csv/1.4.0/csv/struct.WriterBuilder.html):

- `terminator`: "The default is `\n`" (`csv-core` `WriterBuilder::default`
  sets `term: Terminator::Any(b'\n')`, writer.rs line 24). "To use `\r\n`,
  use the special `Terminator::CRLF` value." **Divergence; fix:
  `.terminator(csv::Terminator::CRLF)`.**
- `quote_style`: default `QuoteStyle::Necessary`: "necessary when fields
  contain a quote, delimiter or record terminator. Quotes are also necessary
  when writing an empty record"
  (https://docs.rs/csv-core/latest/csv_core/enum.QuoteStyle.html). With
  `Terminator::CRLF` csv-core marks both `\r` and `\n` as requiring quotes
  (writer.rs 46-54). `double_quote` default true. Observed with CRLF: output
  byte-identical to the Python block above for every row, including
  `"has\rcr"`, ` leading space`, `1,,` and the lone `""`. **No divergence
  beyond the terminator.**
- `has_headers`: "This option has no effect when using other methods to write
  rows. That is, if you don't use `serialize`, then you must write your header
  row explicitly". **Fix:** use `write_record` and reproduce
  `if new: writeheader()` yourself: `let new = !path.exists();` open with
  `OpenOptions::new().append(true).create(true)`, wrap in
  `WriterBuilder::new().terminator(CRLF).from_writer(file)`, `write_record(header)`
  iff `new`, then the row, then `flush()`. (Do not use `serialize` with
  `has_headers(true)`: it would write the header on every process start.)
- Cell values are strings in Rust, so `str()` semantics must be reproduced
  by the caller: ints `to_string()`, bools `int(b)` -> `"0"`/`"1"` (the engine
  already casts), `None`/absent -> `""`, and **floats through the same
  `py_float_repr`** (`0.0`, `2.84`; Rust `Display` would print `0` and `20`).
- Header: field names exactly as in the Python row dicts, same order.

---

## 4. Timestamps

### 4.1 `isoformat()`

"`timespec='auto'`: Same as `'seconds'` if `microsecond` is 0, same as
`'microseconds'` otherwise"; no offset is appended for naive datetimes
(https://docs.python.org/3/library/datetime.html#datetime.datetime.isoformat).
Observed: `2026-09-02T22:17:33.490173`, `2026-09-02T22:17:33` (µs = 0),
`2026-09-02T22:17:33.490000` (µs = 490000). So the rule is *six digits or
none*, never trimmed zeros.

chrono 0.4.45 `NaiveDateTime`'s `Debug` is `%Y-%m-%dT%H:%M:%S%.f`, and `%.f`
"prints only as many digits as needed (0, 3, 6 or 9)"
(https://docs.rs/chrono/0.4.45/chrono/format/strftime/index.html). Observed:
`.490173` (ok), `` (ok), but `.490` for µs = 490000 (Python `.490000`).
**Divergence; fix:** truncate to microseconds and pick the format explicitly:

```rust
fn py_isoformat(t: NaiveDateTime) -> String {
    let us = t.nanosecond() / 1_000;           // CPython floors to µs
    if us == 0 { t.format("%Y-%m-%dT%H:%M:%S").to_string() }
    else { format!("{}.{:06}", t.format("%Y-%m-%dT%H:%M:%S"), us) }
}
```

`%Y%m%d_%H%M%S`, `%Y-%m-%d`, `%Y-%m-%d %H:%M` are byte-identical between
`strftime` and chrono `format` (verified). Use `chrono::Local::now().naive_local()`
for `datetime.now()`.

### 4.2 `time.time()`

CPython reads `clock_gettime(CLOCK_REALTIME)` into integer nanoseconds and
converts with `PyTime_AsSecondsDouble`: `if (ns % SEC_TO_NS == 0) d =
(double)(ns / SEC_TO_NS); else { d = (double)ns; d /= 1e9; }` — "Divide using
integers to avoid rounding issues on the integer part"
(https://github.com/python/cpython/blob/3.14/Python/pytime.c).
`time.get_clock_info("time")` reports resolution 1e-09.

Rust `Duration::as_secs_f64` is `(self.secs as f64) + (self.nanos as f64) /
1e9` (https://github.com/rust-lang/rust/blob/master/library/core/src/time.rs).
These are different roundings: over 2 000 000 random nanosecond timestamps in
the 2023-2030 range, **538 643 (26.9 %) differ in the last bit**. That would
print as a different 17th digit in `t_wall`. **Fix:**

```rust
fn py_time_time() -> f64 {
    let ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64;
    if ns % 1_000_000_000 == 0 { (ns / 1_000_000_000) as f64 } else { ns as f64 / 1e9 }
}
```

(`ns as f64` is round-to-nearest, same as C's `(double)` cast.) Timestamps
are normalized by `tests/test_compat.py`, so this only matters for "same
input bits -> same output bytes" replay tests; still, it is one line.

Note `int(started.timestamp())` for the auto seed: `timestamp()` on a naive
local datetime goes through `mktime`; in Rust use
`Local::now()` -> `.timestamp()` (i64) directly, which is the same integer.

---

## 5. Scramble parity: CPython `random.Random(int)` in Rust

### 5.1 What CPython does

- Seeding an int: "If *a* is an int, its absolute value is used directly"
  (https://docs.python.org/3/library/random.html#random.seed). In
  `Modules/_randommodule.c` `random_seed`: `n = abs(arg)`;
  `bits = _PyLong_NumBits(n)`; `keyused = bits == 0 ? 1 : (bits - 1) / 32 + 1`;
  the magnitude is written little-endian into `uint32_t key[keyused]`
  (`_PyLong_AsByteArray(..., little_endian=1, is_signed=0)`), and
  `init_by_array(self, key, keyused)` is called
  (https://github.com/python/cpython/blob/3.14/Modules/_randommodule.c).
  So `Random(42)` and `Random(-42)` are the same generator, `Random(0)` uses
  key `[0]`, `Random(2**32)` uses key `[0, 1]`.
- `init_by_array`/`init_genrand`/`genrand_uint32` are the reference
  mt19937ar.c (constants 19650218, 1664525, 1566083941, 1812433253,
  tempering 0x9d2c5680/0xefc60000).
- `getrandbits(k)`: `if (k <= 32) return genrand_uint32(self) >> (32 - k);`
  larger `k` fills 32-bit words little-endian, last word shifted.
- `choice(seq)` = `seq[self._randbelow(len(seq))]`;
  `_randbelow_with_getrandbits(n)`: `k = n.bit_length(); r = getrandbits(k);
  while r >= n: r = getrandbits(k); return r`
  (https://github.com/python/cpython/blob/3.14/Lib/random.py).
- Stability guarantee: "The generator's `random()` method will continue to
  produce the same sequence when the compatible seeder is given the same
  seed"; other methods "are subject to change across Python versions" — but
  `getrandbits`/`_randbelow`/`choice` have been unchanged since 3.2 and the
  fixture (`seed=42`) matches on 3.14.7 (docs, same page). Pin the algorithm
  in Rust and add the fixture scrambles as tests; a future CPython change
  would then be a deliberate re-fixture, not silent drift.

### 5.2 Crates

| Crate | Version | What it gives | Verdict |
|---|---|---|---|
| `mt19937` (RustPython) https://docs.rs/mt19937/3.3.0 | 3.3.0 | Line-by-line port of mt19937ar.c "with the goal of being compatible with CPython's `_random` module"; `MT19937::new_with_slice_seed(&[u32])` = `init_by_array`; `rand_core::Rng::next_u32` = `genrand_uint32`. No seeding-from-int, no `getrandbits`, no `_randbelow`. | **Use this**, plus ~25 lines of glue (below). |
| `pyrand` https://docs.rs/pyrand/0.2.0 | 0.2.0 | `PyMt19937::py_seed(u64/&str/&[u8]/&[u32])`, `getrandbits(usize) -> BigUint`, `randrange_from_zero(&BigUint)` (= `_randbelow_with_getrandbits`), `randrange`, `shuffle`. Int seeding strips trailing zero words (matches `keyused`). **But**: `py_seed(0u64)` strips to an empty key and panics (`index out of bounds`, lib.rs:69) — CPython uses `[0]`; `choices()`/`choose()` use `genrand_res53 * n` in **f32**, which is neither `random.choice` nor `random.choices`; `getrandbits` returns `BigUint` (pulls in `num`). | Correct for `getrandbits`/`randrange_from_zero` on non-zero seeds (verified identical to CPython for seeds 42, 1788380253, 2^32, 2^40+5), but the seed-0 panic and the wrong `choice` make it a poor fit. |
| `rand_mt` | — | MT19937/MT19937-64 for `rand`; seeds via `init_genrand` from a u32/u64 or `from_seed` bytes, not CPython's `init_by_array`-of-int path; no `getrandbits`. | Not directly usable. |
| `python-rs-random` / others | — | No crate found on crates.io that ships `Random(int_seed).choice` as a whole. | — |

### 5.3 Verified port

Glue on top of `mt19937 = "3"` + `rand_core = "0.10"`:

```rust
struct PyRandom(mt19937::MT19937);
impl PyRandom {
    fn new(seed: i64) -> Self {                 // random.Random(int)
        let mut n = seed.unsigned_abs();
        let mut key = Vec::new();
        loop { key.push((n & 0xffff_ffff) as u32); n >>= 32; if n == 0 { break } }
        PyRandom(mt19937::MT19937::new_with_slice_seed(&key))
    }
    fn getrandbits(&mut self, k: u32) -> u32 {  // k in 1..=32
        use rand_core::Rng; self.0.next_u32() >> (32 - k)
    }
    fn randbelow(&mut self, n: u32) -> u32 {    // _randbelow_with_getrandbits
        let k = 32 - n.leading_zeros();
        let mut r = self.getrandbits(k);
        while r >= n { r = self.getrandbits(k) }
        r
    }
    fn choice<'a, T>(&mut self, s: &'a [T]) -> &'a T { &s[self.randbelow(s.len() as u32) as usize] }
}
```

Results, Rust vs CPython 3.14.7:

- First three `getrandbits(32)` for seeds 42, -42, 0, 1788380253, 2^32,
  2^40+5: identical in all six cases (e.g. seed 42 ->
  `[2746317213, 478163327, 107420369]`; seed 0 ->
  `[3626764237, 1654615998, 3255389356]`).
- `_randbelow(6)` x10 for seed 42: `[5, 0, 0, 5, 2, 1, 1, 1, 5, 0]` both.
- Full `generate(20, seed)` port: seed 42 ->
  `B U2 L D B F R U D F2 U2 D2 B2 F' D' F' U B' L' D` (= fixture trial 1),
  seed 1788380253 -> `L R2 D' U L R2 B R' D L B' U D' B2 D2 F' B D R B'`,
  seed 0 -> `R' U' F' R' L2 D2 L U2 L2 B2 D' U2 B' R2 U' R' F2 D2 R' F'`,
  all identical to `scripts/scramble.py`.

Seeds are `int(time.time())` (~31 bits) or user ints, so `i64` covers them;
if arbitrary Python ints must be accepted, extend `new` to take a big-int
magnitude and emit its 32-bit little-endian limbs (same loop). `_randbelow`
here is only ever called with `n = 6` or `3`, so the `k <= 32` fast path is
the only one needed. **Exact parity is cheap: one small crate and ~25 lines.**

---

## 6. Divergence table

| # | Item | Python behaviour | Rust default | Fix |
|---|---|---|---|---|
| 1 | Pretty-print layout | `indent=2`, separators `(',', ': ')`, `[]`/`{}` for empties, no trailing newline | `to_writer_pretty`: 2-space indent, `,\n`, `: `, `[]`/`{}`, no trailing newline | none needed |
| 2 | Non-ASCII / DEL in strings | `ensure_ascii=True`: `é`, surrogate pairs, `` | raw UTF-8, raw `0x7f` | custom `Formatter` (or pre-escape strings) mapping every char outside `0x20..0x7E` to `\uXXXX` |
| 3 | Float digits (shortest, ties) | dtoa mode 0, ties half-even (`…0039062`) | serde_json (zmij) and ryu: same digits; `format!("{:?}")`: ties up (`…0039063`) | use ryu/zmij digits, never `{:?}`/`Display` |
| 4 | Float layout | exponent iff `decpt <= -4 \|\| decpt > 16`; `e+16`, `e-05` | zmij/ryu: fixed down to 1e-5 (`0.00001`), exponent `e-6` (unpadded); `Display`: `20` for 20.0 | `py_float_repr()` (ryu digits + CPython layout), installed via `Formatter::write_f64`; also use it for CSV cells |
| 5 | `round(x, n)` | correctly rounded, half-even on exact value | no equivalent; `(x*1e3).round()/1e3` double-rounds | `format!("{:.*}", n, x).parse::<f64>()` (0/300k mismatches) |
| 6 | Key order | dict insertion order; `triggers` int keys -> `"1","2","10",…` in that order | `serde_json::Map` = BTreeMap (sorted: `"10"` before `"2"`) | `preserve_order` feature, or `#[derive(Serialize)]` structs + ordered `Vec` for `triggers` with `to_string()` keys |
| 7 | `null`/bools/ints/optional fields | `None`->`null`; `break_s` absent on last trial; `ended` appended last | same tokens | `Option` + `skip_serializing_if` at the correct struct position |
| 8 | CSV line ending | `\r\n` (excel dialect) | `\n` (`Terminator::Any(b'\n')`) | `.terminator(Terminator::CRLF)` |
| 9 | CSV quoting | QUOTE_MINIMAL: quote iff `,` `"` `\r` `\n`; `""` doubled; lone empty field -> `""` | `QuoteStyle::Necessary` + CRLF: identical bytes (verified) | none needed |
| 10 | CSV header on append | `writeheader()` only when the file did not exist | `has_headers` only applies to `serialize`, and would fire per writer | `write_record(header)` iff `!path.exists()` before opening in append mode |
| 11 | CSV cell stringification | `str()`: `0.0`, `2.84`, `1`/`0`, `None`->`` | caller supplies strings | ints `to_string()`, bools as `0/1`, floats via `py_float_repr`, missing -> `""` |
| 12 | `isoformat()` | 6-digit µs, or none iff µs == 0 | chrono `%.f`: 0/3/6/9 digits (`.490` for 490000 µs) | explicit `%Y-%m-%dT%H:%M:%S` + `.{:06}` when µs != 0 |
| 13 | `strftime` stamps | `%Y%m%d_%H%M%S`, `%Y-%m-%d`, `%Y-%m-%d %H:%M` | chrono `format` identical | none needed |
| 14 | `time.time()` | integer ns; `ns/1e9` as one double division (exact-second special case) | `as_secs_f64` = `secs + nanos/1e9`: differs in last bit for ~27 % of instants | `py_time_time()` doing the CPython division |
| 15 | Scramble RNG | MT19937 `init_by_array` over abs(seed) 32-bit LE limbs (min 1 limb); `choice` via `_randbelow_with_getrandbits` | no crate does the whole path; `pyrand` panics on seed 0 and has a wrong `choice` | `mt19937 = "3"` + 25-line `PyRandom` (section 5.3); fixture scrambles as tests |

---

## 7. Recommendation

1. **Serialize the session with typed structs**, fields declared in the Python
   insertion order (`Session`, `Params`, `Stream`, `Marker`, `Trial`), with
   `Option<f64> break_s` and `Option<String> ended` under
   `#[serde(skip_serializing_if = "Option::is_none")]`. Represent `triggers`
   as an ordered list serialized through `serialize_map` with `code.to_string()`
   keys. This makes `preserve_order` unnecessary, but enabling it is harmless
   if `serde_json::Value` is used anywhere.
2. **Write the JSON with a custom `Formatter`** wrapping `PrettyFormatter`
   that (a) formats `f64` with `py_float_repr` (ryu digits, CPython layout)
   and (b) escapes everything outside printable ASCII as `\uXXXX`. Use
   `to_writer_pretty` semantics — no trailing newline.
3. **Reproduce `round()`** with `format!("{:.*}", n, x).parse()`; never
   multiply-round-divide.
4. **CSV:** `csv::WriterBuilder::new().terminator(Terminator::CRLF)` over a
   file opened `append(true).create(true)`; write the header with
   `write_record` only when the file did not exist; convert every cell
   yourself (`py_float_repr` for floats, `0/1` for bools, `""` for None).
5. **Timestamps:** `chrono::Local::now().naive_local()`; `py_isoformat`
   (six digits or none); chrono `format` for the three `strftime` patterns;
   `py_time_time()` for `t_wall`.
6. **Scrambles:** depend on `mt19937 = "3"` (+ `rand_core`) and port
   `random_seed`/`getrandbits`/`_randbelow_with_getrandbits`/`choice` as in
   section 5.3; do not use `pyrand`'s `choose`. Add tests asserting the three
   seeds above and the fixture scrambles byte-for-byte.
7. **Golden tests:** port `tests/test_compat.py` and additionally add a
   *deterministic* golden test (fixed clock, fixed seed) that compares the
   Rust output bytes to bytes produced by the Python code with the same fixed
   inputs — the timestamp normalization in the current test hides items 3, 4,
   5 and 14, which are exactly the ones the crate defaults get wrong.

Sources not linked inline: crate sources inspected in
`~/.cargo/registry/src/index.crates.io-*/` for serde_json-1.0.151, zmij-1.0.23,
csv-core-0.1.13, csv-1.4.0, pyrand-0.2.0, mt19937-3.3.0; repository files
`app/server/store.py`, `app/server/engine.py`, `scripts/scramble.py`,
`scripts/triggers.py`, `tests/test_compat.py`,
`tests/fixtures/pre_refactor_log.json`, `tests/fixtures/pre_refactor_solves.csv`,
`tests/fixtures/pre_refactor_sessions.csv`, `data/sessions.csv`.
