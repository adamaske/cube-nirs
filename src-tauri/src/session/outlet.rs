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
