//! Input that goes to one window of one process, so that the real pointer stays
//! where the user has it.
//!
//! macOS has no public way to do this completely. The event fields follow the
//! open source Cua Driver (MIT, Cua AI, Inc.).
use std::{
    ffi::{c_char, c_int, c_void, CString},
    sync::{
        atomic::{AtomicI64, Ordering::Relaxed},
        OnceLock,
    },
    thread::sleep,
    time::Duration,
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
                set_field: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(Ref, u32, i64),
                >(find_private("SLEventSetIntegerValueField")?),
            })
        })
        .as_ref()
        .ok_or_else(|| "This macOS version does not support input without the real pointer. Send \"front\": true to use it.".into())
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
    pub fn click(&self, at: (f64, f64), count: i64, gtk: bool) -> Result<(), String> {
        let gesture = self.prime(at)?;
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
