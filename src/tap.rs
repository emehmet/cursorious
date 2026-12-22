//! Listens to the user's clicks and keys and can hold them back. It keeps
//! nothing. If this process ends in any way, macOS removes the listener.
use crate::mouse;
use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst},
    time::{Duration, Instant},
};

pub type Ref = *mut c_void;
pub type Callback = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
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

pub const LEFT_DOWN: u32 = 1;
pub const KEY_DOWN: u32 = 10;
pub const SCROLL: u32 = 22;
const MOVED: u32 = 5;
/// Press, release and drag of the left, the right and any other button.
const BUTTON_EVENTS: [[u32; 3]; 3] = [[LEFT_DOWN, 2, 6], [3, 4, 7], [25, 26, 27]];
const SENDER: u32 = 41;
pub const KEY_CODE: u32 = 9;
const IS_REPEAT: u32 = 8;
pub const ESCAPE: i64 = 53;
const DISABLED: [u32; 2] = [0xFFFF_FFFE, 0xFFFF_FFFF];

/// Whether this is an event of the user. `info` points to the listener, which
/// is set right after it was created.
pub fn is_of_user(kind: u32, event: Ref, info: Ref) -> bool {
    unsafe {
        if DISABLED.contains(&kind) {
            let tap = (*info.cast::<AtomicU64>()).load(SeqCst) as Ref;
            if !tap.is_null() {
                CGEventTapEnable(tap, true);
            }
            return false;
        }
        CGEventGetIntegerValueField(event, SENDER) != i64::from(std::process::id())
    }
}
/// The pointer moves, with or without a button.
pub fn is_move(kind: u32) -> bool {
    kind == MOVED || BUTTON_EVENTS.iter().any(|[.., drag]| *drag == kind)
}
pub fn is_press(kind: u32) -> bool {
    BUTTON_EVENTS.iter().any(|[press, ..]| *press == kind)
}
pub fn key_code(event: Ref) -> i64 {
    unsafe { CGEventGetIntegerValueField(event, KEY_CODE) }
}
pub fn is_repeat(event: Ref) -> bool {
    unsafe { CGEventGetIntegerValueField(event, IS_REPEAT) != 0 }
}
pub fn flags(event: Ref) -> u64 {
    unsafe { CGEventGetFlags(event) }
}

/// Whether an event is held back. `claimed` is asked only when it matters.
pub fn is_held(kind: u32, claimed: impl FnOnce() -> bool, held: &AtomicU32) -> bool {
    if is_move(kind) && mouse::is_in_use() {
        return true;
    }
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

/// Runs on a thread of its own, so that a busy application holds up nothing.
/// `ready` hears whether it listens. Once `is_over` says yes, a mouse button that
/// is still down is waited for, but not for long. Then `ends` has the last word.
pub fn listen(
    on_event: Callback,
    held: &AtomicU32,
    ready: impl FnOnce(bool),
    mut is_over: impl FnMut() -> bool,
    mut ends: impl FnMut() -> bool,
) {
    let kinds = BUTTON_EVENTS
        .into_iter()
        .flatten()
        .chain([KEY_DOWN, SCROLL, MOVED]);
    let events = kinds.fold(0u64, |mask, kind| mask | 1 << kind);
    let own = AtomicU64::new(0);
    unsafe {
        // The session, first in line, and allowed to hold events back.
        let info = (&own as *const AtomicU64).cast_mut().cast();
        let tap = CGEventTapCreate(1, 0, 0, events, on_event, info);
        if tap.is_null() {
            return ready(false);
        }
        own.store(tap as u64, SeqCst);
        let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        ready(true);
        let mut free_since: Option<Instant> = None;
        loop {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0);
            if !is_over() {
                free_since = None;
                continue;
            }
            let since = *free_since.get_or_insert_with(Instant::now);
            let waited = since.elapsed() > Duration::from_secs(2);
            if (held.load(SeqCst) == 0 || waited) && ends() {
                held.store(0, SeqCst);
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
}
