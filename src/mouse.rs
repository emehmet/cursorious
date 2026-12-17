//! Pointer events that carry their own position and click count. A library that
//! reads the current pointer position may click where the pointer used to be,
//! and may take two quick clicks in different places for a double click.
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        Mutex,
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

/// The pointer belongs to the user. This is where it was before a step took it,
/// and where the step has left it.
static LOAN: Mutex<Option<[(f64, f64); 2]>> = Mutex::new(None);
/// A step is using it just now.
static IN_USE: AtomicBool = AtomicBool::new(false);

fn loan() -> std::sync::MutexGuard<'static, Option<[(f64, f64); 2]>> {
    LOAN.lock().unwrap_or_else(|e| e.into_inner())
}
/// Until it is given back, moves of the user reach no application.
pub fn is_in_use() -> bool {
    IN_USE.load(SeqCst)
}
/// Takes the pointer somewhere.
pub fn borrow(at: (f64, f64)) -> Result<(), String> {
    let now = location().unwrap_or(at);
    let home = loan().map_or(now, |[home, _]| home);
    *loan() = Some([home, at]);
    IN_USE.store(true, SeqCst);
    move_to(at)
}
/// The user's hand may have gone on meanwhile, so the pointer goes as far from
/// its old place as it is now from where the step has left it.
fn back([home, left]: [(f64, f64); 2], now: (f64, f64)) -> (f64, f64) {
    (home.0 + now.0 - left.0, home.1 + now.1 - left.1)
}
pub fn give_back() {
    if let (Some(loan), Some(now)) = (loan().take(), location()) {
        let in_use = is_in_use();
        let to = back(loan, now);
        // Once a step has left it somewhere, the user may have taken it along.
        if in_use || (to.0 - loan[0].0).hypot(to.1 - loan[0].1) < 3.0 {
            let _ = post(MOVED, to, 0);
        }
    }
    IN_USE.store(false, SeqCst);
}
/// Leaves it there for now, as hovering shows something only that long.
pub fn rest() {
    IN_USE.store(false, SeqCst);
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
    if let Some([_, left]) = loan().as_mut() {
        *left = at;
    }
    post(DRAGGED, at, 1)
}
pub fn release(at: (f64, f64), clicks: i64) -> Result<(), String> {
    post(UP, at, clicks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_pointer_comes_back_with_what_the_hand_has_added() {
        let loan = [(100.0, 100.0), (500.0, 400.0)];
        assert_eq!(back(loan, (500.0, 400.0)), (100.0, 100.0));
        assert_eq!(back(loan, (510.0, 395.0)), (110.0, 95.0));
    }
}
