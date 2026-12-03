//! A hang guard for tests whose failure would be a wait that never ends.
use crate::tests::stage::WATCHDOG;
use std::sync::mpsc;

/// Runs `wait` on a thread of its own and returns what it returns, or fails the test. A
/// correct run never waits on time.
pub(super) fn guarded<T: Send + 'static>(
    what: &str,
    wait: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(wait());
    });
    match result.recv_timeout(WATCHDOG) {
        Ok(value) => value,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("{what} never ended"),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{what} panicked"),
    }
}
