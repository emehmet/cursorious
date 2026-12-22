//! Keeps the user in their own window while the agent works behind it.
//!
//! Applications activate themselves now and then, for example with a dialog, or
//! open a link in another one. Then the user gets the front back at once, unless
//! they went there themselves.
use crate::{ax, cover, direct, mouse, owners};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        Arc, Mutex, MutexGuard,
    },
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, priority: i32) -> i32;
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

/// A dialog may open a moment after the last step.
const AFTERWARDS: Duration = Duration::from_millis(900);
/// Milliseconds. A busy application takes a while to come.
const LATE: u64 = 3000;
/// How long a click counts that was made before the guard began.
const RECENT: u64 = 1000;
/// How long an application may take to leave the front.
const LEAVES: u64 = 500;
/// Only the newest guard watches, as an older one would work against the next
/// call.
static NEWEST: AtomicU64 = AtomicU64::new(0);

/// The application whose window the user has asked to see, and when.
static CALLED: Mutex<Option<(i32, Instant)>> = Mutex::new(None);

fn called() -> MutexGuard<'static, Option<(i32, Instant)>> {
    CALLED.lock().unwrap_or_else(|e| e.into_inner())
}
/// The user wants to see the window of the agent, so it may come to the front
/// and stay there.
pub fn let_come(pid: i32) {
    *called() = Some((pid, Instant::now()));
}
/// Takes that back.
pub fn forget_call(pid: i32) {
    called().take_if(|(of, _)| *of == pid);
}
/// Takes it back as soon as they have looked and left again. No guard runs
/// between two calls, and the next call must not find an old permission.
pub fn until_left(pid: i32) {
    let mut came = false;
    while is_called(pid) {
        match direct::front_pid() {
            Some(front) if front == pid => came = true,
            Some(_) if came => return forget_call(pid),
            _ => {}
        }
        sleep(Duration::from_millis(5));
    }
}
fn is_called(pid: i32) -> bool {
    called().is_some_and(|(of, at)| of == pid && within(Some(at), LATE))
}

/// Ends all guards, as the agent is about to bring its window to the front.
pub fn end_all() {
    NEWEST.fetch_add(1, SeqCst);
}

/// It watches until this is dropped, and a little longer.
pub struct Guard(Arc<AtomicBool>);
impl Guard {
    /// `user`: the application that was in front before `pid` was started.
    pub fn start(pid: i32, user: Option<i32>) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let turn = NEWEST.fetch_add(1, SeqCst) + 1;
        spawn(move || {
            // User interactive: on a busy Mac every late millisecond is visible.
            unsafe { pthread_set_qos_class_self_np(0x21, 0) };
            watch(pid, user, turn, &flag);
        });
        Self(done)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
    }
}

#[derive(Debug, PartialEq)]
enum Next {
    /// Everything is as it should be.
    Nothing,
    /// An application has activated itself.
    GiveBack(i32),
    /// It has only come above the window of the user, who still has the keyboard.
    Raise(i32),
}

/// Whether the user went to an application themselves.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Went {
    Yes,
    /// They did something in another application that has opened this one.
    Opened,
    /// The same, but the agent did something too.
    Maybe,
    /// Neither did anything, as far as is known. A swipe on the trackpad to
    /// another desktop looks like this.
    Odd,
    No,
}

