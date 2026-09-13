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
