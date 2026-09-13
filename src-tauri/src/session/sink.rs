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
