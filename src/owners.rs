//! Which windows of an application the agent works in and which are the user's,
//! while both use the same application.
//!
//! It is decided once for every window, when it is first seen, and then stays,
//! whoever goes where later. Nothing here asks an application, so the listener
//! for input may wait for it.
use crate::direct;
use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Owner {
    Agent,
    User,
    /// Both did something just before it opened. Nobody is kept out of it, and
    /// the agent does not go on until it has said which window it means.
    Unclear,
}

/// The window with the keyboard inside its application.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub number: u32,
    /// The window that this one is a sheet of.
    pub parent: Option<u32>,
    /// An ordinary window, such as a document. No dialog.
    pub is_plain: bool,
    /// Whether the application is the one the user sees in front.
    pub in_front: bool,
}

/// What was going on when a window was first seen.
#[derive(Clone, Copy, Default)]
struct Moment {
    /// When the user last clicked or pressed a key that may open something, and
    /// it was not held back.
    acted: Option<Instant>,
    /// When the application last came to the front because of something the user
    /// did in another one, such as opening a file.
    came: Option<Instant>,
    /// The agent is in the middle of its steps or has just finished them.
    is_busy: bool,
}

struct Owners {
    pid: i32,
    /// The one the agent has come to last is at the end.
    agent: Vec<u32>,
    user: Vec<u32>,
    unclear: Vec<u32>,
    /// Decided only a moment ago.
    fresh: Vec<(u32, Instant)>,
    /// The owner of the window that had the keyboard before.
    focus: Option<Owner>,
    /// The application was already in front before.
    was_in_front: bool,
    /// When the last step of the agent began.
    step: Option<Instant>,
    came: Option<Instant>,
}

fn within(at: Option<Instant>, ms: u64) -> bool {
    at.is_some_and(|at| at.elapsed() < Duration::from_millis(ms))
}

impl Owners {
    fn owner(&self, number: u32) -> Option<Owner> {
        let lists = [
            (&self.agent, Owner::Agent),
            (&self.user, Owner::User),
            (&self.unclear, Owner::Unclear),
        ];
        let found = lists.into_iter().find(|(list, _)| list.contains(&number));
        found.map(|(_, owner)| owner)
    }

    fn see(&mut self, seen: Seen, now: Moment) -> Owner {
        // An application may come to the front by itself for a moment.
        let stays = seen.in_front && self.was_in_front;
        let has_come = seen.in_front && !self.was_in_front;
        self.was_in_front = seen.in_front;
        let of_parent = || seen.parent.and_then(|n| self.owner(n));
        let known = self.owner(seen.number);
        let owner = known.or_else(of_parent).unwrap_or_else(|| {
            // A large file takes a while. It may ask something first, which is not
            // from a step that began before the user opened the file.
            const LOADING: u64 = 15_000;
            let is_beside = stays && self.focus.is_some_and(|o| o != Owner::Agent);
            let is_file = within(now.came, LOADING) && (seen.is_plain || self.step < now.came)
                || seen.is_plain && is_beside && within(now.acted, LOADING);
            let opened = is_file || (stays && within(now.acted, 2000));
            // Nothing of the agent is under way.
            let alone = !now.is_busy && seen.in_front;
            let theirs = self.focus == Some(Owner::User)
                || has_come
                || (within(now.acted, 5000) && self.step < now.acted);
            match (opened || (alone && theirs), now.is_busy) {
                (false, _) => Owner::Agent,
                (true, false) => Owner::User,
                (true, true) => Owner::Unclear,
            }
        });
        if known.is_none() {
            match owner {
                Owner::Agent => {}
                Owner::User => self.user.push(seen.number),
                Owner::Unclear => self.unclear.push(seen.number),
            }
            if seen.is_plain && seen.parent.is_none() {
                self.fresh.push((seen.number, Instant::now()));
                // Several files may open together, but no later ones.
                self.came = self.came.filter(|at| within(Some(*at), 1500));
            }
        }
        if owner == Owner::Agent {
            // A sheet closes, and the agent goes on in its window.
            let parent = seen.parent.filter(|n| self.agent.contains(n));
            for number in parent.into_iter().chain([seen.number]) {
                self.agent.retain(|n| *n != number);
                self.agent.push(number);
            }
        }
        self.focus = Some(owner);
        owner
    }

