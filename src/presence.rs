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
pub fn quiet_for() -> Duration {
    since(SEEN.load(SeqCst))
}
/// The same for input that can lead to another tab or window.
pub fn switched_for() -> Duration {
    since(SWITCHED.load(SeqCst))
}

/// What came before the click that answers a question. That click leads nowhere and is
/// no work in a tab.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Before {
    seen: u64,
    switched: u64,
}
impl Before {
    /// In milliseconds. The click is reported a little before its answer, so what is
    /// younger may be the click.
    const YOUNG: u64 = 500;

    /// When a question opens.
    pub fn now() -> Self {
        Self {
            seen: SEEN.load(SeqCst),
            switched: SWITCHED.load(SeqCst),
        }
    }
    /// Again and again while it is open, as the user may go to another tab meanwhile.
    pub fn follow(&mut self) {
        self.follow_to(Self::now(), now());
    }
    fn follow_to(&mut self, last: Self, now: u64) {
        let is_old = |time: u64| now.saturating_sub(time) > Self::YOUNG;
        if is_old(last.seen) {
            self.seen = last.seen;
        }
        if is_old(last.switched) {
            self.switched = last.switched;
        }
    }
    /// Once it is answered.
    pub fn take_back(self) {
        SEEN.store(self.seen, SeqCst);
        SWITCHED.store(self.switched, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_click_that_answers_is_taken_back() {
        let at = |seen, switched| Before { seen, switched };
        let mut before = at(1000, 800);
        // They go to another tab while the question is open.
        before.follow_to(at(5000, 5000), 5100);
        assert_eq!(before, at(1000, 800), "it may be the answer");
        before.follow_to(at(5000, 5000), 5600);
        assert_eq!(before, at(5000, 5000));
        // They type there, and then click on "Allow".
        before.follow_to(at(6000, 5000), 6100);
        before.follow_to(at(9000, 9000), 9100);
        assert_eq!(before, at(5000, 5000));
    }
}