struct Front {
    target: i32,
    /// The application that was in front the last time.
    last: Option<i32>,
    /// How often the target came right after something the user did.
    tries: u8,
    /// The application the user works in. It changes with them.
    user: Option<i32>,
    /// Other applications that have been sent back once. One that comes again is
    /// wanted there.
    sent_back: Vec<(i32, Instant)>,
}
impl Front {
    /// `above`: whether a window of the target lies above theirs.
    fn decide(
        &mut self,
        front: Option<i32>,
        went: impl Fn(i32) -> Went,
        above: impl Fn(i32) -> bool,
    ) -> Next {
        let Some(front) = front else {
            return Next::Nothing;
        };
        let has_come = self.last.replace(front) != Some(front);
        if front == self.target {
            // They have come to look, and may stay. Who tries it a third time
            // means it.
            if self.user.is_some() {
                let went = went(front);
                if matches!(went, Went::Maybe | Went::Odd) && has_come {
                    self.tries += 1;
                }
                if matches!(went, Went::Yes | Went::Opened) || self.tries > 2 {
                    self.user = None;
                    self.tries = 0;
                }
            }
            return self.user.map_or(Next::Nothing, Next::GiveBack);
        }
        if let Some(user) = self.user.filter(|user| *user != front) {
            let known = self.sent_back.iter().find(|(pid, _)| *pid == front);
            // It takes several looks until it is gone.
            let may_leave = known.is_none_or(|(_, at)| !has_come && within(Some(*at), LEAVES));
            if may_leave && went(front) == Went::No {
                if known.is_none() {
                    self.sent_back.push((front, Instant::now()));
                }
                return Next::GiveBack(user);
            }
        }
        self.user = Some(front);
        // On their way there, for example with the Dock, its window rises a moment
        // before the application is in front. It has to stay above then.
        match above(front) && went(self.target) != Went::Yes {
            true => Next::Raise(front),
            false => Next::Nothing,
        }
    }
}

/// An ordinary application, no launcher, dock or question of macOS.
fn is_regular(pid: i32) -> Option<bool> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    Some(app.activationPolicy() == NSApplicationActivationPolicy::Regular)
}

/// What the user has done lately to go somewhere. Only the real mouse and
/// keyboard count, not what is sent to one process.
#[derive(Default)]
struct Intent {
    /// The last click.
    pressed: Option<Instant>,
    /// The left button is down.
    is_down: bool,
    /// The application under it, and whether it is one for going to others, such
    /// as the Dock.
    click: Option<(Instant, i32, bool)>,
    /// Command-Tab, another desktop, or Return in a launcher.
    switched: Option<Instant>,
    launcher: Option<Instant>,
    /// A key that may make an application open another one.
    key: Option<Instant>,
    /// Return, or a shortcut that opens the chosen file in its application.
    opened: Option<Instant>,
    /// The user was already clicking when this began.
    began: Option<Instant>,
    has_command: bool,
}
impl Intent {
    fn update(&mut self) {
        // The state of the hardware.
        const HARDWARE: i32 = 1;
        const COMMAND: u64 = 0x10_0000;
        const MODIFIERS: u64 = COMMAND | 0x8_0000 | 0x4_0000;
        const TAB: u16 = 48;
        const SPACE: u16 = 49;
        const RETURN: u16 = 36;
        const ENTER: u16 = 76;
        const CONTROL: u64 = 0x4_0000;
        const ARROWS: [u16; 2] = [123, 124];
        let now = Instant::now();
        let is_first = self.began.is_none();
        let start = *self.began.get_or_insert(now);
        let is_down = |key| unsafe { CGEventSourceKeyState(HARDWARE, key) };
        // The listener for the user's input tells every click at once, but it runs
        // only while a window is kept. macOS also tells how long ago the last
        // click was, but half a second late, when they have long been sent back.
        let is_pressed = unsafe { CGEventSourceButtonState(HARDWARE, 0) };
        let was_pressed = std::mem::replace(&mut self.is_down, is_pressed);
        let has_begun = is_pressed && !was_pressed;
        // What an older click was for has usually come by now.
        let counts = |at: Instant| within(Some(at), if at < start { RECENT } else { LATE });
        let heard = owners::last_press().filter(|(at, _)| counts(*at));
        let noticed = || {
            let place = mouse::location().filter(|_| has_begun);
            // One that is down already may have been so for long, as in a drag.
            let at = match is_first {
                true => now.checked_sub(Duration::from_millis(1)).unwrap_or(now),
                false => now,
            };
            place.map(|place| (at, place))
        };
        let is_new = |at: Instant| {
            let apart = |last| at.saturating_duration_since(last) > Duration::from_millis(100);
            self.pressed.is_none_or(apart)
        };
        let press = heard.filter(|(at, _)| is_new(*at)).or_else(noticed);
        if let Some((at, place)) = press.filter(|(at, _)| is_new(*at)) {
            // A button that has been down for long, as in a drag, opens nothing.
            if !is_first || heard.is_some() {
                self.pressed = Some(at);
            }
            let found = cover::window_at(place);
            let click = found.map(|w| (at, w.pid, is_regular(w.pid) == Some(false)));
            // What was clicked before this began may be closed by now, and another
            // window be there. The Dock stays.
            let is_sure = self.began.is_some_and(|began| at >= began);
            self.click = click.filter(|(_, _, leads)| is_sure || *leads);
        }
        let flags = unsafe { CGEventSourceFlagsState(HARDWARE) };
        let has_command = flags & COMMAND != 0;
        self.has_command = has_command;
        // O and the arrow down.
        if has_command && [31, 125].into_iter().any(is_down) {
            self.opened = Some(now);
        }
        if has_command {
            self.key = Some(now);
            // The application comes only when Command is released.
            let goes_on = within(self.switched, 100);
            if is_down(TAB) || goes_on {
                self.switched = Some(now);
            }
        }
        if flags & CONTROL != 0 && ARROWS.into_iter().any(is_down) {
            self.switched = Some(now);
        }
        if flags & MODIFIERS != 0 && is_down(SPACE) {
            self.launcher = Some(now);
        }
        if is_down(RETURN) || is_down(ENTER) {
            self.key = Some(now);
            self.opened = Some(now);
            if within(self.launcher, 20_000) {
                self.switched = Some(now);
                self.launcher = None;
            }
        }
    }

