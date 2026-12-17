//! Keeps the user's input out of the windows the agent works in.
//!
//! A click or a key of the user in the middle of its steps would end up among
//! them. So what they click, scroll or type there reaches nothing as long as
//! the agent works. Every other window, the Dock, the menu bar and the button
//! of Cursorious stay theirs, and Escape pressed twice still stops the agent.
//!
//! The input is held back by an event listener of this process. If the process
//! ends in any way, macOS removes the listener. If the list of windows gets
//! old, because an application does not answer, the input passes as well.
use crate::{ax, mouse, show, stop, watch};
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        Mutex, MutexGuard,
    },
    thread::spawn,
    time::{Duration, Instant},
};

/// What belongs to the agent at the moment.
#[derive(Clone)]
pub struct Claim {
    /// Application and window, for all the windows of this work.
    pub windows: Vec<(i32, u32)>,
    /// The application it works in, and the windows it had before. A new one is
    /// a dialog of the agent.
    pub opens: Option<(i32, Vec<u32>)>,
    /// The application whose claimed window has the keyboard. `None` while a
    /// password field has it, as only the user fills those.
    pub keyboard: Option<i32>,
}
impl Claim {
    pub fn holds(&self, pid: i32, window: u32) -> bool {
        self.windows.contains(&(pid, window))
            || matches!(&self.opens, Some((app, known)) if *app == pid && !known.contains(&window))
    }
}

/// Older than this it proves nothing. It is renewed several times a second.
const FRESH: Duration = Duration::from_millis(1500);
static CLAIM: Mutex<Option<(Claim, Instant)>> = Mutex::new(None);
static LISTENS: AtomicBool = AtomicBool::new(false);
/// The kinds of mouse buttons whose press was held back. Their release must not
/// arrive alone either.
static HELD: AtomicU32 = AtomicU32::new(0);

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `None` gives everything back at once.
pub fn set(claim: Option<Claim>) {
    let wanted = claim.is_some();
    *guard(&CLAIM) = claim.map(|c| (c, Instant::now()));
    if wanted && !LISTENS.swap(true, SeqCst) {
        spawn(listen);
    }
}

fn claim() -> Option<Claim> {
    let (claim, at) = guard(&CLAIM).clone()?;
    (at.elapsed() < FRESH).then_some(claim)
}

type Ref = *mut c_void;
type Callback = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events: u64,
        callback: Callback,
        info: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopDefaultMode: Ref;
    fn CFMachPortCreateRunLoopSource(alloc: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRunInMode(mode: Ref, seconds: f64, once: u8) -> i32;
    fn CFRelease(value: *const c_void);
}

const KEY_DOWN: u32 = 10;
const SCROLL: u32 = 22;
/// Press, release and drag of the left, the right and any other button.
const BUTTON_EVENTS: [[u32; 3]; 3] = [[1, 2, 6], [3, 4, 7], [25, 26, 27]];
const SENDER: u32 = 41;
const KEY_CODE: u32 = 9;
const IS_REPEAT: u32 = 8;
const ESCAPE: i64 = 53;
const DISABLED: [u32; 2] = [0xFFFF_FFFE, 0xFFFF_FFFF];

/// Keys for macOS itself: other applications, Spotlight, desktops, pictures of
/// the screen, and the window for forcing an application to quit.
fn is_for_system(code: i64, flags: u64) -> bool {
    const SHIFT: u64 = 0x2_0000;
    const CONTROL: u64 = 0x4_0000;
    const OPTION: u64 = 0x8_0000;
    const COMMAND: u64 = 0x10_0000;
    let has = |flag| flags & flag != 0;
    match code {
        // Tab and Space.
        48 | 49 => has(COMMAND),
        // The arrows.
        123..=126 => has(CONTROL),
        // 3, 4 and 5.
        20 | 21 | 23 => has(COMMAND) && has(SHIFT),
        ESCAPE => has(COMMAND) && has(OPTION),
        _ => false,
    }
}

/// Whether an event is held back. `claimed` is asked only when it matters.
fn is_held(kind: u32, claimed: impl FnOnce() -> bool, held: &AtomicU32) -> bool {
    for (i, [press, release, drag]) in BUTTON_EVENTS.into_iter().enumerate() {
        let bit = 1 << i;
        if kind == press {
            let holds = claimed();
            match holds {
                true => held.fetch_or(bit, SeqCst),
                false => held.fetch_and(!bit, SeqCst),
            };
            return holds;
        }
        if kind == release {
            return held.fetch_and(!bit, SeqCst) & bit != 0;
        }
        if kind == drag {
            return held.load(SeqCst) & bit != 0;
        }
    }
    matches!(kind, KEY_DOWN | SCROLL) && claimed()
}

/// The claimed window a click at this point would reach.
fn window_at(claim: &Claim, at: (f64, f64)) -> Option<(i32, u32)> {
    let (pid, window) = ax::window_at(at.0, at.1, show::panel())?;
    claim.holds(pid, window).then_some((pid, window))
}

