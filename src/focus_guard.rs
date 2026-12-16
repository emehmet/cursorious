//! Keeps the user's keyboard focus while a background window starts a drag and
//! drop session. macOS gives the keyboard to the application that drags. This
//! hides the notice from the user's application and hands the focus back.
//!
//! The listener is limited to one kind of event, the notice that an application
//! lost the keyboard focus. It never sees what the user types. The method
//! follows Cua Driver (MIT, Cua AI, Inc.).
use crate::background::find_private;
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::channel,
        Arc, OnceLock,
    },
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

type Ref = *mut c_void;
type Callback = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreateForPid(
        pid: i32,
        place: u32,
        options: u32,
        events: u64,
        callback: Callback,
        info: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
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

/// The only event type that is listened to.
const FOCUS_NOTICE: u32 = 21;
const LOST_KEYBOARD: i64 = 0x4000;

struct Private {
    connection: unsafe extern "C" fn() -> u32,
    steal: unsafe extern "C" fn(u32, u32, *mut i32) -> i32,
    release: unsafe extern "C" fn(i32) -> i32,
}
fn private() -> Option<&'static Private> {
    static FUNCTIONS: OnceLock<Option<Private>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| unsafe {
            Some(Private {
                connection: std::mem::transmute::<Ref, unsafe extern "C" fn() -> u32>(
                    find_private("CGSMainConnectionID")?,
                ),
                steal: std::mem::transmute::<Ref, unsafe extern "C" fn(u32, u32, *mut i32) -> i32>(
                    find_private("SLPSStealKeyFocusReturningID")?,
                ),
                release: std::mem::transmute::<Ref, unsafe extern "C" fn(i32) -> i32>(
                    find_private("SLPSReleaseKeyFocusWithID")?,
                ),
            })
        })
        .as_ref()
}

/// macOS numbers every taking of the focus and tells only the taker. Taking it
/// here for an instant gives the next number, so the one to undo is just below.
fn give_back() {
    let Some(p) = private() else { return };
    let mut own = 0;
    unsafe {
        if (p.steal)((p.connection)(), 0xC80, &mut own) != 0 || own == 0 {
            return;
        }
        (p.release)(own);
        // Something else may have taken it in between.
        for back in 1..=4 {
            if (p.release)(own - back) == 0 {
                return;
            }
        }
    }
}

struct Shared {
    target: i32,
    done: AtomicBool,
}

/// The process that took the keyboard, if this event says so.
fn taker(kind: u32, event: Ref) -> Option<i32> {
    if kind != FOCUS_NOTICE || event.is_null() {
        return None;
    }
    unsafe {
        (CGEventGetIntegerValueField(event, 64) == LOST_KEYBOARD)
            .then(|| i32::try_from(CGEventGetIntegerValueField(event, 73)).ok())
            .flatten()
    }
}
fn own_pid() -> Option<i32> {
    i32::try_from(std::process::id()).ok()
}

extern "C" fn user_notice(_: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    let shared = unsafe { &*(info as *const Shared) };
    let taker = taker(kind, event);
    if taker == Some(shared.target) {
        spawn(|| {
            // Given back too early, the session would not have started yet.
            sleep(Duration::from_millis(150));
            give_back();
        });
        return ptr::null_mut();
    }
    if taker.is_some() && taker == own_pid() {
        return ptr::null_mut();
    }
    event
}

/// The short taking in `give_back` must not end what the target is doing.
extern "C" fn target_notice(_: Ref, kind: u32, event: Ref, _: Ref) -> Ref {
    let taker = taker(kind, event);
    if taker.is_some() && taker == own_pid() {
        return ptr::null_mut();
    }
    event
}

pub struct FocusGuard(Arc<Shared>);
impl FocusGuard {
    /// `None` when this macOS version does not offer what is needed.
    pub fn start(target: i32, user: i32) -> Option<Self> {
        private()?;
        let shared = Arc::new(Shared {
            target,
            done: AtomicBool::new(false),
        });
        let inner = shared.clone();
        let (send, receive) = channel();
        spawn(move || unsafe {
            let info = Arc::as_ptr(&inner) as Ref;
            let mode = kCFRunLoopDefaultMode;
            let mut open = Vec::new();
            for (pid, callback) in [(user, user_notice as Callback), (target, target_notice)] {
                let port = CGEventTapCreateForPid(pid, 0, 0, 1 << FOCUS_NOTICE, callback, info);
                if port.is_null() {
                    break;
                }
                let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), port, 0);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), source, mode);
                CGEventTapEnable(port, true);
                open.push((port, source));
            }
            let ready = open.len() == 2;
            let _ = send.send(ready);
            // The session may outlive the steps for a moment.
            let mut until = (!ready).then(Instant::now);
            while until.is_none_or(|end| Instant::now() < end) {
                CFRunLoopRunInMode(mode, 0.05, 0);
                if until.is_none() && inner.done.load(SeqCst) {
                    until = Some(Instant::now() + Duration::from_millis(700));
                }
            }
            for (port, source) in open {
                CGEventTapEnable(port, false);
                CFMachPortInvalidate(port);
                CFRelease(source);
                CFRelease(port);
            }
        });
        let guard = Self(shared);
        (receive.recv_timeout(Duration::from_secs(2)) == Ok(true)).then_some(guard)
    }
}
impl Drop for FocusGuard {
    fn drop(&mut self) {
        self.0.done.store(true, SeqCst);
    }
}
