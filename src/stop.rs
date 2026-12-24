//! Emergency stop. Pressing Escape twice ends the running call and withdraws
//! every approval.
use std::{
    sync::{
        atomic::{AtomicU64, Ordering::SeqCst},
        OnceLock,
    },
    time::Instant,
};

const DOUBLE_MS: u64 = 850;
/// Calls are short, so the user often reacts just after one has ended.
const WINDOW_MS: u64 = 30_000;

/// The counter is one for all. Tests that stop, or that a stop would disturb,
/// hold this.
#[cfg(test)]
pub static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

static STOPS: AtomicU64 = AtomicU64::new(0);
static LAST_USE: AtomicU64 = AtomicU64::new(0);
static LAST_ESCAPE: AtomicU64 = AtomicU64::new(0);
static OWN_ESCAPE: AtomicU64 = AtomicU64::new(0);
static ESCAPES: AtomicU64 = AtomicU64::new(0);
static LAST_STOP: AtomicU64 = AtomicU64::new(0);
/// An agent that was thinking when the user stopped it learns it this long.
const NEWS_MS: u64 = 60_000;

/// Milliseconds since the start, never 0.
pub fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Every call remembers this number. A different one means "stop".
pub fn count() -> u64 {
    STOPS.load(SeqCst)
}
pub fn stop() {
    // First, so that whoever sees the new number knows why.
    LAST_STOP.store(now(), SeqCst);
    STOPS.fetch_add(1, SeqCst);
    crate::consent::set_allow_all(false);
    crate::show::stop();
    crate::lock::release();
    LAST_USE.store(0, SeqCst);
    crate::chrome::stop();
}
pub fn keep_awake() {
    LAST_USE.store(now(), SeqCst);
}
/// After a stop the window must stay closed, or the next double Escape would
/// count as another one.
pub fn keep_awake_unless_stopped(ticket: u64) {
    if count() == ticket {
        keep_awake();
    }
}
/// An Escape the client asked for must not count as the user's.
pub fn sent_escape() {
    OWN_ESCAPE.store(now(), SeqCst);
}

/// How often Escape was pressed. A question on screen treats a press as "no".
pub fn escapes() -> u64 {
    ESCAPES.load(SeqCst)
}

/// Call for every Escape key press. True when it completes the gesture.
pub fn escape_pressed() -> bool {
    ESCAPES.fetch_add(1, SeqCst);
    let time = now();
    let before = LAST_ESCAPE.swap(time, SeqCst);
    let is_stop = is_gesture(before, time, LAST_USE.load(SeqCst), OWN_ESCAPE.load(SeqCst));
    if is_stop {
        LAST_ESCAPE.store(0, SeqCst);
        stop();
    }
    is_stop
}

/// The same while the screen or a window is reserved. There the user's own presses
/// are told apart from those of the client, so nothing else has to be considered.
pub fn escape_of_user() -> bool {
    static LAST: AtomicU64 = AtomicU64::new(0);
    ESCAPES.fetch_add(1, SeqCst);
    let time = now();
    let before = LAST.swap(time, SeqCst);
    let is_stop = is_double(before, time);
    if is_stop {
        LAST.store(0, SeqCst);
        stop();
    }
    is_stop
}

/// Whether the user has stopped everything a short while ago.
pub fn was_recent() -> bool {
    let last = LAST_STOP.load(SeqCst);
    last != 0 && now().saturating_sub(last) <= NEWS_MS
}

fn is_double(before: u64, time: u64) -> bool {
    before != 0 && time.saturating_sub(before) <= DOUBLE_MS
}

fn is_gesture(before: u64, time: u64, last_use: u64, own: u64) -> bool {
    is_double(before, time)
        && last_use != 0
        && time.saturating_sub(last_use) <= WINDOW_MS
        && (own == 0 || time.saturating_sub(own) > DOUBLE_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_quick_double_escape_stops_while_the_screen_is_reserved() {
        assert!(is_double(1000, 1400));
        assert!(!is_double(0, 1400), "a single press");
        assert!(!is_double(1000, 2000), "too slow");
    }
    #[test]
    fn only_a_quick_double_escape_during_use_stops() {
        assert!(is_gesture(1000, 1400, 1200, 0));
        assert!(is_gesture(20_000, 20_500, 5_000, 0), "just after a call");
        assert!(!is_gesture(0, 1400, 1200, 0), "a single press");
        assert!(!is_gesture(1000, 2000, 1200, 0), "too slow");
        assert!(!is_gesture(50_000, 50_300, 1_000, 0), "not in use");
        assert!(!is_gesture(50_000, 50_300, 0, 0), "never used");
        assert!(!is_gesture(1000, 1400, 1200, 1390), "sent by the client");
    }
}