    /// The user did something in another application, and this one came to the
    /// front. Its window may have been there a moment earlier.
    fn come(&mut self) {
        self.came = Some(Instant::now());
        for (number, at) in std::mem::take(&mut self.fresh) {
            if within(Some(at), 1000) && self.agent.contains(&number) {
                self.agent.retain(|n| *n != number);
                self.unclear.push(number);
            }
        }
    }

    fn adopt(&mut self, number: u32) {
        self.user.retain(|n| *n != number);
        self.unclear.retain(|n| *n != number);
        if !self.agent.contains(&number) {
            self.agent.push(number);
        }
    }
}

static ALL: Mutex<Vec<Owners>> = Mutex::new(Vec::new());

#[derive(Default)]
struct Input {
    /// The last click of the user that went through, or key that may open
    /// something, and the last click held back.
    passed: Option<Instant>,
    held: Option<Instant>,
    /// The last of both, and where it was.
    press: Option<(Instant, (f64, f64))>,
    /// The application that was in front at that moment.
    from: Option<i32>,
    /// Calls whose steps run now, and when the last one ended.
    calls: usize,
    ended: Option<Instant>,
}
static INPUT: Mutex<Input> = Mutex::new(Input {
    passed: None,
    held: None,
    press: None,
    from: None,
    calls: 0,
    ended: None,
});

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
fn of<T>(pid: i32, read: impl FnOnce(&mut Owners) -> T) -> Option<T> {
    lock(&ALL).iter_mut().find(|o| o.pid == pid).map(read)
}

/// A call begins. `focused` has the keyboard inside the application.
pub fn begin(pid: i32, agent: Vec<u32>, user: Vec<u32>, focused: Option<u32>, in_front: bool) {
    let mut all = lock(&ALL);
    // A file that the user has opened may still be loading.
    let came = all.iter().find(|o| o.pid == pid).and_then(|o| o.came);
    let mut owners = Owners {
        pid,
        agent,
        user,
        unclear: vec![],
        fresh: vec![],
        focus: None,
        was_in_front: in_front,
        step: None,
        came,
    };
    owners.focus = focused.and_then(|n| owners.owner(n));
    all.retain(|o| o.pid != pid);
    // Applications that were left long ago.
    if all.len() >= 8 {
        all.remove(0);
    }
    all.push(owners);
}

pub fn owner(pid: i32, number: u32) -> Option<Owner> {
    of(pid, |o| o.owner(number)).flatten()
}
/// `None` when no call has begun in that application.
pub fn see(pid: i32, seen: Seen) -> Option<Owner> {
    let is_busy = is_agent_busy();
    let acted = lock(&INPUT).passed;
    of(pid, |o| {
        let came = o.came;
        o.see(
            seen,
            Moment {
                acted,
                came,
                is_busy,
            },
        )
    })
}
/// The application came to the front because of something the user did in
/// another one.
pub fn come(pid: i32) {
    of(pid, Owners::come);
}
/// A window that may be the user's, although the agent was at work.
pub fn unclear(pid: i32) -> Option<u32> {
    of(pid, |o| o.unclear.last().copied()).flatten()
}
/// The user is in another application.
pub fn away(pid: i32) {
    of(pid, |o| o.was_in_front = false);
}
/// The agent goes on in this window.
pub fn adopt(pid: i32, number: u32) {
    of(pid, |o| o.adopt(number));
}
/// The windows of the agent. The one it has come to last is at the end.
pub fn of_agent(pid: i32) -> Vec<u32> {
    of(pid, |o| o.agent.clone()).unwrap_or_default()
}

/// A step begins that may open something.
pub fn step(pid: i32) {
    of(pid, |o| o.step = Some(Instant::now()));
}
/// Lasts from the first such step to the end of the call. What a step has begun
/// may still go on while the agent waits.
pub struct Work(());
impl Work {
    pub fn start() -> Self {
        lock(&INPUT).calls += 1;
        Self(())
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        let mut input = lock(&INPUT);
        input.calls = input.calls.saturating_sub(1);
        input.ended = Some(Instant::now());
    }
}
/// How many of these there are.
#[cfg(test)]
pub fn works() -> usize {
    lock(&INPUT).calls
}
/// Whether steps run or have just ended, so that an application may react to them.
pub fn is_agent_busy() -> bool {
    let input = lock(&INPUT);
    let lately = |at: Instant| at.elapsed() < Duration::from_millis(1500);
    input.calls > 0 || input.ended.is_some_and(lately)
}

