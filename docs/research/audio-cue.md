# Research: non-blocking audio cue in Rust

Resolves [#6](https://github.com/adamaske/cube-nirs/issues/6) (part of #2, blocks #14).
Date: 2026-09-13. Sources are docs.rs / crate repositories / Microsoft Learn /
downloaded crate sources, plus an empirical build in a scratch crate on the
Linux dev box (rustc 1.97.1, PipeWire 1.6.8 via PulseAudio shim, ALSA default
device). Every number from the scratch crate is labelled *measured*.

## 1. The requirement being replaced

`scripts/beep.py` produces a 1 kHz, 200 ms tone with a 5 ms linear ramp at
each end and plays it on a daemon thread so that "marker timing is not
delayed" (`scripts/beep.py`, module docstring and `beep()`). On Windows it
calls `winsound.Beep(freq, ms)`; elsewhere it writes a WAV once and shells out
to `paplay`/`aplay`/`afplay`. Failure is swallowed and printed:
"never let audio break the session" (`scripts/beep.py`, `_play`).

The engine calls it from the session thread at two points
(`app/server/engine.py`): `self.beeper.cue()` before `PLAN` (line 361) and
`self.beeper.cue(times=1 if i < cfg.trials else 2)` after `REST_POST`
(line 385). `--no-beep` injects `engine.NullBeeper` whose `cue` is a no-op
(`app/server/engine.py` lines 147-149; `app/server/beeper.py`). The design spec
requires that "All views dead → session still runs to completion (markers,
beeps, logs are server-side)" and that beeps are among the "time-critical work"
that happens on the engine thread
(`docs/superpowers/specs/2026-09-02-session-gui-design.md`, "Threading model"
and "Failure modes"). The migration map (#2) hardens this: "timing-critical
work (deadline waits, marker pushes, beeps, saves) stays in the Rust engine
thread, never in the webview".

Two facts about the Python code matter for the port:

- `times=2` plays the two tones back to back with **no gap**: `_play` is
  called twice in a row and `winsound.Beep` returns only when the tone ends
  (`scripts/beep.py`, `beep()`).
- The Windows path is synchronous. CPython's `winsound_Beep_impl` is literally
  `Py_BEGIN_ALLOW_THREADS ok = Beep(frequency, duration); Py_END_ALLOW_THREADS`
  ([PC/winsound.c](https://raw.githubusercontent.com/python/cpython/main/PC/winsound.c)),
  and Microsoft documents `Beep` as "synchronous; it performs an alertable
  wait and does not return control to its caller until the sound finishes"
  ([Beep function (utilapiset.h)](https://learn.microsoft.com/en-us/windows/win32/api/utilapiset/nf-utilapiset-beep)).
  That is exactly why `beep.py` needs the daemon thread.

## 2. Does NIRwizard already play audio?

Yes, but not from Rust. `~/dev/nirwizard/src-tauri/Cargo.toml` has no audio
crate (no `rodio`, `cpal`, `awedio`, `windows` audio feature). The cue lives in
the frontend: `~/dev/nirwizard/src/lib/Conductor/audio.ts` builds an
`AudioContext` lazily, resumes it if `suspended`, and schedules an 880 Hz
oscillator for 0.12 s with a 10 ms exponential gain ramp; `beep(times: 1|2)`
schedules the second tone `BEEP_S + PAUSE_S` later. The header comment states
the reason: "on Web Audio so a headless backend never needs an audio device"
and "A no-op wherever `AudioContext` is missing (tests, a restricted
webview)". It is fired from `liveFeed.svelte.ts` on the `conductor-marker`
event (`beep(1)` at block onset, `beep(2)` at the session-end marker), "not by
a component, so a parked pane still beeps".

NIRwizard's Python stimulus companion does it the other way:
`~/dev/nirwizard/python/nirwizard_stim/audio.py` renders the tone once into a
float32 buffer with a **5 ms raised-cosine envelope** ("a square-gated tone
clicks, the click is louder than the tone, and the participant hears the
click"), rendering is "pure numpy and has no backend dependency, so it is
testable on a machine with no audio device", and the marker path is a single
non-blocking `sounddevice.play(buffer, rate, blocking=False)`. That
render-once / play-non-blocking split is the pattern to copy in Rust.

Why the frontend approach is *not* a fit for cube-nirs is discussed in §3.6.

## 3. Options

### 3.1 `rodio` (recommended)

- **Version / maintenance.** 0.22.2, released 2026-03-05; 0.22.0 on
  2026-02-20, 0.21.x mid-2025, 11.1 M downloads, RustAudio organisation
  ([crates.io API](https://crates.io/api/v1/crates/rodio)). README warns
  "We are currently rewriting Rodio's core audio engine. The current state
  should be working but under documented"
  ([README](https://github.com/RustAudio/rodio)). `rust-version = "1.95"`
  ([Cargo.toml](https://raw.githubusercontent.com/RustAudio/rodio/master/Cargo.toml)).
  0.22 renamed the public API: `OutputStream` → `MixerDeviceSink`,
  `OutputStreamBuilder` → `DeviceSinkBuilder`, `open_default_stream` →
  `open_default_sink`, `Sink` → `Player`
  ([CHANGELOG](https://raw.githubusercontent.com/RustAudio/rodio/master/CHANGELOG.md)).
  Anything written against 0.20/0.21 tutorials will not compile.
- **Backend / Windows requirements.** "Playback is handled by cpal"
  (README); `cpal = { version = "0.18", optional = true }` behind the
  `playback` feature (Cargo.toml). Windows therefore uses WASAPI, the cpal
  default backend, with no extra SDK ([cpal README](https://github.com/RustAudio/cpal)).
  On Linux, building needs the ALSA dev files (`libasound2-dev` /
  `alsa-lib-devel`) (cpal README); the *measured* release binary links only
  `libasound.so.2`, `libgcc_s`, `libm`, `libc`.
- **Binary size.** Default features pull in `flac, mp3, mp4, vorbis, wav`
  (Symphonia) plus `pulseaudio` and `simd` (Cargo.toml `[features]`). The
  README shows how to switch them off with `default-features = false`. With
  `default-features = false, features = ["playback"]` the *measured*
  stripped, LTO, `opt-level="z"` Linux binary is **434 KB** vs **288 KB** for
  a hello-world with the same profile: about +146 KB. (The `Beeper`
  prototype in §5 is 463 KB.)
- **Thread ownership / blocking.** "Rodio spawns a background thread that is
  dedicated to reading from the sources and sending the output to the device.
  Whenever you give up ownership of a `Source` in order to play it, it is sent
  to this background thread" ([lib.rs](https://docs.rs/rodio/latest/rodio/),
  "How it works under the hood"). Adding a source is a queue push:
  `Mixer::add<T: Source + Send + 'static>(&self, source)`
  ([Mixer](https://docs.rs/rodio/latest/rodio/mixer/struct.Mixer.html)).
  *Measured:* `mixer().add()` for two tones took 14 µs, a later add 6.5 µs.
- **Send/Sync.** The auto-trait section of
  [MixerDeviceSink](https://docs.rs/rodio/latest/rodio/stream/struct.MixerDeviceSink.html)
  lists `impl Send for MixerDeviceSink` and `impl Sync for MixerDeviceSink`
  (scraped from docs.rs 0.22.2; `!RefUnwindSafe`, `!UnwindSafe`). `Mixer` and
  `Player` are likewise `Send + Sync`
  ([Player](https://docs.rs/rodio/latest/rodio/struct.Player.html)). So the
  issue's worry that the handle is `!Send` does not apply to 0.22 (cpal
  0.18's `Stream` is also `Send + Sync` per its
  [auto-trait section](https://docs.rs/cpal/latest/cpal/platform/struct.Stream.html)).
  It is still cleanest to own the sink on one dedicated thread (§4).
- **Drop semantics.** "When dropped playback will end, and the associated
  OS-Sink will be disposed" and a message is printed on drop unless
  `.log_on_drop(false)` is called (MixerDeviceSink docs; *measured*: the
  message appears on stderr). The sink must therefore live for the whole
  session, not per cue.
- **First-play latency / warm-up.** `DeviceSinkBuilder::open_default_sink()`
  "Try to open a new OS-Sink for the default output device with its default
  configuration. Failing that attempt to open OS-Sink with alternative
  configuration and/or non default output devices"
  ([DeviceSinkBuilder](https://docs.rs/rodio/latest/rodio/stream/struct.DeviceSinkBuilder.html)).
  *Measured:* 15-22 ms on Linux/ALSA. Once open, output latency is bounded by
  the OS buffer: "there is a minimum delay (latency) of
  `<buffer size>/<sample_rate*channel_count>` seconds before a change made
  through rodio takes effect" (`with_buffer_size` docs). *Measured* default
  config here: `buffer_size: Fixed(2048)` at 44.1 kHz stereo, i.e. about
  23 ms per channel-frame budget. Both costs are paid once at arm if the sink
  is opened then; per-cue cost is the queue push. On Windows, cpal also does a
  per-thread `CoInitializeEx(None, COINIT_APARTMENTTHREADED)` on first use,
  tolerating `RPC_E_CHANGED_MODE` (cpal 0.18.2 `src/host/com.rs`, local
  registry copy) and spawns a `cpal_wasapi_out` thread per stream
  (`src/host/wasapi/stream.rs` line 432). Doing that on a thread we own, at
  arm, keeps it away from Tauri's main thread and the engine thread.
- **Signal generation.** `SineWave::new(freq: f32)` "Always has a sample
  rate of 48kHz and one channel" and is "a thin interface on top of
  `SignalGenerator`"
  ([SineWave](https://docs.rs/rodio/latest/rodio/source/struct.SineWave.html));
  `SignalGenerator::new(sample_rate: SampleRate, frequency: f32, f: Function)`
  with `Function::Sine`
  ([SignalGenerator](https://docs.rs/rodio/latest/rodio/source/struct.SignalGenerator.html),
  [Function](https://docs.rs/rodio/latest/rodio/source/enum.Function.html)).
  `Source` provides `take_duration`, `fade_in`, `fade_out`, `delay`,
  `amplify`, `linear_gain_ramp`
  ([Source](https://docs.rs/rodio/latest/rodio/source/trait.Source.html)).
- **Footgun found: `fade_out` ramps from the start.** In 0.22.2,
  `fadeout()` is `linear_gain_ramp(input, duration, 1.0, 0.0, true)`
  ([fadeout.rs](https://raw.githubusercontent.com/RustAudio/rodio/master/src/source/fadeout.rs))
  and `LinearGainRamp` starts at `elapsed: Duration::ZERO` on the first
  sample without consulting `total_duration()`
  ([linear_ramp.rs](https://raw.githubusercontent.com/RustAudio/rodio/master/src/source/linear_ramp.rs)).
  *Measured* by rendering the source to samples:
  `SignalGenerator(...).take_duration(200ms).fade_in(5ms).fade_out(5ms)`
  yields 9600 samples with peak 0.124 in the first 5 ms and **0.000 from
  5 ms onwards** — the tone is silent after the first 5 ms. The chained
  `fade_out` idiom is therefore unusable for a short cue; the sketch in §5
  renders the envelope itself into a `SamplesBuffer` (`SamplesBuffer::new(channels:
  ChannelCount, sample_rate: SampleRate, data)`, rodio 0.22.2 `src/buffer.rs`).
  That also matches NIRwizard's raised-cosine rendering and makes the tone
  unit-testable without a device.
- **Failure mode.** `open_default_sink` returns
  `Result<MixerDeviceSink, DeviceSinkError>` with variants `PlayError`,
  `DefaultSinkConfigError`, `BuildError`, `SupportedConfigsError`,
  `NoDevice`, `UnsupportedSampleFormat` (rodio 0.22.2 `src/stream.rs`
  lines 456-479). *Measured* with ALSA config pointed at a missing file:
  `Err(DefaultSinkConfigError)` after **0.46-0.58 ms**, no panic. A
  `with_error_callback` exists for runtime stream errors (DeviceSinkBuilder
  docs).

### 3.2 `cpal` directly

- **Version / maintenance.** 0.18.2, 2026-08-16; 0.18.0 2026-06-06; 20.3 M
  downloads, RustAudio ([crates.io API](https://crates.io/api/v1/crates/cpal)).
  Apache-2.0. Windows default backend WASAPI, optional ASIO (needs
  LLVM/Clang and Visual Studio) and JACK ([README](https://github.com/RustAudio/cpal)).
- **Blocking.** "Creating and running a stream will *not* block the thread.
  On modern platforms, the given callback is called by a dedicated,
  high-priority thread responsible for delivering audio data to the system's
  audio device in a timely manner. On older platforms that only provide a
  blocking API (e.g. ALSA), CPAL will create a thread" (cpal 0.18.2
  `src/lib.rs` lines 92-96). Streams "are always stopped, so `play` must be
  called before the data callback will fire"
  ([StreamTrait](https://docs.rs/cpal/latest/cpal/traits/trait.StreamTrait.html)).
- **Binary size.** *Measured* 379 KB (+90 KB over baseline), the smallest of
  the device-backed options.
- **First-play latency.** *Measured* host + default device + build stream +
  `play()`: 22.7 ms on Linux — same order as rodio, because rodio's cost *is*
  cpal's.
- **Cost.** You write the mixing/envelope/scheduling yourself inside a
  real-time callback (atomics for "samples remaining", phase accumulator,
  channel interleaving — see the scratch `cpal_beep.rs`). For one tone that is
  ~40 lines, but it is exactly the code rodio already provides and tests
  (`Mixer`, `delay`, `SamplesBuffer`). Worth it only if the 56 KB delta or
  rodio's engine rewrite becomes a problem.

### 3.3 `awedio`

- 0.8.0, 2026-06-12; 0.7.0 the same day, 0.6.0 2025-11; 16.5 K downloads,
  single maintainer (boppofun) ([crates.io API](https://crates.io/api/v1/crates/awedio)).
  MIT/Apache-2.0. "A low-overhead and adaptable audio playback library",
  i16 samples, esp32-oriented design goals ([README](https://github.com/boppofun/awedio)).
- `awedio::start() -> Result<(Manager, CpalBackend), CpalBackendError>`;
  "Currently if an error occurs, it is printed to stderr but not handled in
  any other way" ([start](https://docs.rs/awedio/latest/awedio/fn.start.html)).
  `CpalBackend` is `Send + Sync`, "Only a single stream is supported at a
  time per CpalBackend object"
  ([CpalBackend](https://docs.rs/awedio/latest/awedio/backends/struct.CpalBackend.html)).
  Has `sounds::SineWave::new(hz)` ([lib docs](https://docs.rs/awedio/latest/awedio/)).
- Same cpal foundation and Windows story as rodio, ~700x fewer downloads, one
  maintainer, and an error-handling policy ("printed to stderr") that we
  would have to wrap anyway. No advantage over rodio for this use.

### 3.4 `win_beep` (Windows `Beep()`)

- 1.0.3, 2023-01-31 (created the day before), 5.8 K downloads, depends on
  `windows-sys ^0.42`, MSVC targets only
  ([crates.io API](https://crates.io/api/v1/crates/win_beep),
  [docs](https://docs.rs/win-beep/latest/win_beep/)). Single function
  `beep_with_hz_and_millis`, documented "Beeps synchronously. System sounds
  must not be muted for the beep to be audible."
- Behaviour is that of the Win32 API: `Beep(dwFreq 37..32767, dwDuration ms)`
  is "synchronous; it performs an alertable wait and does not return control
  to its caller until the sound finishes"; since Windows 7 it is "rewritten to
  pass the beep to the default sound device for the session" (Microsoft
  Learn, above). Kernel32, no extra dependency, zero device warm-up we can
  control, no envelope control (Microsoft does not document one; the click
  NIRwizard's `audio.py` warns about is what you get).
- If chosen it must run on its own thread exactly like `beep.py` does, and
  there is no Linux path — the dev box would need a second implementation.
  The crate is a 40-line wrapper; calling `Beep` through `windows-sys`
  directly (a dependency Tauri already pulls) is equivalent and avoids a
  2023-frozen dependency.

### 3.5 `beep` crate (Linux PC speaker)

- 0.3.0, 2021-03-29, 18.9 K downloads, depends on `nix ^0.20`
  ([crates.io API](https://crates.io/api/v1/crates/beep),
  [docs](https://docs.rs/beep/latest/beep/)). "Beep the PC speaker": opens
  `/dev/console` and issues `ioctl KIOCSOUND` (0x4B2F), Unix `AsRawFd`, no
  Windows code path
  ([lib.rs](https://raw.githubusercontent.com/jswrenn/beep/master/src/lib.rs)).
  Requires a PC-speaker driver and console access; plays an "indefinite
  tone" you must stop yourself. Not applicable (Windows 11 target, no PC
  speaker on modern hardware — see Microsoft's Remarks above).

### 3.6 Web Audio in the Tauri webview (NIRwizard precedent)

Pros: zero native dependencies, no ALSA build requirement, no audio device
needed by the backend, and a proven 40-line implementation in
`~/dev/nirwizard/src/lib/Conductor/audio.ts`.

Cons, honestly weighed against this project's constraints:

- **Dies with the window.** The spec's guarantee "All views dead → session
  still runs to completion (markers, beeps, logs are server-side)" and #2's
  "beeps ... stay in the Rust engine thread, never in the webview" cannot be
  met by a webview-hosted beep. NIRwizard chose Web Audio precisely so a
  *headless* backend need not own a device — the opposite trade-off.
- **Jitter.** The cue would travel engine thread → Tauri event → JS event
  loop → `AudioContext` scheduling; the engine has no way to know when (or
  whether) it sounded. The marker itself stays exact, but the audible cue's
  offset from the marker becomes unmeasured.
- **Autoplay policy.** "The Web Audio API has been covered by autoplay since
  Chrome 71. If an AudioContext is created before the document receives a
  user gesture, it will be created in the suspended state, and you will need
  to call resume() after the user gesture"
  ([Chrome autoplay policy](https://developer.chrome.com/blog/autoplay/)).
  WebView2 is Chromium, and Microsoft lists `autoplay-policy` among browser
  flags with the warning "Apps in production shouldn't use WebView2 browser
  flags, because these flags might be removed or altered at any time"
  ([WebView2 browser flags](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/webview-features-flags)).
  Tauri can pass them via `additionalBrowserArgs` ("Defines additional
  browser arguments on Windows. By default wry passes
  `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection` so if you
  use this method, you also need to disable these components by yourself",
  [tauri-utils WindowConfig](https://docs.rs/tauri-utils/latest/tauri_utils/config/struct.WindowConfig.html)),
  but that is the flag Microsoft says not to ship. On Linux, WebKitGTK's
  `media-playback-requires-user-gesture` "is off by default, so media
  playback could start automatically"
  ([WebKitGTK Settings](https://webkitgtk.org/reference/webkit2gtk/stable/property.Settings.media-playback-requires-user-gesture.html)),
  so behaviour would differ between dev and acquisition machines. In
  practice the experimenter clicks "Start" before the first cue, which
  satisfies the gesture rule for the control window — but the subject
  window may never receive a click, and a reopened window has no gesture.

Verdict: acceptable as an *additional* frontend nicety, not as the engine's
cue.

### 3.7 Summary table

| Option | Version (date) | Maintenance | Windows needs | Blocks caller? | First-play warm-up | Linux dev | Δ binary (*measured*, Linux, stripped/LTO/z) |
|---|---|---|---|---|---|---|---|
| rodio (`playback` only) | 0.22.2 (2026-03) | RustAudio, active, engine rewrite in progress | none (WASAPI via cpal) | no — queue push, ~10 µs | open sink 15-22 ms (*measured*), once | ALSA dev headers | +146 KB |
| cpal | 0.18.2 (2026-08) | RustAudio, active | none (WASAPI) | no — callback thread | ~23 ms (*measured*), once | ALSA dev headers | +90 KB |
| awedio | 0.8.0 (2026-06) | one maintainer, 16 K dl | none (cpal) | no | same as cpal | ALSA dev headers | not measured (cpal + symphonia by default) |
| win_beep / `Beep()` | 1.0.3 (2023-01) | frozen wrapper; API itself stable | none (Kernel32) | **yes**, whole duration | none, but no envelope | none — Windows only | ~0 |
| beep (PC speaker) | 0.3.0 (2021) | dormant | n/a | n/a | n/a | `/dev/console` + speaker driver | n/a |
| Web Audio in webview | n/a | NIRwizard code exists | WebView2 autoplay gesture | no | AudioContext resume | fine | 0 |

## 4. Recommended design

Copy NIRwizard's *render once, play non-blocking* split, but own the device
in the engine process on a dedicated thread, as the spec demands.

- **`trait Beeper: Send + Sync { fn cue(&self, times: u8); }`** — the same
  seam as `app/server/engine.py`'s injected `Beeper`. `cue` must return in
  microseconds and must not be able to fail, panic, or block.
- **`NullBeeper`** — `--no-beep`: empty `cue`. Same role as
  `engine.NullBeeper`.
- **`RodioBeeper::arm()`** — created once when the session is armed (the
  Rust equivalent of constructing `Session`), before `REST_PRE` starts. It:
  1. renders the tone into an `Arc<[f32]>` (pure arithmetic, unit-tested
     without a device);
  2. spawns a named thread `audio-cue` that calls
     `DeviceSinkBuilder::open_default_sink()` **once** and keeps the
     `MixerDeviceSink` alive until the thread exits — this is the pre-paid
     warm-up (COM init on Windows, device enumeration, stream build, the
     `cpal_wasapi_out` thread);
  3. optionally waits a bounded time (e.g. 2 s) for a "ready" signal so the
     first cue is not swallowed by a slow device open; `REST_PRE` is ≥ 10 s
     anyway, so even the unbounded case is harmless;
  4. serves `Cue(times)` messages from a bounded `sync_channel`: for each
     `i in 0..times` it adds `SamplesBuffer(tone).delay(200 ms * i)` to the
     mixer — the two tones are back to back, the same spacing as
     `beep.py`'s consecutive blocking calls.
- **`cue(times)`** is `tx.try_send(Cue(times))`. `try_send` never blocks;
  `Full` (audio thread wedged) or `Disconnected` (thread died) are logged and
  the cue is dropped. *Measured:* 2-5 µs per call, with and without a device.
- **Thread ownership.** The sink is created, used and dropped on the audio
  thread only. `MixerDeviceSink` happens to be `Send + Sync` in 0.22, but
  keeping it off the engine thread means no audio API is ever called between
  a deadline wait and a marker push, and no panic inside rodio/cpal can
  unwind the engine thread (a panic on the audio thread only closes the
  channel, which `cue` then reports as `Disconnected`).
- **Session end.** `Drop for RodioBeeper` closes the channel and joins the
  thread, which drops the sink (rodio prints its drop message unless
  `.log_on_drop(false)`). Because the session-end double cue is the last
  thing the engine does before `DONE`, drop must happen *after* the final
  tone has been heard: either keep the beeper alive until the app closes
  (simplest; one idle stream), or have the audio thread sleep `tone_len *
  times` after its last add before exiting.

### Containment of audio failure

| Failure | Where it surfaces | Effect on markers |
|---|---|---|
| No device / config error at arm | `open_default_sink` returns `Err` (*measured* 0.5 ms); logged once as "cues will be silent"; thread keeps draining the channel | none — `cue` still returns in µs |
| Device unplugged mid-session | cpal stream error callback (`with_error_callback`) or silent output; next `add` is a queue push regardless | none |
| Audio thread panics | channel disconnects; `cue` logs and drops | none |
| Audio thread stalls | bounded channel fills after 8 cues; `try_send` returns `Full`; logged | none |
| Slow device open | happens on the audio thread during arm; bounded wait; worst case first cue is late or dropped, `REST_PRE` marker unaffected | none |

The engine never receives a `Result` from `cue`; there is nothing for it to
handle, which is the Python behaviour ("print and continue") made structural.

Log lines should go through the app's `tracing` subscriber (NIRwizard uses
`tracing` + `tracing-subscriber`, `~/dev/nirwizard/src-tauri/Cargo.toml`);
rodio's `tracing` feature routes its own drop/error messages there too.

## 5. Minimal code sketch (rodio 0.22, compiles and runs)

Cargo.toml — decoders off, no PulseAudio feature, playback only:

```toml
[dependencies]
rodio = { version = "0.22", default-features = false, features = ["playback"] }
```

```rust
use rodio::buffer::SamplesBuffer;
use rodio::source::Source;
use rodio::stream::{DeviceSinkBuilder, MixerDeviceSink};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub const FREQ_HZ: f32 = 1000.0;
pub const TONE_MS: u32 = 200;
pub const RAMP_MS: u32 = 5;
pub const RATE: u32 = 48_000;
pub const VOLUME: f32 = 0.5;

/// Anything the engine can cue. `cue` must return immediately and cannot fail.
pub trait Beeper: Send + Sync {
    fn cue(&self, times: u8);
}

/// `--no-beep`.
pub struct NullBeeper;
impl Beeper for NullBeeper {
    fn cue(&self, _times: u8) {}
}

/// Sine at `freq` for `ms`, raised-cosine attack/release of `ramp_ms`, mono f32.
/// Pure arithmetic: unit-test it with no audio device.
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

enum Msg {
    Cue(u8),
}

/// Real beeper: one audio thread for the whole session, device opened at arm.
pub struct RodioBeeper {
    tx: SyncSender<Msg>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RodioBeeper {
    /// Never fails. If the device cannot be opened the thread logs once and
    /// silently drains cues; the engine does not need to know.
    pub fn arm() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Msg>(8);
        let tone: Arc<[f32]> = render_tone(FREQ_HZ, TONE_MS, RAMP_MS, RATE, VOLUME).into();
        let (ready_tx, ready_rx) = mpsc::channel::<()>();
        let thread = thread::Builder::new()
            .name("audio-cue".into())
            .spawn(move || audio_thread(rx, tone, ready_tx))
            .expect("spawn audio thread");
        // Bounded wait for the warm-up so the first cue is not late.
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        Self { tx, thread: Some(thread) }
    }
}

impl Beeper for RodioBeeper {
    fn cue(&self, times: u8) {
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) =
            self.tx.try_send(Msg::Cue(times))
        {
            tracing::warn!("beep: audio thread unavailable, cue dropped");
        }
    }
}

impl Drop for RodioBeeper {
    fn drop(&mut self) {
        let (dummy, _) = mpsc::sync_channel::<Msg>(1);
        drop(std::mem::replace(&mut self.tx, dummy)); // close channel -> loop ends
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn audio_thread(rx: Receiver<Msg>, tone: Arc<[f32]>, ready: Sender<()>) {
    let sink: Option<MixerDeviceSink> = match DeviceSinkBuilder::open_default_sink() {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::warn!("beep: no audio device ({e}); cues will be silent");
            None
        }
    };
    let _ = ready.send(());
    let tone_len = Duration::from_millis(TONE_MS as u64);
    for Msg::Cue(times) in rx {
        let Some(sink) = sink.as_ref() else { continue };
        for i in 0..times {
            let src = SamplesBuffer::new(
                rodio::ChannelCount::new(1).unwrap(),
                rodio::SampleRate::new(RATE).unwrap(),
                tone.to_vec(),
            )
            .delay(tone_len * i as u32); // back to back, like beep.py
            sink.mixer().add(src);
        }
    }
    // sink dropped here -> OS stream released
}
```

Engine call sites map 1:1 to `engine.py`: `beeper.cue(1)` before `PLAN`,
`beeper.cue(if i < trials { 1 } else { 2 })` after `REST_POST`.

*Measured* with this code (scratch crate, Linux; `eprintln!` in place of `tracing::warn!`): `arm()` 15 ms with a
device / 0.6 ms without; `cue(1)` 2.4 µs; `cue(2)` 3.5 µs; rendered tone 9600
samples, peak 0.497 / 0.500 / 0.496 in first-5 ms / middle / last-5 ms, first
and last sample 0.0000 (envelope correct, unlike the `fade_out` chain).

Unit tests to carry over: `render_tone` length = `rate * ms / 1000`, endpoints
zero, peak in the middle = `volume`; `NullBeeper::cue` is a no-op; a
`RecordingBeeper` test double (Vec of `times`) for engine tests, replacing the
Python "LSL/beep stubs".

## 6. Open points for #14

- Whether to keep `RodioBeeper` alive for the app lifetime (one idle WASAPI
  stream) or per session with a drain-then-drop; recommend per app, created
  at first arm and reused, so a second session never re-pays the warm-up.
- Volume: 0.5 full-scale matches `beep.py` (`amp=0.5`). NIRwizard uses 0.3
  peak in the browser. Confirm on the acquisition PC speakers.
- Envelope shape: raised-cosine (NIRwizard Python) vs linear (`beep.py`).
  Either satisfies "no click"; raised-cosine has no corner at the top.
- If a webview beep is wanted as a *secondary* cue for the experimenter's
  display, port `audio.ts` unchanged; it must not be the primary.

## Recommendation

Use **`rodio` 0.22 with `default-features = false, features = ["playback"]`**
(cpal/WASAPI underneath, +~150 KB, no Windows SDK requirements, ALSA headers
on Linux). Implement `Beeper` as in §5: tone rendered once with a 5 ms
raised-cosine envelope into a `SamplesBuffer` (do **not** use
`fade_out`, which ramps from the start in 0.22.2); a single `audio-cue` thread
owns the `MixerDeviceSink` for the whole session and is created at arm so the
15-25 ms device open and Windows COM initialisation are pre-paid; `cue(times)`
is a `try_send` on a bounded channel (µs, cannot block, cannot fail); device
absence or audio-thread death degrades to silence with one log line and never
reaches the engine. `NullBeeper` covers `--no-beep`. Reject `Beep()`
(synchronous, Windows-only, no envelope), `beep` (PC speaker, Linux-only,
dormant), `awedio` (same foundation, far smaller community) and the webview
(dies with the window, autoplay policy, unmeasurable cue jitter) as the
primary mechanism; `cpal` directly is the fallback if rodio's in-progress
engine rewrite becomes a maintenance risk.