    /// They are in another application now. The way there is no reason for the
    /// target to come as well.
    fn arrived(&mut self) {
        // With Command still down they are on the way to the next one.
        if !(self.has_command && within(self.switched, 100)) {
            self.switched = None;
        }
        self.click.take_if(|(_, _, leads)| *leads);
        owners::forget_press();
    }

    /// Whether that is why this application is in front. `was_held`: whether a
    /// click never reached what was under it. `is_busy`: whether the agent has
    /// just done something too.
    fn explains(
        &self,
        front: i32,
        target: i32,
        was_held: impl Fn(Instant) -> bool,
        is_busy: impl Fn() -> bool,
    ) -> Went {
        let clicked = |(at, pid, leads): (Instant, i32, bool)| {
            within(Some(at), LATE) && (pid == front || leads) && !was_held(at)
        };
        if within(self.switched, LATE) || self.click.is_some_and(clicked) {
            return Went::Yes;
        }
        // Such as a click on a link.
        let is_sure = |at: &Instant| self.began.is_some_and(|began| *at >= began);
        let pressed = self.pressed.filter(|at| !was_held(*at));
        // A click from just before counts for an application that is on its way, but
        // is no reason for the target to come.
        if front != target {
            return if within(self.key, LATE) || within(pressed, LATE) {
                Went::Yes
            } else {
                Went::No
            };
        }
        let acted = within(self.opened, 1000) || within(pressed.filter(is_sure), 1000);
        match (acted, is_busy()) {
            (true, false) => Went::Opened,
            (true, true) => Went::Maybe,
            (false, false) => Went::Odd,
            (false, true) => Went::No,
        }
    }
}
fn within(at: Option<Instant>, ms: u64) -> bool {
    at.is_some_and(|at| at.elapsed() < Duration::from_millis(ms))
}

/// The application the user was in before the click that may still lead them on.
/// They may have arrived already when the guard begins.
fn started_in(press: Option<(Instant, i32)>, now: Option<i32>) -> Option<i32> {
    let recent = press.filter(|(at, _)| within(Some(*at), RECENT));
    recent.map(|(_, from)| from).or(now)
}