/// The user has pressed a key that may open something.
pub fn key_passed() {
    lock(&INPUT).passed = Some(Instant::now());
}
/// The user has clicked at that point.
pub fn pressed(is_held: bool, at: (f64, f64)) {
    let from = direct::front_pid();
    let mut input = lock(&INPUT);
    input.from = from;
    let now = Instant::now();
    input.press = Some((now, at));
    match is_held {
        true => input.held = Some(now),
        false => input.passed = Some(now),
    }
}
/// What it was for has happened.
pub fn forget_press() {
    lock(&INPUT).press = None;
}
pub fn last_press() -> Option<(Instant, (f64, f64))> {
    lock(&INPUT).press
}
/// When that was, and which application was in front then.
pub fn press_from() -> Option<(Instant, i32)> {
    let input = lock(&INPUT);
    Some((input.press?.0, input.from?))
}
/// Whether the click at that moment was held back.
pub fn was_held(at: Instant) -> bool {
    let near = |held: Instant| {
        let apart = held.max(at).duration_since(held.min(at));
        apart < Duration::from_millis(100)
    };
    lock(&INPUT).held.is_some_and(near)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOCUMENT: u32 = 1;
    const OF_USER: u32 = 2;
    const NEW: u32 = 3;
    const SHEET: u32 = 4;
    fn owners(focus: Owner, was_in_front: bool) -> Owners {
        Owners {
            pid: 7,
            agent: vec![DOCUMENT],
            user: vec![OF_USER],
            unclear: vec![],
            fresh: vec![],
            focus: Some(focus),
            was_in_front,
            step: None,
            came: None,
        }
    }
    fn at(number: u32, in_front: bool) -> Seen {
        Seen {
            number,
            parent: None,
            is_plain: true,
            in_front,
        }
    }
    const QUIET: Moment = Moment {
        acted: None,
        came: None,
        is_busy: false,
    };
    const BUSY: Moment = Moment {
        is_busy: true,
        ..QUIET
    };
    fn acted(moment: Moment) -> Moment {
        Moment {
            acted: Some(Instant::now()),
            ..moment
        }
    }

    #[test]
    fn a_window_keeps_its_owner() {
        // The agent has opened it in the background.
        let mut all = owners(Owner::Agent, false);
        assert_eq!(all.see(at(NEW, false), BUSY), Owner::Agent);
        // The user comes to look.
        assert_eq!(all.see(at(NEW, true), acted(QUIET)), Owner::Agent);
        assert_eq!(all.see(at(OF_USER, true), QUIET), Owner::User);
        assert_eq!(all.agent.last(), Some(&NEW));

        // The user has opened it and leaves.
        let mut all = owners(Owner::User, true);
        assert_eq!(all.see(at(NEW, true), acted(QUIET)), Owner::User);
        assert_eq!(all.see(at(NEW, false), BUSY), Owner::User);
        assert_eq!(all.agent.last(), Some(&DOCUMENT));
    }
    #[test]
    fn a_sheet_belongs_to_its_window() {
        let sheet = |parent| Seen {
            parent: Some(parent),
            ..at(SHEET, true)
        };
        let mut all = owners(Owner::User, true);
        assert_eq!(all.see(sheet(DOCUMENT), acted(BUSY)), Owner::Agent);
        let mut all = owners(Owner::Agent, true);
        assert_eq!(all.see(sheet(OF_USER), BUSY), Owner::User);
        // The agent goes on in the window of its sheet.
        let mut all = owners(Owner::Agent, false);
        all.see(at(NEW, false), BUSY);
        all.see(at(DOCUMENT, false), BUSY);
        all.see(sheet(NEW), BUSY);
        assert_eq!(all.agent, [DOCUMENT, NEW, SHEET]);
    }
    #[test]
    fn what_opens_in_front_is_of_the_one_who_acted() {
        // The agent works in the front window, and nobody has clicked.
        let mut all = owners(Owner::Agent, true);
        assert_eq!(all.see(at(NEW, true), BUSY), Owner::Agent);
        // A dialog that takes its time.
        let mut all = owners(Owner::Agent, true);
        assert_eq!(all.see(at(NEW, true), QUIET), Owner::Agent);
        // The user has chosen New in the menu bar.
        let mut all = owners(Owner::Agent, true);
        assert_eq!(all.see(at(NEW, true), acted(QUIET)), Owner::User);
        // The user only types in their own document meanwhile.
        let mut all = owners(Owner::User, true);
        assert_eq!(all.see(at(NEW, true), BUSY), Owner::Agent);
        // The user comes to a window that nobody has seen yet.
        let mut all = owners(Owner::Agent, false);
        assert_eq!(all.see(at(NEW, true), QUIET), Owner::User);
    }
    #[test]
    fn nothing_is_guessed_when_both_have_acted() {
        let mut all = owners(Owner::User, true);
        assert_eq!(all.see(at(NEW, true), acted(BUSY)), Owner::Unclear);
        assert_eq!(all.owner(NEW), Some(Owner::Unclear));
        assert_eq!(all.agent, [DOCUMENT]);
    }
    #[test]
    fn a_file_the_user_opens_elsewhere_is_not_the_agents() {
        // The application came forward first and was sent back.
        let mut all = owners(Owner::Agent, false);
        all.come();
        let came = all.came;
        assert_eq!(
            all.see(at(NEW, false), Moment { came, ..BUSY }),
            Owner::Unclear
        );
        let mut all = owners(Owner::Agent, false);
        assert_eq!(
            all.see(at(NEW, false), Moment { came, ..QUIET }),
            Owner::User
        );
        // Its window was there first.
        let mut all = owners(Owner::Agent, false);
        assert_eq!(all.see(at(NEW, false), BUSY), Owner::Agent);
        all.come();
        assert_eq!(all.owner(NEW), Some(Owner::Unclear));
        assert_eq!(all.owner(DOCUMENT), Some(Owner::Agent));
    }
    #[test]
    fn a_large_file_takes_a_while() {
        let ago = |ms| Instant::now().checked_sub(Duration::from_millis(ms));
        let slow = Moment {
            came: ago(4000),
            ..BUSY
        };
        let dialog = Seen {
            is_plain: false,
            ..at(SHEET, false)
        };
        let mut all = owners(Owner::Agent, false);
        all.came = slow.came;
        assert_eq!(all.see(dialog, slow), Owner::Unclear, "it asks first");
        assert!(all.came.is_some(), "the file is still to come");
        assert_eq!(all.see(at(NEW, false), slow), Owner::Unclear);
        assert!(all.came.is_none());
        // A dialog of a later step.
        let mut all = owners(Owner::Agent, false);
        all.step = ago(100);
        assert_eq!(all.see(dialog, slow), Owner::Agent);
        let late = Moment {
            came: ago(16_000),
            ..BUSY
        };
        let mut all = owners(Owner::Agent, false);
        assert_eq!(all.see(at(NEW, false), late), Owner::Agent);
        // Opened from their own window of the same application.
        let beside = Moment {
            acted: ago(4000),
            ..BUSY
        };
        let mut all = owners(Owner::User, true);
        assert_eq!(all.see(at(NEW, true), beside), Owner::Unclear);
    }
    #[test]
    fn a_file_may_open_during_the_next_call() {
        const PID: i32 = -7;
        begin(PID, vec![DOCUMENT], vec![], None, false);
        come(PID);
        begin(PID, vec![DOCUMENT], vec![], None, false);
        assert!(of(PID, |o| o.came).flatten().is_some());
    }
    #[test]
    fn clicks_in_another_application_change_nothing() {
        let mut all = owners(Owner::Agent, false);
        assert_eq!(all.see(at(NEW, false), acted(BUSY)), Owner::Agent);
        // It comes to the front by itself for a moment.
        let mut all = owners(Owner::User, false);
        assert_eq!(all.see(at(NEW, true), acted(BUSY)), Owner::Agent);
    }
    #[test]
    fn the_next_window_is_adopted() {
        let mut all = owners(Owner::Agent, false);
        all.adopt(OF_USER);
        assert_eq!(all.owner(OF_USER), Some(Owner::Agent));
    }
}
