//! Pointer events that carry their own position and click count. A library that
//! reads the current pointer position may click where the pointer used to be,
//! and may take two quick clicks in different places for a double click.
use std::{ffi::c_void, ptr, thread::sleep, time::Duration};

type Ref = *const c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventGetLocation(event: Ref) -> Point;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: Point, button: u32) -> Ref;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventPost(tap: u32, event: Ref);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
}
const DOWN: u32 = 1;
const UP: u32 = 2;
const MOVED: u32 = 5;
const DRAGGED: u32 = 6;
const CLICK_STATE: u32 = 1;

fn post(kind: u32, at: (f64, f64), clicks: i64) -> Result<(), String> {
    unsafe {
        let at = Point { x: at.0, y: at.1 };
        let event = CGEventCreateMouseEvent(ptr::null(), kind, at, 0);
        if event.is_null() {
            return Err("The pointer event could not be created.".into());
        }
        // Without this a modifier the user holds would change the click.
        CGEventSetFlags(event, 0);
        CGEventSetIntegerValueField(event, CLICK_STATE, clicks);
        CGEventPost(0, event);
        CFRelease(event);
    }
    Ok(())
}

/// Where an event happened. It has to be a valid event.
pub unsafe fn place(event: Ref) -> (f64, f64) {
    let at = CGEventGetLocation(event);
    (at.x, at.y)
}

pub fn location() -> Option<(f64, f64)> {
    unsafe {
        let event = CGEventCreate(ptr::null());
        if event.is_null() {
            return None;
        }
        let at = place(event);
        CFRelease(event);
        Some(at)
    }
}

/// Moves and waits until the pointer has arrived.
pub fn move_to(at: (f64, f64)) -> Result<(), String> {
    // The user may be moving the mouse just now, so it is sent there again.
    for _ in 0..20 {
        post(MOVED, at, 0)?;
        for _ in 0..15 {
            if location().is_some_and(|p| (p.0 - at.0).abs() < 2.0 && (p.1 - at.1).abs() < 2.0) {
                return Ok(());
            }
            sleep(Duration::from_millis(4));
        }
    }
    Err("The pointer did not reach that point, as the user keeps moving the mouse. Nothing was clicked.".into())
}
pub fn press(at: (f64, f64), clicks: i64) -> Result<(), String> {
    post(DOWN, at, clicks)
}
pub fn drag_to(at: (f64, f64)) -> Result<(), String> {
    post(DRAGGED, at, 1)
}
pub fn release(at: (f64, f64), clicks: i64) -> Result<(), String> {
    post(UP, at, clicks)
}
