//! Pointer events that carry their own position and click count. A library that
//! reads the current pointer position may click where the pointer used to be,
//! and may take two quick clicks in different places for a double click.
use crate::cursor;
use std::{ffi::c_void, ptr, sync::Mutex, thread::sleep, time::Duration};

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
    fn CGGetDisplaysWithPoint(at: Point, max: u32, displays: *mut u32, count: *mut u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
}
const DOWN: u32 = 1;
const UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const RIGHT_UP: u32 = 4;
const MOVED: u32 = 5;
const DRAGGED: u32 = 6;
const CLICK_STATE: u32 = 1;

/// What a click is made with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum With {
    Nothing,
    /// The right button.
    Right,
    Shift,
    Command,
}
impl With {
    /// The flags of the event.
    pub fn flags(self) -> u64 {
        match self {
            With::Nothing | With::Right => 0,
            With::Shift => 0x2_0000,
            With::Command => 0x10_0000,
        }
    }
}

fn post(kind: u32, at: (f64, f64), clicks: i64) -> Result<(), String> {
    post_with(kind, at, clicks, With::Nothing)
}
fn post_with(kind: u32, at: (f64, f64), clicks: i64, with: With) -> Result<(), String> {
    let button = u32::from(with == With::Right);
    unsafe {
        let at = Point { x: at.0, y: at.1 };
        let event = CGEventCreateMouseEvent(ptr::null(), kind, at, button);
        if event.is_null() {
            return Err("The pointer event could not be created.".into());
        }
        // Without this a modifier the user holds would change the click.
        CGEventSetFlags(event, with.flags());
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

/// The pointer belongs to the user. While a step has it, this is where the user
/// would see it.
static LOAN: Mutex<Option<(f64, f64)>> = Mutex::new(None);

fn loan() -> std::sync::MutexGuard<'static, Option<(f64, f64)>> {
    LOAN.lock().unwrap_or_else(|e| e.into_inner())
}
/// Where the newest move has gone.
static LAST: Mutex<Option<(f64, f64)>> = Mutex::new(None);
fn last() -> std::sync::MutexGuard<'static, Option<(f64, f64)>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}
/// Until it is given back, moves of the user reach no application.
pub fn is_in_use() -> bool {
    loan().is_some()
}
/// Where the user points, when the real pointer is at `at`.
pub fn of_user(at: (f64, f64)) -> (f64, f64) {
    loan().unwrap_or(at)
}
/// Takes the pointer somewhere. `noticed`: the application is to show what it
/// has for a pointer that stays there.
pub fn borrow(at: (f64, f64), noticed: bool) -> Result<(), String> {
    if !is_in_use() {
        let home = location().unwrap_or(at);
        *last() = Some(home);
        *loan() = Some(home);
    }
    cursor::replace(of_user(at), !noticed);
    move_to(at)
}
/// Every move passes here in the order in which macOS carries them out, those of
/// the steps as well. The hand of the user goes on while a step has the pointer.
/// What an event itself tells about its way is of no use, as macOS adds to it how
/// far a step has just taken the pointer.
pub fn seen(at: (f64, f64), of_user: bool) {
    let before = last().replace(at);
    if let (Some(home), Some(before), true) = (loan().as_mut(), before, of_user) {
        *home = moved(*home, (at.0 - before.0, at.1 - before.1), is_on_screen);
        cursor::place(*home);
    }
}
/// At the edge of the screens only the other direction counts.
fn moved(
    from: (f64, f64),
    by: (f64, f64),
    is_on_screen: impl Fn((f64, f64)) -> bool,
) -> (f64, f64) {
    let to = (from.0 + by.0, from.1 + by.1);
    let ways = [to, (to.0, from.1), (from.0, to.1)];
    ways.into_iter().find(|p| is_on_screen(*p)).unwrap_or(from)
}
fn is_on_screen(at: (f64, f64)) -> bool {
    let mut count = 0;
    let at = Point { x: at.0, y: at.1 };
    unsafe { CGGetDisplaysWithPoint(at, 0, ptr::null_mut(), &mut count) };
    count > 0
}
pub fn give_back() {
    let home = loan().take();
    if let Some(home) = home {
        let _ = post(MOVED, home, 0);
        arrived(home);
        cursor::show();
    }
}

fn arrived(at: (f64, f64)) -> bool {
    (0..15).any(|_| {
        let near = |p: (f64, f64)| (p.0 - at.0).abs() < 2.0 && (p.1 - at.1).abs() < 2.0;
        let there = location().is_some_and(near);
        if !there {
            sleep(Duration::from_millis(4));
        }
        there
    })
}
/// Moves and waits until the pointer has arrived.
pub fn move_to(at: (f64, f64)) -> Result<(), String> {
    // The user may be moving the mouse just now, so it is sent there again.
    for _ in 0..20 {
        post(MOVED, at, 0)?;
        if arrived(at) {
            return Ok(());
        }
    }
    Err("The pointer did not reach that point, as the user keeps moving the mouse. Nothing was clicked.".into())
}
pub fn press(at: (f64, f64), clicks: i64) -> Result<(), String> {
    press_with(at, clicks, With::Nothing)
}
pub fn press_with(at: (f64, f64), clicks: i64, with: With) -> Result<(), String> {
    let kind = if with == With::Right {
        RIGHT_DOWN
    } else {
        DOWN
    };
    post_with(kind, at, clicks, with)
}
pub fn drag_to(at: (f64, f64)) -> Result<(), String> {
    post(DRAGGED, at, 1)
}
pub fn release(at: (f64, f64), clicks: i64) -> Result<(), String> {
    release_with(at, clicks, With::Nothing)
}
pub fn release_with(at: (f64, f64), clicks: i64, with: With) -> Result<(), String> {
    let kind = if with == With::Right { RIGHT_UP } else { UP };
    post_with(kind, at, clicks, with)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_way_of_the_hand_counts_while_a_step_has_the_pointer() {
        *last() = Some((100.0, 100.0));
        *loan() = Some((100.0, 100.0));
        seen((500.0, 400.0), false);
        seen((510.0, 395.0), true);
        seen((300.0, 300.0), false);
        seen((301.0, 302.0), true);
        assert_eq!(loan().take(), Some((111.0, 97.0)));
        seen((700.0, 500.0), true);
        assert_eq!(of_user((700.0, 500.0)), (700.0, 500.0));
    }
    #[test]
    fn the_pointer_of_the_user_goes_on_with_the_hand() {
        let on_screen = |(x, y): (f64, f64)| (0.0..800.0).contains(&x) && (0.0..600.0).contains(&y);
        let go = |from, by| moved(from, by, on_screen);
        assert_eq!(go((100.0, 100.0), (10.0, -5.0)), (110.0, 95.0));
        assert_eq!(go((795.0, 100.0), (10.0, -5.0)), (795.0, 95.0));
        assert_eq!(go((795.0, 2.0), (10.0, -5.0)), (795.0, 2.0));
    }
}
