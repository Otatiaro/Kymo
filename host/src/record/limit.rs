//! When a recording ends: on Enter, or after a duration.

use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What ends a recording, short of a reset of the target: `stop`, once set,
/// or `duration` passed on the clock `now`.
pub(super) struct Limit<N> {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) duration: Option<Duration>,
    pub(super) now: N,
}

impl Limit<fn() -> Instant> {
    /// Enter pressed on the standard input, from now on, or `duration`.
    pub(super) fn on_enter_or(duration: Option<Duration>) -> Self {
        Self {
            stop: stop_on_enter(),
            duration,
            now: Instant::now,
        }
    }
}

impl<N: FnMut() -> Instant> Limit<N> {
    /// Counts the duration from this call: the preparation is to be over.
    /// Returns what tells whether the recording is.
    pub(super) fn start(mut self) -> impl FnMut() -> bool {
        let started = (self.now)();
        move || {
            self.stop.load(Ordering::Relaxed)
                || self
                    .duration
                    .is_some_and(|duration| (self.now)().duration_since(started) >= duration)
        }
    }
}

/// A flag set once Enter is pressed on the standard input.
fn stop_on_enter() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let set = stop.clone();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line).is_ok_and(|read| read > 0) {
            set.store(true, Ordering::Relaxed);
        }
    });
    stop
}
