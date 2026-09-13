use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::thread;

/// The text of a panic payload.
pub fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

/// Spawn a named thread whose panic is caught and logged instead of
/// vanishing silently. Use for every background thread.
pub fn spawn_logged<F>(name: &str, f: F) -> thread::JoinHandle<()>
where
    F: FnOnce() + Send + 'static,
{
    let thread_name = name.to_string();
    thread::Builder::new()
        .name(thread_name.clone())
        .spawn(move || {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
                tracing::error!(
                    "thread '{thread_name}' panicked: {}",
                    panic_message(payload.as_ref())
                );
            }
        })
        .unwrap_or_else(|e| panic!("failed to spawn thread '{name}': {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panicking_thread_is_caught_and_named() {
        let handle = spawn_logged("panics-on-purpose", || panic!("boom"));
        assert_eq!(handle.thread().name(), Some("panics-on-purpose"));
        assert!(
            handle.join().is_ok(),
            "the panic must not escape the thread"
        );
    }

    #[test]
    fn panic_message_reads_str_and_string_payloads() {
        let s: Box<dyn Any + Send> = Box::new("static");
        let owned: Box<dyn Any + Send> = Box::new(String::from("owned"));
        assert_eq!(panic_message(s.as_ref()), "static");
        assert_eq!(panic_message(owned.as_ref()), "owned");
    }
}
