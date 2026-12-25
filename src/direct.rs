//! Input that goes to one window of one process, also behind other windows. The
//! real pointer and the keyboard stay where the user has them.
//!
//! macOS has no public way to do this completely. The event fields and the
//! focus record follow the open source Cua Driver (MIT, Cua AI, Inc.).
use crate::{ax, mouse::With};
use std::{
    ffi::{c_char, c_int, c_void, CString},
    sync::{
        atomic::{AtomicI64, Ordering::Relaxed},
        OnceLock,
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
    fn GetProcessPID(psn: *const c_void, pid: *mut c_int) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
}
extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Functions without a public declaration. Any of them may be missing in
/// another macOS version, and then only the real pointer is left.
struct Private {
    post: unsafe extern "C" fn(c_int, Ref),
    set_window_location: unsafe extern "C" fn(Ref, f64, f64),
    set_field: unsafe extern "C" fn(Ref, u32, i64),
    post_record: unsafe extern "C" fn(Ref, *const u8) -> i32,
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

/// Whether a window that is not on the screen is on another desktop. One that an
/// application only keeps hidden, or a tab in the background, is on none.
pub fn is_on_a_desktop(window: u32) -> bool {
    use objc2::rc::Retained;
    use objc2_foundation::{NSArray, NSNumber};
    type Connection = unsafe extern "C" fn() -> c_int;
    type Desktops = unsafe extern "C" fn(c_int, c_int, *const NSArray<NSNumber>) -> *mut NSArray;
    let found = find_private("SLSMainConnectionID").zip(find_private("SLSCopySpacesForWindows"));
    let Some((connection, desktops)) = found else {
        return false;
    };
    let windows = NSArray::from_retained_slice(&[NSNumber::new_u32(window)]);
    // 7: all kinds of desktops.
    let list = unsafe {
        let connection = std::mem::transmute::<*mut c_void, Connection>(connection);
        let desktops = std::mem::transmute::<*mut c_void, Desktops>(desktops);
        Retained::from_raw(desktops(connection(), 7, &*windows))
    };
    list.is_some_and(|list| !list.is_empty())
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
                set_field: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, u32, i64),
                >(find_private("SLEventSetIntegerValueField")?),
                post_record: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, *const u8) -> i32,
                >(find_private("SLPSPostEventRecordTo")?),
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
        .ok_or_else(|| "This macOS version does not support input behind other windows. Send \"front\": true to use the real pointer.".into())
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

/// How macOS numbers a process.
type Serial = [u8; 8];
fn serial(pid: i32) -> Option<Serial> {
    let mut serial = [0u8; 8];
    (unsafe { GetProcessForPID(pid, serial.as_mut_ptr().cast()) } == 0).then_some(serial)
}

/// The application in front. The window server tells it at once, while asking
/// through Accessibility fails for some applications, Electron ones among them.
pub fn front_pid() -> Option<i32> {
    let functions = private().ok()?;
    let mut serial = [0u8; 8];
    let mut pid = 0;
    unsafe {
        ((functions.get_front)(serial.as_mut_ptr().cast()) == 0
            && GetProcessPID(serial.as_ptr().cast(), &mut pid) == 0
            && pid > 0)
            .then_some(pid)
    }
}
pub fn in_front(pid: i32) -> bool {
    match front_pid() {
        Some(front) => front == pid,
        None => ax::has_focus(pid),
    }
}

/// Puts the user into a window: back into their own, after another application
/// has activated itself, or into that of the agent, when they want to see it.
pub fn give_front(pid: i32, window: u32) {
    let (Ok(functions), Some(serial)) = (private(), serial(pid)) else {
        return;
    };
    // 0x200: as if the user had asked for it.
    unsafe { (functions.set_front)(serial.as_ptr().cast(), window, 0x200) };
    let user = Peer { serial, window };
    user.tell(1, 0);
    user.tell(2, 0);
}

/// One window of one process, as the window server knows it.
struct Peer {
    serial: Serial,
    window: u32,
}
impl Peer {
    /// Kind 0x0D is an event of AppKit itself: 1 activated, 2 deactivated. Kinds
    /// 1 and 2 are the pair that makes a window the key window.
    fn tell(&self, kind: u8, subtype: u8) -> bool {
        let record = record(self.window, kind, subtype);
        private().is_ok_and(
            |p| unsafe { (p.post_record)(self.serial.as_ptr().cast(), record.as_ptr()) } == 0,
        )
    }
}
fn record(window: u32, kind: u8, subtype: u8) -> [u8; 0xF8] {
    let mut record = [0u8; 0xF8];
    record[0x04] = 0xF8;
    record[0x08] = kind;
    record[0x3C..0x40].copy_from_slice(&window.to_le_bytes());
    if kind == 0x0D {
        record[0x8A] = subtype;
    } else {
        record[0x3A] = 0x10;
        record[0x20..0x30].fill(0xFF);
    }
    record
}

/// An application that counts itself active while it stays in the background.
/// It would bring its next dialog to the front, so this ends when it is dropped.
pub struct Active {
    pid: i32,
    peer: Peer,
}
impl Active {
    /// A busy application may take its time.
    fn wait_until(&self, active: bool) {
        let until = Instant::now() + Duration::from_millis(800);
        while ax::believes_active(self.pid) != Some(active) && Instant::now() < until {
            pause(4);
        }
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        // The user has gone there meanwhile, so now it really is active.
        if in_front(self.pid) {
            return;
        }
        self.peer.tell(0x0D, 2);
        self.wait_until(false);
        // It says so a little before it has finished handling it.
        pause(30);
    }
}

/// One window, and where it is on the screen.
#[derive(Clone, Copy)]
pub struct Target {
    pub pid: i32,
    pub window: u32,
    pub origin: (f64, f64),
}

const DOWN: u32 = 1;
const UP: u32 = 2;
const MOVED: u32 = 5;
const ENTERED: u32 = 8;
/// Well away from the corner. macOS enlarges a window whose corner is clicked
/// twice, and two steps may follow each other that quickly.
const OFF_WINDOW: (f64, f64) = (-300.0, -300.0);

fn pause(ms: u64) {
    sleep(Duration::from_millis(ms));
}

impl Target {
    /// Tells the application that it is active. Without that, most ignore the
    /// first click into a list or a text, and some come to the front. The window
    /// of the user is not told anything and keeps the keyboard. `key`: this
    /// window gets the keyboard within its application.
    ///
    /// `None` when the application really is in front.
    pub fn activate(&self, key: bool) -> Result<Option<Active>, String> {
        if in_front(self.pid) {
            return Ok(None);
        }
        let serial = serial(self.pid).ok_or("The application is not running.")?;
        let peer = Peer {
            serial,
            window: self.window,
        };
        if !peer.tell(0x0D, 1) {
            return Err("The window could not be prepared for input behind other windows.".into());
        }
        let active = Active {
            pid: self.pid,
            peer,
        };
        active.wait_until(true);
        pause(20);
        if key {
            active.peer.tell(1, 0);
            active.peer.tell(2, 0);
            pause(20);
        }
        Ok(Some(active))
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
        self.mouse_with(kind, at, clicks, phase, gesture, 0)
    }
    /// `flags`: the modifiers that are held.
    fn mouse_with(
        &self,
        kind: u32,
        at: (f64, f64),
        clicks: i64,
        phase: i64,
        gesture: i64,
        flags: u64,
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
            CGEventSetFlags(event.0, flags);
            (functions.set_window_location)(event.0, local.0, local.1);
            (functions.post)(self.pid, event.0);
        }
        Ok(())
    }

    /// Chromium accepts input only after a click, so one is sent outside the
    /// window first. It hits nothing.
    fn prime(&self, at: (f64, f64)) -> Result<i64, String> {
        static GESTURE: AtomicI64 = AtomicI64::new(400_000_000);
        let gesture = GESTURE.fetch_add(1, Relaxed);
        self.mouse(MOVED, at, 0, 2, gesture)?;
        pause(15);
        self.mouse(DOWN, OFF_WINDOW, 1, 1, gesture)?;
        pause(1);
        self.mouse(UP, OFF_WINDOW, 1, 2, gesture)?;
        pause(100);
        Ok(gesture)
    }

    /// `gtk` drops clicks into a window that the pointer has not come to, so it
    /// is told that the pointer is there.
    /// `go_on` comes right before every press, as getting there takes 150 ms.
    pub fn click(
        &self,
        at: (f64, f64),
        count: i64,
        with: With,
        gtk: bool,
        go_on: impl Fn(i64) -> Result<(), String>,
    ) -> Result<(), String> {
        let _active = self.activate(false)?;
        let gesture = self.prime(at)?;
        if gtk {
            self.mouse(ENTERED, at, 0, 2, gesture)?;
            self.mouse(MOVED, at, 0, 2, gesture)?;
            pause(15);
        }
        let send = |is_down, n| {
            let kind = if is_down { DOWN } else { UP };
            self.mouse_with(kind, at, n, 3, gesture, with.flags())
        };
        presses(count, go_on, send, |n| if n < count { 80 } else { 40 })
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

/// Presses and releases a button. `go_on` comes right before every press and gets its
/// number, `rest` is how long to wait after that one.
pub fn presses(
    count: i64,
    mut go_on: impl FnMut(i64) -> Result<(), String>,
    send: impl Fn(bool, i64) -> Result<(), String>,
    rest: impl Fn(i64) -> u64,
) -> Result<(), String> {
    for n in 1..=count {
        go_on(n)?;
        send(true, n)?;
        pause(12);
        send(false, n)?;
        pause(rest(n));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn right_before_every_press_it_is_decided_once_more() {
        let sent = std::cell::RefCell::new(vec![]);
        let send = |is_down, n| {
            sent.borrow_mut().push((is_down, n));
            Ok(())
        };
        // The first press opens a frame of another site there.
        let go_on = |n| match sent.borrow().is_empty() {
            true => Ok(()),
            false => Err(format!("a frame before press {n}")),
        };
        let error = presses(2, go_on, send, |_| 0).unwrap_err();
        assert_eq!(error, "a frame before press 2");
        assert_eq!(sent.take(), [(true, 1), (false, 1)]);
        assert!(presses(2, |_| Err("a frame".into()), send, |_| 0).is_err());
        assert_eq!(sent.take(), []);
        presses(2, |_| Ok(()), send, |_| 0).unwrap();
        assert_eq!(sent.take(), [(true, 1), (false, 1), (true, 2), (false, 2)]);
    }
    #[test]
    fn a_window_that_does_not_exist_is_on_no_desktop() {
        assert!(!is_on_a_desktop(u32::MAX));
    }
    #[test]
    fn a_record_names_its_window() {
        let active = record(0x0102_0304, 0x0D, 1);
        assert_eq!(active[0x3C..0x40], [4, 3, 2, 1]);
        assert_eq!((active[0x04], active[0x08], active[0x8A]), (0xF8, 0x0D, 1));
        let key = record(7, 1, 0);
        assert_eq!(
            (key[0x3A], key[0x20], key[0x2F], key[0x8A]),
            (0x10, 0xFF, 0xFF, 0)
        );
    }
}