fn watch(pid: i32, before: Option<i32>, turn: u64, done: &AtomicBool) {
    let mut front = Front {
        target: pid,
        last: None,
        tries: 0,
        user: before.filter(|user| *user != pid),
        sent_back: vec![],
    };
    let mut intent = Intent::default();
    // The application the user is in.
    let mut place = started_in(owners::press_from(), before);
    let mut ends: Option<Instant> = None;
    let mut last = None;
    while ends.is_none_or(|end| Instant::now() < end) && NEWEST.load(SeqCst) == turn {
        intent.update();
        // A password question of macOS has to stay in front.
        let went = |front| match front != pid && is_regular(front) != Some(true) {
            true => Went::Yes,
            false if front == pid && is_called(pid) => Went::Yes,
            false => intent.explains(front, pid, owners::was_held, owners::is_agent_busy),
        };
        let above = |user| ax::is_above(pid, user);
        let now = direct::front_pid();
        // They have looked and left again.
        if last == Some(pid) && now.is_some_and(|front| front != pid) {
            forget_call(pid);
        }
        // A window that opens now may be a file of theirs.
        if now == Some(pid) && last != now && matches!(went(pid), Went::Opened | Went::Maybe) {
            owners::come(pid);
        }
        last = now;
        let next = front.decide(now, went, above);
        if !matches!(next, Next::GiveBack(_)) {
            // A launcher that opens and closes again leads nowhere yet.
            let is_other = |f: &i32| Some(*f) != place && is_regular(*f) == Some(true);
            if let Some(front) = now.filter(is_other) {
                if front != pid {
                    intent.arrived();
                }
                place = Some(front);
            }
        }
        match next {
            Next::Nothing => {}
            Next::GiveBack(user) => {
                // A launcher may have no window to go back to.
                let mut back = [Some(user), place.filter(|p| *p != pid)]
                    .into_iter()
                    .flatten();
                let found = back.find_map(|pid| Some((pid, ax::top_window(pid)?)));
                if let Some((user, window)) = found {
                    direct::give_front(user, window);
                }
            }
            Next::Raise(user) => ax::raise_top(user),
        }
        if ends.is_none() && done.load(SeqCst) {
            ends = Some(Instant::now() + AFTERWARDS);
        }
        sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const APP: i32 = 7;
    const USER: i32 = 3;
    const THIRD: i32 = 4;
    fn front(user: Option<i32>) -> Front {
        Front {
            target: APP,
            last: None,
            tries: 0,
            user,
            sent_back: vec![],
        }
    }
    fn next(state: &mut Front, front: i32, went: bool, above: bool) -> Next {
        let went = if went { Went::Yes } else { Went::No };
        state.decide(Some(front), |_| went, |_| above)
    }

    #[test]
    fn an_application_that_activates_itself_is_sent_back() {
        let mut state = front(None);
        assert_eq!(next(&mut state, USER, false, false), Next::Nothing);
        assert_eq!(next(&mut state, APP, false, true), Next::GiveBack(USER));
        assert_eq!(next(&mut state, USER, false, true), Next::Raise(USER));
    }
    #[test]
    fn a_window_that_rises_on_their_way_there_stays_above() {
        let mut state = front(Some(USER));
        // The Dock was clicked, and the user is still counted as in front.
        assert_eq!(next(&mut state, USER, true, true), Next::Nothing);
        assert_eq!(next(&mut state, APP, true, true), Next::Nothing);
        assert_eq!(next(&mut state, APP, false, true), Next::Nothing);
    }
    #[test]
    fn who_is_slow_to_leave_is_not_taken_for_the_user() {
        let mut state = front(Some(USER));
        assert_eq!(next(&mut state, THIRD, false, false), Next::GiveBack(USER));
        assert_eq!(next(&mut state, THIRD, false, false), Next::GiveBack(USER));
        assert_eq!(next(&mut state, USER, false, false), Next::Nothing);
        assert_eq!(state.user, Some(USER));
    }
    #[test]
    fn a_click_just_before_tells_where_they_came_from() {
        let now = Instant::now();
        let old = now - Duration::from_millis(RECENT + 500);
        assert_eq!(started_in(Some((now, THIRD)), Some(USER)), Some(THIRD));
        assert_eq!(started_in(Some((old, THIRD)), Some(USER)), Some(USER));
        assert_eq!(started_in(None, Some(USER)), Some(USER));
    }
    #[test]
    fn the_way_to_one_application_does_not_let_another_come() {
        let mut intent = Intent {
            switched: Some(Instant::now()),
            click: Some((Instant::now(), 9, true)),
            ..Intent::default()
        };
        let why = |intent: &Intent| intent.explains(APP, APP, |_| false, || true);
        assert_eq!(why(&intent), Went::Yes);
        intent.has_command = true;
        intent.arrived();
        assert_eq!(why(&intent), Went::Yes, "still choosing the next one");
        intent.has_command = false;
        intent.arrived();
        assert_eq!(why(&intent), Went::No);
        // A click into a window of the application itself still counts.
        intent.click = Some((Instant::now(), APP, false));
        intent.arrived();
        assert_eq!(why(&intent), Went::Yes);
    }
    #[test]
    fn only_the_window_they_asked_for_may_come() {
        assert!(!is_called(APP));
        let_come(APP);
        assert!(is_called(APP) && !is_called(THIRD));
    }
    #[test]
    fn a_user_who_goes_there_may_stay() {
        let mut state = front(Some(USER));
        assert_eq!(next(&mut state, APP, true, true), Next::Nothing);
        // Also long after the click.
        assert_eq!(next(&mut state, APP, false, true), Next::Nothing);
        // They have left again, so it is guarded again.
        assert_eq!(next(&mut state, THIRD, true, false), Next::Nothing);
        assert_eq!(next(&mut state, APP, false, true), Next::GiveBack(THIRD));
    }
    #[test]
    fn who_was_there_from_the_beginning_stays() {
        assert_eq!(next(&mut front(None), APP, false, true), Next::Nothing);
    }
    #[test]
    fn another_application_is_sent_back_only_once() {
        let mut state = front(Some(USER));
        assert_eq!(next(&mut state, THIRD, false, false), Next::GiveBack(USER));
        assert_eq!(next(&mut state, USER, false, false), Next::Nothing);
        assert_eq!(next(&mut state, THIRD, false, false), Next::Nothing);
        assert_eq!(state.user, Some(THIRD));
    }
    #[test]
    fn who_tries_a_third_time_may_stay() {
        let mut state = front(Some(USER));
        let mut come = || {
            state.decide(Some(USER), |_| Went::No, |_| false);
            // It takes several looks until it is gone.
            state.decide(Some(APP), |_| Went::Maybe, |_| false);
            state.decide(Some(APP), |_| Went::Maybe, |_| false)
        };
        assert_eq!(come(), Next::GiveBack(USER));
        assert_eq!(come(), Next::GiveBack(USER));
        assert_eq!(come(), Next::Nothing);
    }
    #[test]
    fn only_what_leads_there_explains_a_change() {
        let now = Instant::now();
        let click = |pid, leads| Intent {
            click: Some((now, pid, leads)),
            pressed: Some(now),
            began: Some(now),
            ..Intent::default()
        };
        let why = |intent: Intent, front, was_held, is_busy| {
            intent.explains(front, APP, |_| was_held, || is_busy)
        };
        assert_eq!(why(click(APP, false), APP, false, true), Went::Yes);
        assert_eq!(why(click(99, true), APP, false, true), Went::Yes, "Dock");
        assert_eq!(why(click(USER, false), THIRD, false, true), Went::Yes);
        // A link in their own window, or a step of the agent.
        assert_eq!(why(click(USER, false), APP, false, false), Went::Opened);
        assert_eq!(why(click(USER, false), APP, false, true), Went::Maybe);
        // The click was on the window of the agent and held back.
        assert_eq!(why(click(APP, false), APP, true, true), Went::No);
        assert_eq!(why(Intent::default(), APP, false, false), Went::Odd);
        assert_eq!(why(Intent::default(), THIRD, false, false), Went::No);
        // Just before the guard began: a link they have clicked still opens.
        let early = || Intent {
            pressed: Some(Instant::now()),
            began: Some(Instant::now() + Duration::from_millis(1)),
            ..Intent::default()
        };
        assert_eq!(why(early(), THIRD, false, true), Went::Yes);
        assert_eq!(why(early(), APP, false, true), Went::No);
    }
}
