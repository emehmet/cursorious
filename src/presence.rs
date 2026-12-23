//! When the user last typed or clicked. Told by the monitor in `main`.
use crate::stop::now;
use std::{
    sync::atomic::{AtomicU64, Ordering::SeqCst},
    time::Duration,
};

static SEEN: AtomicU64 = AtomicU64::new(0);
static SWITCHED: AtomicU64 = AtomicU64::new(0);

/// Input of the user. `may_switch`: a click, or a key that can lead to another
/// tab or window.
pub fn seen(may_switch: bool) {
    let time = now();
    SEEN.store(time, SeqCst);
    if may_switch {
        SWITCHED.store(time, SeqCst);
    }
}

fn since(time: u64) -> Duration {
    match time {
        0 => Duration::MAX,
        time => Duration::from_millis(now().saturating_sub(time)),
    }
}
/// How long the user has done nothing. Without any input it is endless.
#[allow(dead_code)] // Task 10
pub fn quiet_for() -> Duration {
    since(SEEN.load(SeqCst))
}
/// The same for input that can lead to another tab or window.
pub fn switched_for() -> Duration {
    since(SWITCHED.load(SeqCst))
}

/// To be kept while a question is open, for `take_back`.
pub fn last_switch() -> u64 {
    SWITCHED.load(SeqCst)
}
/// The click that answered a question leads nowhere. A tab the user looked at
/// meanwhile was judged when it came up.
pub fn take_back(last_switch: u64) {
    SWITCHED.store(last_switch, SeqCst);
}
