//! Input for a window that stays behind the user's own. Events go to one window
//! of one process: the real pointer, the keyboard focus and the window order do
//! not change.
//!
//! macOS has no public way to do this completely. The event fields and the
//! focus record follow the open source Cua Driver (MIT, Cua AI, Inc.).
use crate::{ax, focus_guard::FocusGuard, watch};
use std::{
    ffi::{c_char, c_int, c_void, CString},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering::Relaxed},
        Arc, OnceLock,
    },
    thread::sleep,
    time::{Duration, Instant},
};

type Ref = *const c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventSourceCreate(state: i32) -> Ref;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: Point, button: u32) -> Ref;
    fn CGEventCreateKeyboardEvent(source: Ref, code: u16, down: bool) -> Ref;
    fn CGEventCreateScrollWheelEvent2(
        source: Ref,
        unit: u32,
        count: u32,
        y: i32,
        x: i32,
        z: i32,
    ) -> Ref;
    fn CGEventKeyboardSetUnicodeString(event: Ref, length: usize, text: *const u16);
    fn CGEventSetLocation(event: Ref, at: Point);
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventSetType(event: Ref, kind: u32);
    fn GetProcessForPID(pid: c_int, psn: *mut c_void) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
}
extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn pthread_set_qos_class_self_np(class: u32, priority: c_int) -> c_int;
}

/// Functions without a public declaration. Any of them may be missing in
/// another macOS version, and then background input is refused.
struct Private {
    post: unsafe extern "C" fn(c_int, Ref),
    set_window_location: unsafe extern "C" fn(Ref, f64, f64),
    post_record: unsafe extern "C" fn(Ref, *const u8) -> i32,
    set_field: unsafe extern "C" fn(Ref, u32, i64),
    get_front: unsafe extern "C" fn(*mut c_void) -> i32,
    set_front: unsafe extern "C" fn(Ref, u32, u32) -> i32,
}

pub fn find_private(name: &str) -> Option<*mut c_void> {
    static LOADED: OnceLock<()> = OnceLock::new();
    let name = CString::new(name).ok()?;
    let found = unsafe {
        LOADED.get_or_init(|| {
            let path = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
            // 9: RTLD_LAZY and RTLD_GLOBAL.
            dlopen(path.as_ptr(), 9);
        });
        // RTLD_DEFAULT: every loaded library.
        dlsym(-2isize as *mut c_void, name.as_ptr())
    };
    (!found.is_null()).then_some(found)
}

fn private() -> Result<&'static Private, String> {
    static FUNCTIONS: OnceLock<Option<Private>> = OnceLock::new();
    FUNCTIONS
        .get_or_init(|| unsafe {
            Some(Private {
                post: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(c_int, Ref)>(
                    find_private("SLEventPostToPid")?,
                ),
                set_window_location: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, f64, f64),
                >(find_private("CGEventSetWindowLocation")?),
                post_record: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, *const u8) -> i32,
                >(find_private("SLPSPostEventRecordTo")?),
                set_field: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, u32, i64),
                >(find_private("SLEventSetIntegerValueField")?),
                get_front: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(*mut c_void) -> i32,
                >(find_private("_SLPSGetFrontProcess")?),
                set_front: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, u32, u32) -> i32,
                >(find_private("SLPSSetFrontProcessWithOptions")?),
            })
        })
        .as_ref()
        .ok_or_else(|| "This macOS version does not support background input. Send \"front\": true to ask the user for that.".into())
}

