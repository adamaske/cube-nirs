# LSL marker outlet from Rust

Research for [issue #3](https://github.com/adamaske/cube-nirs/issues/3) (part of #2, blocks #15).
Question: how to push int32 LSL markers from Rust on the Windows 11 acquisition
PC with the same guarantees as today's `pylsl` code in `app/server/lsl_out.py`.

Investigated 2026-09-13 against primary sources only: crates.io metadata,
the crate source as cached in `~/.cargo/registry/src/*/lsl-0.1.1` and
`lsl-sys-0.1.1` (byte-identical to what a build links), the
`labstreaminglayer/liblsl-rust` and `sccn/liblsl` repositories, the LSL
documentation source in `sccn/labstreaminglayer`, Tauri's config schema,
Microsoft's MSVC docs, the Cargo book, and the local reference project
`~/dev/nirwizard`.

Short version: **NIRwizard already does exactly this** (`lsl` crate 0.1.1,
statically linked liblsl built by CMake at compile time, `!Send` outlet
owned by the session thread via a `Send` factory closure). Copy it. The
details below verify each part of that approach and record the caveats.

---

## 1. Crate choice

### Candidates

| Option | State |
|---|---|
| `lsl` (safe wrapper) | crates.io latest **0.1.1**, released 2020-10-26; only two versions ever (0.1.0 on 2020-10-23). MIT. Depends on `lsl-sys = "0.1.1"`. [crates.io API](https://crates.io/api/v1/crates/lsl) |
| `lsl-sys` (raw FFI + vendored liblsl) | crates.io latest **0.1.1**, 2020-10-26. `links = "lsl"`, build-dependency `cmake = "0.1.44"`. [crates.io API](https://crates.io/api/v1/crates/lsl-sys), `~/.cargo/registry/src/*/lsl-sys-0.1.1/Cargo.toml` |
| Hand-rolled FFI against a prebuilt `lsl.dll` | Nothing to inherit; would need our own `bindgen` output plus DLL bundling. Not pursued: the `-sys` crate already ships bindings and the static build removes the DLL question entirely. |

### Maintenance state of `labstreaminglayer/liblsl-rust`

- Last push **2024-03-01**, 13 open issues, not archived, 20 stars
  ([GitHub API](https://api.github.com/repos/labstreaminglayer/liblsl-rust)).
- The last three commits: 2023-05-25 "Clarified README.md", 2023-11-23
  "Update lsl-sys to use liblsl v1.16.2" (tufteddeer), 2024-03-01 merge of
  that PR (#2) ([commits](https://github.com/labstreaminglayer/liblsl-rust/commits/main)).
- **That liblsl bump was never released to crates.io.** `main`'s
  `Cargo.toml` and `lsl-sys/Cargo.toml` still say `version = "0.1.1"`, and
  `lsl-sys/CHANGELOG.md` on `main` ends at 0.1.1
  ([raw Cargo.toml](https://raw.githubusercontent.com/labstreaminglayer/liblsl-rust/main/Cargo.toml),
  [raw CHANGELOG](https://raw.githubusercontent.com/labstreaminglayer/liblsl-rust/main/lsl-sys/CHANGELOG.md)).
- Open issues worth knowing: #16 "Rc<lsl::StreamInfoHandle> cannot be Send"
  (2026-01-30, no maintainer reply), #15 build failure in GitHub Actions
  (Boost 1.78 `PTHREAD_STACK_MIN` on Ubuntu), #14 docs.rs shows no API docs
  for 0.1.1, #5 Apple clang 15 errors, #4 `lib` vs `lib64` link-search path on
  Fedora, #3 "Does not compile on linux"
  ([issues](https://github.com/labstreaminglayer/liblsl-rust/issues?q=is%3Aissue)).
  None of the reported build breakages is on MSVC.

### Which liblsl you actually get

| Source | liblsl | Bundled Boost | Protocol / library version |
|---|---|---|---|
| crates.io `lsl-sys 0.1.1` (what `lsl = "0.1"` resolves to) | **1.13.1** (`liblsl/CMakeLists.txt` line 3: `VERSION 1.13.1`) | 1.69 (`lslboost/boost/version.hpp`: `BOOST_VERSION 106900`) | `LSL_PROTOCOL_VERSION = 110`, `LSL_LIBRARY_VERSION = 113` (`liblsl/src/common.h` lines 42, 45) |
| `liblsl-rust` `main` (git dependency) | **1.16.2**: submodule at `6ca188c266c2…`, which is the commit tag `v1.16.2` points to ([tag ref](https://api.github.com/repos/sccn/liblsl/git/refs/tags/v1.16.2) → [tag object](https://api.github.com/repos/sccn/liblsl/git/tags/800036ed18fe8e347c14dc949a200ce03a79d578)) | 1.78 (`v1.16.2/lslboost/boost/version.hpp`: `BOOST_VERSION 107800`) | `cmake_minimum_required 3.12`, `CMAKE_CXX_STANDARD 14` ([v1.16.2 CMakeLists](https://raw.githubusercontent.com/sccn/liblsl/v1.16.2/CMakeLists.txt)) |
| Today's Python (`requirements.txt`: `pylsl>=1.16`) | whatever pylsl bundles (>= 1.16) | – | liblsl master is `LSL_PROTOCOL_VERSION = 110`, `LSL_LIBRARY_VERSION = 117` ([common.h](https://raw.githubusercontent.com/sccn/liblsl/master/src/common.h)) |

Protocol compatibility across those versions is guaranteed by liblsl's own
rule: "Clients with different minor versions are protocol-compatible while
clients with different major versions will refuse to work together"
([include/lsl/common.h](https://raw.githubusercontent.com/sccn/liblsl/master/include/lsl/common.h)).
Both 1.13.1 and 1.17.7 are protocol 110, so a 1.13.1 outlet in our exe talks
to Aurora / LabRecorder built on any 1.x liblsl.

A git dependency on `main` is *technically* consumable: the Cargo book says
Cargo "traverses the file tree to find the `Cargo.toml` file for the
requested crate anywhere inside the git repository" and "automatically
fetches its submodules recursively"
([Cargo book](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html)),
and `main` declares `lsl-sys = { version = "0.1.1", path = "lsl-sys" }`. But
it carries an unreleased Boost 1.78 tree that already fails on Linux CI
(issue #15), the crate version numbers do not change, and nobody has built
it on MSVC in the open. Not recommended for a lab tool that must build on
one Windows box reliably.

### NIRwizard's choice (the reference)

`~/dev/nirwizard/src-tauri/Cargo.toml`:

```toml
# Real-time streaming — Lab Streaming Layer (liblsl) Rust bindings. Statically
# links liblsl (built from source via CMake at compile time — no DLL to bundle).
# Feature-gated so minimal builds can opt out of the CMake build dependency.
lsl = { version = "0.1", optional = true }
…
[features]
default = ["streaming"]
streaming = ["dep:lsl"]
```

`Cargo.lock` there pins `lsl 0.1.1` and `lsl-sys 0.1.1` from crates.io. The
same file names Windows as the "main target" (the `keyring` comment), and
`streaming` is in `default`, so NIRwizard's Windows release builds link this
exact crate.

---

## 2. How liblsl gets built (Windows / MSVC)

### What `lsl-sys`' build script does

`~/.cargo/registry/src/*/lsl-sys-0.1.1/build.rs` (identical to
[`main`'s build.rs](https://raw.githubusercontent.com/labstreaminglayer/liblsl-rust/main/lsl-sys/build.rs)
except for the library name, see below):

- `cmake::Config::new("liblsl")` with `LSL_NO_FANCY_LIBNAME=ON` and
  `LSL_BUILD_STATIC=ON`, then `cfg.build()` — liblsl is compiled from the
  vendored source tree inside the crate at `cargo build` time.
- On an `msvc` target it additionally defines `WIN32=1`, `_WINDOWS=1` and
  overrides `CMAKE_C_FLAGS`, `CMAKE_CXX_FLAGS` and their `_DEBUG`/`_RELEASE`
  variants with `" /nologo /EHsc /MD /GR"` (comment in the file: "/MD links
  in the msvcrt as a DLL instead of statically").
- Emits `cargo:rustc-link-search=native=<out>/lib` and
  `cargo:rustc-link-lib=static=<libname>`. The crates.io 0.1.1 build script
  links `lsl-static`; `main`'s links `lsl` (the only diff between the two).
- On Windows also emits `cargo:rustc-link-lib=dylib=bcrypt` (comment: a
  shortcoming of that liblsl's CMake file); on Linux `dylib=stdc++`; else
  `dylib=c++`.
- There is a `TODO: find out if liblsl already present on system and usable`;
  it is not implemented — **there is no path that links a prebuilt liblsl DLL.**

### Build-time requirements on the Windows build machine

- **CMake ≥ 3.12** (`liblsl/CMakeLists.txt`: `cmake_minimum_required (VERSION 3.12)`;
  the crate README says "CMake 3.12 or higher" and, for Windows,
  "Microsoft Visual Studio 2019 (or possibly older versions)"; tested
  targets include `x86_64-pc-windows-msvc`
  ([README](https://raw.githubusercontent.com/labstreaminglayer/liblsl-rust/main/README.md)).
- The `cmake` crate finds the executable via a `CMAKE` env var (also
  target-suffixed forms such as `CMAKE_x86_64_pc_windows_msvc`), otherwise
  falls back to `cmake` on `PATH` (`cmake_executable()` in
  [cmake-rs src/lib.rs](https://raw.githubusercontent.com/rust-lang/cmake-rs/master/src/lib.rs)).
- Generator: `CMAKE_GENERATOR` env if set, else guessed from the target; on
  MSVC it picks a Visual Studio generator from
  `cc::windows_registry::find_vs_version()` ("Visual Studio 17 2022",
  "…16 2019", …) and **panics if no Visual Studio is found** (same file,
  `visual_studio_generator`). So the MSVC toolchain + MSBuild must be
  installed, which Tauri already requires: its Windows prerequisites are the
  Visual Studio Build Tools with "Desktop development with C++", the MSVC Rust
  toolchain and WebView2 — and **do not mention CMake**
  ([Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)).
  CMake is the one extra install over a plain Tauri setup.
- The GCC/glibc workarounds in NIRwizard are **Linux-only** and irrelevant on
  MSVC. `~/dev/nirwizard/src-tauri/.cargo/config.toml` scopes them as
  `CXXFLAGS_x86_64_unknown_linux_gnu = "-std=gnu++14 -DPTHREAD_STACK_MIN=16384 -fpermissive -Wno-template-body"`
  with the comment "Target-scoped on purpose: these are GCC/glibc-only
  spellings and would break the MSVC build." (`~/dev/nirwizard/.cargo/config.toml`
  is the older, machine-local copy of the same idea — `.gitignore`
  line 55 ignores `/.cargo/`.) On MSVC the build script defines
  `CMAKE_CXX_FLAGS` itself, as quoted above.
- NIRwizard's CI (`~/dev/nirwizard/.github/workflows/ci.yml`) installs
  `cmake` and `build-essential` on `ubuntu-latest`; there is no Windows CI
  job, so the Windows build is exercised only on the developer machine.

### CRT: `/MD` must stay `/MD`

Rust's MSVC targets link the C runtime dynamically by default ("Typically
targets are linked dynamically by default", with the static exceptions being
musl targets), switchable with `-C target-feature=+crt-static`, and the
reference warns that mixed C++ "must be compiled with compatible runtime
flags (`/MT` for static, `/MD` for dynamic)"
([Rust reference, Linkage](https://doc.rust-lang.org/reference/linkage.html)).
Microsoft: "All modules passed to a given invocation of the linker must have
been compiled with the same runtime library compiler option (/MD, /MT, /LD)"
([/MD, /MT, /LD](https://learn.microsoft.com/en-us/cpp/build/reference/md-mt-ld-use-run-time-library)).
Since `lsl-sys` hard-codes `/MD`, **do not enable `crt-static`** for the app.

---

## 3. Runtime requirements on the acquisition PC

- **No `lsl.dll`.** liblsl is inside the exe (static link, section 2).
  NIRwizard's `tauri.windows.conf.json` bundles only the three `hdf5*.dll`
  and nothing for LSL, and its `tauri.conf.json` `bundle.resources` lists
  no LSL files. No Tauri `resources` or `externalBin`/sidecar entry is needed.
- **Visual C++ runtime DLLs.** `/MD` means the exe imports the DLL C runtime
  ("The linker uses the MSVCRT.lib import library", Microsoft doc above), and
  liblsl's C++ pulls in the C++ standard library DLL as well. Microsoft's
  guidance is to install the Visual C++ Redistributable "as a prerequisite on
  the target system before you install your application"
  ([Redistribute Visual C++ files](https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files)).
  A plain Rust Tauri exe already needs the dynamic CRT, so this is not a new
  class of dependency, only one more DLL family from the same redistributable.
  **Tauri has no built-in VC-redist option**: the live config schema's
  `WindowsConfig` properties are exactly `digestAlgorithm, certificateThumbprint,
  timestampUrl, tsp, webviewInstallMode, allowDowngrades, minimumWebview2Version,
  wix, nsis, signCommand` ([schema.tauri.app/config/2](https://schema.tauri.app/config/2),
  grepped for "VCRuntime"/"vcredist": no hits). If the install-day checklist
  finds the runtime missing, `NsisConfig.installerHooks` (present in the same
  schema) is the hook point for running `vc_redist.x64.exe /install /passive /norestart`
  (the invocation is from the Microsoft page above).
- **`bcrypt.dll`** is linked dynamically by the build script; it is a Windows
  system component, nothing to ship.
- **Network / firewall.** With default settings LSL needs "UDP broadcasts to
  port 16571 and/or UDP multicast to port 16571" (groups 224.0.0.1,
  224.0.0.183, 239.255.172.215 and the FF02/FF05/FF08/FF0E IPv6 groups) and
  "TCP and UDP connections to the ports 16572-16604"
  ([network-connectivity.rst](https://raw.githubusercontent.com/sccn/labstreaminglayer/master/docs/info/network-connectivity.rst)).
  Aurora and the marker app run on the same PC, so the Windows firewall
  question is the same one the Python app already answers today.
- **No config file required.** liblsl reads, in this precedence, the file
  named by `LSLAPICFG`, then `$PWD/lsl_api.cfg`, then
  `%HOMEPATH%\lsl_api\lsl_api.cfg`, then `C:\etc\lsl_api\lsl_api.cfg`, else
  built-in defaults (`MulticastPort = 16571`, `BasePort = 16572`,
  `PortRange = 32`, `ResolveScope = site`)
  ([lslapicfg.rst](https://raw.githubusercontent.com/sccn/labstreaminglayer/master/docs/info/lslapicfg.rst),
  [api_config.cpp](https://raw.githubusercontent.com/sccn/liblsl/master/src/api_config.cpp)).
  The `$PWD/lsl_api.cfg` slot is how a per-app override could be shipped next
  to the exe if a lab ever needs one.

---

## 4. Exact API (crate `lsl` 0.1.1, `src/lib.rs`)

Line numbers refer to `~/.cargo/registry/src/*/lsl-0.1.1/src/lib.rs`.
docs.rs shows nothing for this crate (issue #14), so the source is the doc.

### Constants and types

- `pub const IRREGULAR_RATE: f64 = 0.0;` (line 42) — the `nominal_srate=0`
  of the Python code.
- `pub enum ChannelFormat { Float32 = 1, Double64 = 2, String = 3, Int32 = 4, … }` (line 88).
- `pub enum Error { BadArgument, Timeout, StreamLost, ResourceCreation, Internal, Unknown }`
  (line 63), `Copy + Debug`, **no message payload**.
- `type Result<T> = std::result::Result<T, Error>` (crate-private alias).

### `StreamInfo::new` (line 249)

```rust
pub fn new(stream_name: &str, stream_type: &str, channel_count: u32,
           nominal_srate: f64, channel_format: ChannelFormat, source_id: &str)
    -> Result<StreamInfo>
```

Returns `Err(BadArgument)` for an empty name, negative rate or
`channel_count >= 0x80000000`; embedded NUL bytes convert to `BadArgument`
(the `CString::new(..)?` lines); a NULL handle from `lsl_create_streaminfo`
gives `Err(ResourceCreation)`. `StreamInfo` wraps `Rc<StreamInfoHandle>`
(the `Rc` from issue #16), so it is `!Send` too.

Python equivalent: `StreamInfo(name=name, type=stype, channel_count=1,
nominal_srate=0, channel_format="int32", source_id=source_id)`
(`app/server/lsl_out.py` lines 16-18). Rust:

```rust
let info = StreamInfo::new("Trigger", "Markers", 1, lsl::IRREGULAR_RATE,
                           ChannelFormat::Int32, "cube-nirs")?;
```

(NIRwizard: `outlet.rs` lines 35-43, identical shape.)

### `StreamOutlet::new` (line 580)

```rust
pub fn new(info: &StreamInfo, chunk_size: i32, max_buffered: i32) -> Result<StreamOutlet>
```

Doc on the arguments (lines 572-578): `chunk_size` "If specified as 0, each
push operation yields one chunk"; `max_buffered` "in seconds if there is a
nominal sampling rate, otherwise x100 in samples … A good default is 360".
Negative values → `BadArgument`; NULL from `lsl_create_outlet` →
`Err(ResourceCreation)` (lines 590-594).

pylsl's defaults are `chunk_size: int = 0, max_buffered: int = 360`
([pylsl outlet.py](https://raw.githubusercontent.com/labstreaminglayer/pylsl/main/src/pylsl/outlet.py)),
so today's `StreamOutlet(info)` ≡ `StreamOutlet::new(&info, 0, 360)`.
NIRwizard: `const MAX_BUFFERED: i32 = 360;` and `StreamOutlet::new(&info, 0, MAX_BUFFERED)`
(`outlet.rs` lines 20, 44).

`impl Drop for StreamOutlet` calls `lsl_destroy_outlet` (line 945); liblsl:
"The outlet will no longer be discoverable after destruction and all
connected inlets will stop delivering data"
([outlet.h](https://raw.githubusercontent.com/sccn/liblsl/master/include/lsl/outlet.h)).

### Pushing one `i32`

Two traits (lines 733 and 798):

```rust
pub trait Pushable<T>   { fn push_sample(&self, data: &T) -> Result<()>; … }
pub trait ExPushable<T> { fn push_sample_ex(&self, data: &T, timestamp: f64, pushthrough: bool) -> Result<()>; … }
impl ExPushable<Vec<i32>> for StreamOutlet   // line 915 → lsl_push_sample_itp
```

`push_sample` is the `timestamp = 0.0, pushthrough = true` shorthand; the
doc for `timestamp` says "if passed as 0.0, the current time is used" and
for `pushthrough` "Typically this would be `true`" (lines 805-812).
Data is a `&Vec<i32>` (not a slice); a wrong length **panics**
("these functions will trigger an assertion and panic", line 795;
`assert_len` in `safe_push_numeric`, line 679). Return codes map through
`errcode_to_result` (line 2237): negative liblsl codes → `Timeout`,
`BadArgument`, `StreamLost`, `Internal`, else `Unknown`.

pylsl's `push_sample(self, x, timestamp: float = 0.0, pushthrough: bool = True)`
dispatches through `fmt2push_sample[self.channel_format]` to the same
`lsl_push_sample_itp` for int32 ([outlet.py](https://raw.githubusercontent.com/labstreaminglayer/pylsl/main/src/pylsl/outlet.py)).

Other outlet methods used by NIRwizard: `have_consumers(&self) -> bool`
(line 610) and `wait_for_consumers(&self, timeout: f64) -> bool` (line 622).
Note `lsl_have_consumers` returns `1` on an internal exception
([lsl_outlet_c.cpp](https://raw.githubusercontent.com/sccn/liblsl/master/src/lsl_outlet_c.cpp)),
so it can only ever say "some" or "none" — NIRwizard's `consumers()`
returns `Some(1)`/`Some(0)` for that reason (`outlet.rs` lines 76-80).

### `local_clock`

`pub fn local_clock() -> f64 { unsafe { lsl_local_clock() } }` (line 185).
liblsl implements it as `std::chrono::steady_clock::now().time_since_epoch()`
in nanoseconds, divided as integers to keep precision
([v1.16.2 common.cpp](https://raw.githubusercontent.com/sccn/liblsl/v1.16.2/src/common.cpp) lines 19-38).
The FAQ: "The starting point is platform-dependent -- it may be close to
UNIX time, or the last reboot -- and LSL timestamps cannot be transformed
naively to wall clock time without special effort"
([faqs.rst](https://raw.githubusercontent.com/sccn/labstreaminglayer/master/docs/info/faqs.rst)).
This is why the Python code records **both** `t_wall = time.time()` and
`t_lsl = local_clock()`.

Also available (lines 148-168): `protocol_version()`, `library_version()`,
`library_info()` — handy for one log line at startup ("liblsl 113, protocol 110").

---

## 5. Failure modes at outlet creation

In the linked liblsl 1.13.1, `lsl_create_outlet` wraps `new stream_outlet_impl(...)`
in `try { … } catch (std::exception &e) { std::cerr << "Unexpected error during
construction of stream outlet: " << e.what(); return NULL; }`
(`lsl-sys-0.1.1/liblsl/src/lsl_outlet_c.cpp` lines 11-20). The Rust wrapper
turns NULL into `Err(Error::ResourceCreation)`; **the message goes to
stderr only** — the 0.1.1 bindings do not expose `lsl_last_error`
(`lsl-sys-0.1.1/src/generated.rs` has `lsl_library_info` / `lsl_library_version`
but no `lsl_last_error`; it appeared in liblsl later, stored via
`LSL_STORE_EXCEPTION_IN` in [v1.16.2 lsl_c_api_helpers.hpp](https://raw.githubusercontent.com/sccn/liblsl/v1.16.2/src/lsl_c_api_helpers.hpp)).

What the constructor can throw (`stream_outlet_impl.cpp` lines 20-40 in the
vendored 1.13.1 tree): it tries `instantiate_stack(tcp::v4(), udp::v4())` and
the IPv6 equivalent, each in its own `try` that only logs
"Could not instantiate IPv4 stack: …" to stderr, and then
`throw std::runtime_error("Neither the IPv4 nor the IPv6 stack could be instantiated.")`
if both failed. Each stack binds a socket to a free port in
`BasePort..BasePort+PortRange` on the wildcard address
(`udp_server.cpp`: `bind_port_in_range`, `udp::endpoint(udp::v4(), port)`),
so it does not depend on a particular NIC. liblsl master goes further: when
no local interface is detected it "adds dummy interface with default
settings" and continues ([api_config.cpp](https://raw.githubusercontent.com/sccn/liblsl/master/src/api_config.cpp)).
Realistic causes of `ResourceCreation` are therefore the whole port range
being occupied, a firewall/socket-policy refusal, or OS resource exhaustion —
the crate's own doc for the variant says "usually due to OS resource
exhaustion (e.g., out of memory, thread handles, sockets, or the like)"
(line 74). Whether a Windows 11 box with every adapter disabled still
creates an outlet was **not** verified here; it belongs on the install-day
checklist (issue #2, "Acquisition-PC install day").

How to surface it: same policy as today. `app/server/main.py`
`default_session_factory` docstring: "Raises if the LSL outlet cannot be
created (running unmarked silently is the worst failure mode)";
`scripts/run_session.py` lines 124-128 print "Refusing to run unmarked. Use
--no-lsl for an explicit dry run." and exit 1; the GUI spec
(`docs/superpowers/specs/2026-09-02-session-gui-design.md` line 204): "LSL
outlet creation failure → session refuses to arm; error shown in …".
NIRwizard's `LslOutlet::open` returns
`Err(format!("outlet '{}': cannot open the stream: {e:?}", …))`
(`outlet.rs` line 45) and the driver records the refusal per outlet
(`driver.rs` line 74: `OpenedSink = (OutletSpec, Result<Box<dyn MarkerSink>, String>)`).
For cube-nirs, with one mandatory outlet, the `conductor_start`-style command
should return the error and not spawn the session. Since the enum carries no
text, add the operator-facing hint ourselves ("liblsl could not open a
socket in ports 16572-16604 — check firewall / other LSL apps") and tell the
operator to look at the console for liblsl's stderr line.

---

## 6. Push latency and blocking

- `lsl_push_sample_itp` → `push_sample_noexcept` → `enqueue`, which is a
  `try { enqueue(…); return lsl_no_error; }` with `range_error`/`invalid_argument`
  → `lsl_argument_error` and anything else → `lsl_internal_error`
  (1.13.1 `stream_outlet_impl.h` lines 80-95; same in
  [master](https://raw.githubusercontent.com/sccn/liblsl/master/src/stream_outlet_impl.h)).
- `enqueue`/`push_numeric_raw` allocates a sample from the factory (stamped
  with `lsl_clock()` if `timestamp == 0.0`), copies the data in and calls
  `send_buffer_->push_sample(smp)` (1.13.1 `stream_outlet_impl.h` lines 104-110).
- `send_buffer::push_sample` takes `std::lock_guard<std::mutex>` on the
  consumer list and pushes to every `consumer_queue`
  ([send_buffer.cpp](https://raw.githubusercontent.com/sccn/liblsl/master/src/send_buffer.cpp)).
- `consumer_queue::push_sample` **never blocks**: 1.13.1 does
  `while (!buffer_.push(sample)) { buffer_.pop(dummy); }` — "Beyond that, the
  oldest samples are dropped" (`consumer_queue.cpp` lines 12-40 in the vendored
  tree); master's header says the same ("Erases the oldest samples if max
  capacity is exceeded. Implemented as a ring buffer (wait-free"
  ([consumer_queue.h](https://raw.githubusercontent.com/sccn/liblsl/master/src/consumer_queue.h))).
- The actual TCP send happens on the outlet's own IO threads started in the
  constructor ("and start the IO threads to handle them",
  `stream_outlet_impl.cpp` line 50). So the push call is one allocation, one
  copy and a briefly held mutex; the FAQ puts end-to-end latency "typically
  under 0.1 milliseconds on a local machine"
  ([faqs.rst](https://raw.githubusercontent.com/sccn/labstreaminglayer/master/docs/info/faqs.rst)).
- With zero consumers (Aurora not yet recording) the push is a no-op loop
  over an empty list; nothing accumulates. A slow consumer loses the oldest
  samples only after `max_buffered × 100 = 36 000` markers, which a session
  never approaches. LSL gives no delivery acknowledgement — NIRwizard's
  `sink.rs` header states it: "`Ok(())` means the push call returned".

There is therefore no reason to move the push off the engine thread; the
spec's rule "timing-critical work (deadline waits, marker pushes, beeps,
saves) stays in the Rust engine thread" (issue #2) is satisfied by calling
`push_sample_ex` inline.

---

## 7. `!Send` and a `std::thread` session engine

`StreamOutlet` holds `handle: lsl_outlet` (line 561), and `lsl-sys` defines
`pub type lsl_outlet = *mut lsl_outlet_struct_;` (`generated.rs` line 97). A
raw pointer is `!Send + !Sync`, and the crate has **no** `unsafe impl Send`
anywhere (grep of `lib.rs` for `Send`/`Sync` hits only `ClockSync`).
`StreamInfo` is additionally `Rc`-based (issue #16). Consequences:

- You cannot put the outlet in a `Mutex` inside Tauri managed state
  (`tauri::State` requires `Send + Sync`), nor move it into
  `std::thread::spawn` after creating it on the command thread.
- What works, and what NIRwizard does: create, use and drop the outlet on
  the session thread, and cross the thread boundary with a factory closure.
  `~/dev/nirwizard/src-tauri/src/conductor/driver.rs` line 75:
  `pub type SinkFactory = Box<dyn FnOnce() -> Vec<OpenedSink> + Send>;` with
  the comment "Builds the outlets **on the driver thread** (an LSL outlet is
  `!Send`)". `commands.rs` line 457 `live_sinks(specs) -> SinkFactory` boxes
  a closure that only captures owned `OutletSpec`s and calls
  `LslOutlet::open` inside; `driver.rs` line 395 `spawn(...)` hands the
  factory to `spawn_logged("conductor-run", move || { … Driver::new(req, sinks, …) })`.
  `sink.rs` lines 17-20 make the rule explicit: "Not `Send` on purpose: the
  LSL outlet is `!Send`, and every sink is created, used and dropped on the
  driver thread (the factory is what crosses the thread boundary, not the
  sinks)." `outlet.rs` lines 6-11 restate it for the outlet type, "no `unsafe`".
- The engine talks to the outlet through a trait object
  `Box<dyn MarkerSink>` (deliberately without a `Send` bound) so tests use a
  `RecordingSink` and dry runs use no sink (`commands.rs` line 515:
  `Box::new(Vec::new)` when `dry_run`). This is the Rust shape of today's
  Python `MarkerSink` / `NullOutlet` injection (`app/server/engine.py`
  docstring, `lsl_out.py` `NullOutlet`).
- Dropping: the session thread must own the outlet to the end of the
  session so `Drop` runs there; liblsl's destructor waits up to ~2.5 s for
  its IO threads (master `stream_outlet_impl.cpp`, "Detaching io_threads"),
  so the drop belongs after the final SESSION_END push and before the thread
  returns — not in a Tauri command handler.

An `unsafe impl Send` newtype would be the alternative; not needed here and
not what the reference does, so not recommended.

---

## 8. What `app/server/lsl_out.py` does that needs a Rust equivalent

`app/server/lsl_out.py` (40 lines) and its callers:

| Python behaviour | Where | Rust equivalent |
|---|---|---|
| `StreamInfo(name, type, 1, 0, "int32", source_id)`; `StreamOutlet(info)` | `lsl_out.py` 15-19 | `StreamInfo::new(name, ty, 1, IRREGULAR_RATE, Int32, source_id)`, `StreamOutlet::new(&info, 0, 360)` (section 4) |
| Defaults `Trigger` / `Markers` / `cube-nirs`, configurable (`stream_name`, `stream_type`, `source_id` on `SessionConfig`; CLI flags) | `app/server/main.py` 82-83, `scripts/run_session.py` 124 | same three fields on the Rust session config; issue #3 text fixes the defaults |
| `push(name)`: look up `code(name)` from the trigger table | `lsl_out.py` 24, `scripts/triggers.py` | table moves to `protocol/triggers.json` embedded by Rust (issue #10 decision, in #2) |
| `t_wall = time.time()` (Unix epoch seconds, float) | `lsl_out.py` 25 | `SystemTime::now().duration_since(UNIX_EPOCH).as_secs_f64()` |
| `t_lsl = self.lsl_clock()` **before** `push_sample([c])` with timestamp 0.0 (liblsl stamps the sample itself a few µs later) | `lsl_out.py` 26-27 | `let t = lsl::local_clock(); outlet.push_sample_ex(&vec![code], t, true)` — one clock read, logged `t_lsl` and the on-stream timestamp become identical (NIRwizard `outlet.rs` line 67 does this). If bit-for-bit parity of the *behaviour* matters more than the improvement, `push_sample(&vec![code])` after reading the clock reproduces Python exactly. Fixtures are produced with fake clocks (`engine.py` docstring), so either choice keeps the JSON/CSV oracle. |
| `logging.info(f"MARKER {c:3d} {name}")` | `lsl_out.py` 28 | `tracing::info!("MARKER {code:3} {name}")` |
| returns `{"code","name","t_wall","t_lsl"}`; `t_lsl` is `None` for `NullOutlet` | `lsl_out.py` 29, 40 | `MarkerPushed { code: i32, name: String, t_wall: f64, t_lsl: Option<f64> }` — mirrors `engine.py` lines 60-64 |
| Engine uses `m["t_lsl"] or m["t_wall"]` for `t_rest_pre`/`t_plan`/`t_solve`/`t_rest_post` | `engine.py` 358-377 | `t_lsl.unwrap_or(t_wall)` (Python's `or` would also fall through on `0.0`; the LSL clock is never 0.0 in practice, but write the Rust as the `Option` fallback and note it) |
| `--no-lsl` → `NullOutlet` that only logs (warning "LSL disabled (--no-lsl): markers are only logged") | `lsl_out.py` 32-40, `main.py` 82, `run_session.py` 124 | the dry-run factory returning a logging-only sink (NIRwizard: `Box::new(Vec::new)` + `RecordingSink`) |
| Outlet creation failure → refuse to arm / exit 1 | `main.py` 79-80 docstring, `run_session.py` 124-128, spec line 204 | command returns `Err` with the hint from section 5; no session thread spawned |
| Markers pushed before the JSON save so disk latency never delays the marker | spec line 117 | keep the ordering in the Rust engine step |
| Outlet created at session start, lives for the whole session, destroyed with the session object | `main.py` `default_session_factory` | outlet created by the factory on the session thread at arm time, dropped when the thread finishes (section 7) |

Not present in Python, cheap to add: `have_consumers()` in the armed status
so the experimenter sees "Aurora connected" before pressing start, and one
startup log line with `lsl::library_version()` / `protocol_version()`.

---

## Recommendation

1. **Crate and version:** `lsl = { version = "0.1", optional = true }`
   (resolves to `lsl 0.1.1` / `lsl-sys 0.1.1`, liblsl 1.13.1 statically
   linked), exactly as `~/dev/nirwizard/src-tauri/Cargo.toml`. Commit the
   `Cargo.lock`. Do **not** take a git dependency on `liblsl-rust` `main`
   (unreleased liblsl 1.16.2 + Boost 1.78, unchanged version numbers, known
   CI breakage, unverified on MSVC). Do not hand-roll FFI.
2. **Cargo feature:** copy NIRwizard's gate verbatim —
   `[features] default = ["streaming"] streaming = ["dep:lsl"]` — so
   `cargo build --no-default-features` compiles without CMake (Linux dev
   box, CI lint job) while the Windows release always has it. Keep the
   `--no-lsl` *runtime* toggle separate from the compile-time feature.
3. **Thread ownership:** the outlet is `!Send`; never store it in Tauri
   state. Copy the `MarkerSink` trait + `SinkFactory = Box<dyn FnOnce() -> … + Send>`
   pattern from `~/dev/nirwizard/src-tauri/src/conductor/{sink.rs,outlet.rs,driver.rs,commands.rs}`:
   the command builds a factory from owned config, the session thread calls
   it to open the outlet, pushes with
   `let t = lsl::local_clock(); sink.push(code, t)` →
   `outlet.push_sample_ex(&vec![code], t, true)`, and drops the outlet when
   the thread ends. Arm fails (no thread spawned) if the factory returns
   `Err(ResourceCreation)`; add an operator hint since the error carries no
   message and liblsl's own text only reaches stderr. `chunk_size = 0`,
   `max_buffered = 360` to match pylsl's defaults.
4. **Bundling implications:** nothing LSL-specific to bundle — no DLL, no
   `resources`, no sidecar, no `lsl_api.cfg`. Build machine needs CMake ≥ 3.12
   on `PATH` in addition to Tauri's VS Build Tools ("Desktop development
   with C++"); never set `crt-static` (liblsl is compiled `/MD`). Acquisition
   PC needs the Visual C++ Redistributable (x64) that any `/MD` C++ code
   requires; Tauri cannot bundle it, so put "verify VC++ 2015-2022 x64
   runtime installed, else run `vc_redist.x64.exe /install /passive /norestart`"
   on the install-day checklist and, if it turns out to be missing there, add
   it via `bundle.windows.nsis.installerHooks`. Firewall: same ports as the
   Python app today (UDP 16571, TCP/UDP 16572-16604).
5. **Verification to schedule** (not done here): a Windows build of the
   crate on the actual build machine (NIRwizard proves it in practice, but has
   no Windows CI), a loopback test modelled on NIRwizard's `#[ignore]`d
   `loopback_delivers_codes_and_timestamps_in_order` (`outlet.rs` lines 98-132),
   and the "all adapters disabled" outlet-creation case on the acquisition PC.