/// `info` points to the listener, which is set right after it was created.
extern "C" fn on_event(_proxy: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    unsafe {
        if DISABLED.contains(&kind) {
            let tap = (*info.cast::<AtomicU64>()).load(SeqCst) as Ref;
            if !tap.is_null() {
                CGEventTapEnable(tap, true);
            }
            return event;
        }
        if CGEventGetIntegerValueField(event, SENDER) == i64::from(std::process::id()) {
            return event;
        }
        let code = CGEventGetIntegerValueField(event, KEY_CODE);
        let mut reached = None;
        let claimed = || {
            let Some(claim) = claim() else { return false };
            if kind == KEY_DOWN {
                return !is_for_system(code, CGEventGetFlags(event))
                    && claim.keyboard.is_some_and(ax::has_focus);
            }
            reached = window_at(&claim, mouse::place(event));
            reached.is_some()
        };
        if !is_held(kind, claimed, &HELD) {
            return event;
        }
        if kind == KEY_DOWN {
            if CGEventGetIntegerValueField(event, IS_REPEAT) == 0 {
                // The listener for Escape does not hear of it.
                if code == ESCAPE && stop::escape_pressed() {
                    eprintln!("Stopped with a double Escape.");
                } else if code != ESCAPE {
                    watch::warn();
                }
            }
        } else if let (Some((pid, window)), true) = (reached, kind != SCROLL) {
            // They may still look at it.
            watch::warn();
            if !ax::has_focus(pid) {
                watch::visit_window(pid, Some(window));
            }
        }
        ptr::null_mut()
    }
}

/// Runs on a thread of its own, so that a busy application holds up nothing.
fn listen() {
    let kinds = BUTTON_EVENTS
        .into_iter()
        .flatten()
        .chain([KEY_DOWN, SCROLL]);
    let events = kinds.fold(0u64, |mask, kind| mask | 1 << kind);
    let own = AtomicU64::new(0);
    unsafe {
        // The session, first in line, and allowed to hold events back.
        let info = (&own as *const AtomicU64).cast_mut().cast();
        let tap = CGEventTapCreate(1, 0, 0, events, on_event, info);
        if tap.is_null() {
            eprintln!("The windows of the agent could not be kept for it.");
            LISTENS.store(false, SeqCst);
            return;
        }
        own.store(tap as u64, SeqCst);
        let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        let mut free_since: Option<Instant> = None;
        loop {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0);
            let state = guard(&CLAIM);
            if state.is_some() {
                free_since = None;
                continue;
            }
            // A button that is still down is waited for, but not for long.
            let since = *free_since.get_or_insert_with(Instant::now);
            if HELD.load(SeqCst) == 0 || since.elapsed() > Duration::from_secs(2) {
                HELD.store(0, SeqCst);
                // While nobody can make a new claim.
                LISTENS.store(false, SeqCst);
                break;
            }
        }
        CGEventTapEnable(tap, false);
        CFMachPortInvalidate(tap);
        CFRelease(source);
        CFRelease(tap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_release_is_held_back_only_with_its_press() {
        let held = AtomicU32::new(0);
        // Pressed before the window was claimed.
        assert!(!is_held(2, || true, &held));
        assert!(is_held(1, || true, &held));
        assert!(is_held(6, || false, &held), "dragged out of the window");
        assert!(is_held(2, || false, &held), "free in the meantime");
        assert!(!is_held(1, || false, &held));
        assert!(!is_held(6, || true, &held), "dragged into the window");
        assert!(!is_held(2, || true, &held));
    }
    #[test]
    fn only_input_for_a_claimed_window_is_held_back() {
        let held = AtomicU32::new(0);
        assert!(is_held(KEY_DOWN, || true, &held));
        assert!(!is_held(KEY_DOWN, || false, &held));
        assert!(is_held(SCROLL, || true, &held));
        assert!(!is_held(5, || true, &held), "the pointer moves");
        assert!(!is_held(11, || true, &held), "a key is released");
    }
    #[test]
    fn the_windows_of_the_work_and_its_dialogs_are_claimed() {
        let claim = Claim {
            windows: vec![(7, 70), (8, 80)],
            opens: Some((7, vec![70, 71])),
            keyboard: None,
        };
        assert!(claim.holds(7, 70) && claim.holds(8, 80));
        assert!(!claim.holds(7, 71), "another document of the user");
        assert!(claim.holds(7, 72), "a dialog that has just opened");
        assert!(!claim.holds(8, 81) && !claim.holds(9, 70));
    }
    #[test]
    fn keys_for_macos_pass() {
        assert!(is_for_system(48, 0x10_0000), "Command-Tab");
        assert!(!is_for_system(48, 0), "Tab");
        assert!(!is_for_system(13, 0x10_0000), "Command-W");
        assert!(is_for_system(21, 0x12_0000), "a picture of the screen");
    }
}