struct Event(Ref);
impl Event {
    fn new(event: Ref) -> Result<Self, String> {
        if event.is_null() {
            return Err("The input event could not be created.".into());
        }
        Ok(Self(event))
    }
    fn set(&self, field: u32, value: i64) {
        match private() {
            Ok(p) => unsafe { (p.set_field)(self.0, field, value) },
            Err(_) => unsafe { CGEventSetIntegerValueField(self.0, field, value) },
        }
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

fn source() -> Ref {
    // 1: the state of the real input devices. It lives as long as the process.
    static SOURCE: OnceLock<usize> = OnceLock::new();
    *SOURCE.get_or_init(|| unsafe { CGEventSourceCreate(1) } as usize) as Ref
}

/// One window, and where it is on the screen.
#[derive(Clone, Copy)]
pub struct Target {
    pub pid: i32,
    pub window: u32,
    pub origin: (f64, f64),
}

const NEEDS_SIGHT: &str = "In the background, drag and drop only works where both points are visible on the screen. Other windows may cover one of them. Send \"front\": true to ask the user for that.";
const DOWN: u32 = 1;
const UP: u32 = 2;
const MOVED: u32 = 5;
const DRAGGED: u32 = 6;
const ENTERED: u32 = 8;
/// Well away from the corner. macOS enlarges a window whose corner is clicked
/// twice, and two steps may follow each other that quickly.
const OFF_WINDOW: (f64, f64) = (-300.0, -300.0);

fn pause(ms: u64) {
    sleep(Duration::from_millis(ms));
}

/// One window of one process, as the window server knows it.
struct Peer {
    psn: [u8; 8],
    window: u32,
}
impl Peer {
    /// Kind 0x0D is an event of AppKit itself: 1 activated, 2 deactivated.
    fn tell(&self, kind: u8, subtype: u8) -> bool {
        let mut record = [0u8; 0xF8];
        record[0x04] = 0xF8;
        record[0x08] = kind;
        record[0x3C..0x40].copy_from_slice(&self.window.to_le_bytes());
        if kind == 0x0D {
            record[0x8A] = subtype;
        } else {
            record[0x3A] = 0x10;
            record[0x20..0x30].fill(0xFF);
        }
        private().is_ok_and(
            |p| unsafe { (p.post_record)(self.psn.as_ptr().cast(), record.as_ptr()) } == 0,
        )
    }
}
/// An application that counts itself active while it stays in the background.
/// Dropping this ends it, so it must only be made for the target.
pub struct Active {
    pid: i32,
    peer: Peer,
}
impl Active {
    /// A busy application may take its time. Pressing a button before it has
    /// taken notice would let it come to the front with its next dialog.
    fn wait_until(&self, active: bool) {
        let until = Instant::now() + Duration::from_millis(800);
        while ax::believes_active(self.pid) != Some(active) && Instant::now() < until {
            pause(4);
        }
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        self.peer.tell(0x0D, 2);
        self.wait_until(false);
        // It says so a little before it has finished handling it.
        pause(30);
    }
}

impl Target {
    /// Tells the application that it is active and this window has the focus.
    /// The user's window is not told anything and keeps it.
    ///
    /// An application that believes it is active would bring its next dialog
    /// to the front, so this is taken back when the returned value is dropped.
    pub fn focus(&self) -> Result<Active, String> {
        self.activate(true)
    }

    fn activate(&self, key: bool) -> Result<Active, String> {
        let mut psn = [0u8; 8];
        if unsafe { GetProcessForPID(self.pid, psn.as_mut_ptr().cast()) } != 0 {
            return Err("The application is not running.".into());
        }
        let active = Active {
            pid: self.pid,
            peer: Peer {
                psn,
                window: self.window,
            },
        };
        if !active.peer.tell(0x0D, 1) {
            return Err("The window could not be prepared for background input.".into());
        }
        active.wait_until(true);
        pause(20);
        if key {
            // The pair that makes a window the key window.
            active.peer.tell(1, 0);
            active.peer.tell(2, 0);
            pause(20);
        }
        Ok(active)
    }

    /// `phase` is 2 for a move, 1 and 2 for the priming click, 3 for the real one.
    fn mouse(
        &self,
        kind: u32,
        at: (f64, f64),
        clicks: i64,
        phase: i64,
        gesture: i64,
    ) -> Result<(), String> {
        let functions = private()?;
        let point = Point { x: at.0, y: at.1 };
        let made = if kind == ENTERED { MOVED } else { kind };
        let event = Event::new(unsafe { CGEventCreateMouseEvent(source(), made, point, 0) })?;
        event.set(0, phase);
        event.set(1, clicks);
        event.set(3, 0);
        // The priming events look like a tap, as Chromium expects.
        event.set(7, if phase == 3 { 0 } else { 3 });
        event.set(40, i64::from(self.pid));
        for field in [51, 91, 92] {
            event.set(field, i64::from(self.window));
        }
        event.set(58, gesture);
        let local = if at == OFF_WINDOW {
            at
        } else {
            (at.0 - self.origin.0, at.1 - self.origin.1)
        };
        unsafe {
            CGEventSetType(event.0, kind);
            CGEventSetFlags(event.0, 0);
            (functions.set_window_location)(event.0, local.0, local.1);
            (functions.post)(self.pid, event.0);
        }
        Ok(())
    }

    /// Chromium accepts input only after a click, so one is sent outside the
    /// window first. It hits nothing.
    fn prime(&self, at: (f64, f64)) -> Result<(Active, i64), String> {
        static GESTURE: AtomicI64 = AtomicI64::new(400_000_000);
        let gesture = GESTURE.fetch_add(1, Relaxed);
        let active = self.activate(false)?;
        self.mouse(MOVED, at, 0, 2, gesture)?;
        pause(15);
        self.mouse(DOWN, OFF_WINDOW, 1, 1, gesture)?;
        pause(1);
        self.mouse(UP, OFF_WINDOW, 1, 2, gesture)?;
        pause(100);
        Ok((active, gesture))
    }

    /// `gtk` drops clicks into a window that the pointer has not come to, so it
    /// is told that the pointer is there.
    pub fn click(&self, at: (f64, f64), count: i64, gtk: bool) -> Result<(), String> {
        let (_active, gesture) = self.prime(at)?;
        if gtk {
            self.mouse(ENTERED, at, 0, 2, gesture)?;
            self.mouse(MOVED, at, 0, 2, gesture)?;
            pause(15);
        }
        for n in 1..=count {
            self.mouse(DOWN, at, n, 3, gesture)?;
            pause(12);
            self.mouse(UP, at, n, 3, gesture)?;
            pause(if n < count { 80 } else { 40 });
        }
        Ok(())
    }

    /// The last point may lie in a window of another process, `receiver`.
    /// `go_on` is asked before every movement. The button is always released.
    pub fn drag(
        &self,
        path: &[(f64, f64)],
        receiver: i32,
        go_on: impl Fn() -> Result<(), String>,
    ) -> Result<bool, String> {
        let (first, rest) = path.split_first().ok_or("An empty drag.")?;
        let end = rest.last().copied().unwrap_or(*first);
        // macOS drops on the topmost window at that point, whatever it is told.
        let visible = || {
            [(*first, self.pid), (end, receiver)]
                .iter()
                .all(|(p, owner)| ax::at(p.0, p.1).is_some_and(|(pid, _)| pid == *owner))
        };
        // A drag and drop session takes the keyboard from the user.
        let guard = ax::focused_pid().and_then(|user| FocusGuard::start(self.pid, user));
        let ready = guard.is_some() && visible();
        let expected = receiver != self.pid || ax::is_list_item(self.pid, first.0, first.1);
        if !ready && expected {
            return Err(format!("Nothing was moved. {NEEDS_SIGHT}"));
        }
        let (_active, gesture) = self.prime(*first)?;
        self.mouse(DOWN, *first, 1, 3, gesture)?;
        pause(30);
        let wait = (500 / rest.len().max(1) as u64).clamp(8, 25);
        let mut last = *first;
        let mut session = false;
        let moved = rest.iter().try_for_each(|point| {
            if session {
                return Ok(());
            }
            go_on()?;
            last = *point;
            self.mouse(DRAGGED, last, 1, 3, gesture)?;
            let until = Instant::now() + Duration::from_millis(wait);
            while !session && Instant::now() < until {
                session = ax::is_dragging(self.pid);
                pause(3);
            }
            Ok::<(), String>(())
        });
        // A short way can be over before the session has started. Released then,
        // it would be a click, and a click activates the application.
        let until = Instant::now() + Duration::from_millis(500);
        while expected && !session && moved.is_ok() && Instant::now() < until {
            if go_on().is_err() {
                break;
            }
            self.mouse(DRAGGED, last, 1, 3, gesture)?;
            pause(12);
            session = ax::is_dragging(self.pid);
        }
        // The application first handles the start of the session and the return
        // of the keyboard. It needs to hear the final point until then.
        let until = Instant::now() + Duration::from_millis(600);
        while session && ready && moved.is_ok() && Instant::now() < until {
            if go_on().is_err() {
                break;
            }
            last = end;
            self.mouse(DRAGGED, last, 1, 3, gesture)?;
            pause(16);
            session = ax::is_dragging(self.pid);
        }
        pause(50);
        // A window may have moved there in the meantime. Escape ends the
        // session without a drop, so nothing lands in the wrong application.
        let safe = !session || (ready && moved.is_ok() && go_on().is_ok() && visible());
        if !safe {
            self.keyboard(53, true, 0, &[])?;
            self.keyboard(53, false, 0, &[])?;
            pause(60);
        }
        let released = self.mouse(UP, last, 1, 3, gesture);
        pause(100);
        moved.and(released).and_then(|()| go_on())?;
        if session && (!safe || self.still_dragging()) {
            return Err(format!(
                "The drop did not finish, so look before repeating it. {NEEDS_SIGHT}"
            ));
        }
        Ok(session)
    }

    /// A refused item slides back for a moment, a dropped one is gone.
    fn still_dragging(&self) -> bool {
        pause(150);
        ax::is_dragging(self.pid)
    }

    pub fn scroll(&self, at: (f64, f64), lines: i32) -> Result<(), String> {
        let functions = private()?;
        // 1: lines.
        let event =
            Event::new(unsafe { CGEventCreateScrollWheelEvent2(source(), 1, 1, -lines, 0, 0) })?;
        for field in [51, 91, 92] {
            event.set(field, i64::from(self.window));
        }
        event.set(40, i64::from(self.pid));
        unsafe {
            CGEventSetLocation(event.0, Point { x: at.0, y: at.1 });
            (functions.set_window_location)(event.0, at.0 - self.origin.0, at.1 - self.origin.1);
            (functions.post)(self.pid, event.0);
        }
        pause(60);
        Ok(())
    }

    fn keyboard(&self, code: u16, down: bool, flags: u64, text: &[u16]) -> Result<(), String> {
        let functions = private()?;
        let event = Event::new(unsafe { CGEventCreateKeyboardEvent(source(), code, down) })?;
        event.set(40, i64::from(self.pid));
        unsafe {
            CGEventSetFlags(event.0, flags);
            if !text.is_empty() {
                CGEventKeyboardSetUnicodeString(event.0, text.len(), text.as_ptr());
            }
            (functions.post)(self.pid, event.0);
        }
        Ok(())
    }

    /// For a caller that holds the focus itself.
    pub fn stroke(&self, code: u16, flags: u64) -> Result<(), String> {
        self.keyboard(code, true, flags, &[])?;
        pause(8);
        self.keyboard(code, false, flags, &[])?;
        pause(40);
        Ok(())
    }

    /// A key for an application that handles its events strictly in order.
    pub fn tap(&self, code: u16, flags: u64) -> Result<(), String> {
        self.keyboard(code, true, flags, &[])?;
        pause(3);
        self.keyboard(code, false, flags, &[])?;
        pause(12);
        Ok(())
    }

    /// For a caller that holds the focus itself.
    pub fn characters(
        &self,
        text: &str,
        go_on: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        for c in text.chars() {
            go_on()?;
            // As characters these two are ignored by most applications.
            if let '\n' | '\t' = c {
                pause(15);
                self.stroke(if c == '\n' { 36 } else { 48 }, 0)?;
                continue;
            }
            let units: Vec<u16> = c.encode_utf16(&mut [0; 2]).to_vec();
            self.keyboard(0, true, 0, &units)?;
            self.keyboard(0, false, 0, &units)?;
            pause(2);
        }
        pause(30);
        Ok(())
    }
}

/// What it takes to give the front back to the user's window at once.
struct Front {
    target: [u8; 8],
    user: Peer,
}
impl Front {
    fn of(target: i32) -> Option<Self> {
        let pid = ax::focused_pid().filter(|user| *user != target)?;
        let psn = |pid: i32| {
            let mut psn = [0u8; 8];
            let found = unsafe { GetProcessForPID(pid, psn.as_mut_ptr().cast()) } == 0;
            found.then_some(psn)
        };
        Some(Self {
            target: psn(target)?,
            user: Peer {
                psn: psn(pid)?,
                window: ax::window_number(pid)?,
            },
        })
    }
    /// For an application that has activated itself, not for a user who went
    /// there.
    fn restore(&self) {
        let Ok(functions) = private() else { return };
        let mut now = [0u8; 8];
        let front = unsafe { (functions.get_front)(now.as_mut_ptr().cast()) } == 0;
        if front && now == self.target && !ax::user_switched() {
            let psn = self.user.psn.as_ptr().cast();
            // 0x200: as if the user had asked for it.
            unsafe { (functions.set_front)(psn, self.user.window, 0x200) };
            self.user.tell(1, 0);
            self.user.tell(2, 0);
        }
    }
}

/// Watches the window order while steps run behind the user's window, and for
/// a moment longer, because a dialog may open late.
pub struct Guard(Arc<AtomicBool>);
impl Guard {
    pub fn start(pid: i32) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        std::thread::spawn(move || {
            // User interactive: on a busy Mac every late millisecond is visible.
            unsafe { pthread_set_qos_class_self_np(0x21, 0) };
            let Some(order) = ax::Order::of(pid) else {
                return;
            };
            let front = Front::of(pid);
            let mut until = None;
            while until.is_none_or(|end| Instant::now() < end) {
                if watch::is_visit() {
                    return;
                }
                if let Some(front) = &front {
                    front.restore();
                }
                if !order.restore() {
                    return;
                }
                if until.is_none() && flag.load(Relaxed) {
                    until = Some(Instant::now() + Duration::from_millis(900));
                }
                pause(1);
            }
        });
        Self(done)
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}
