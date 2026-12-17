//! While a step uses the real pointer, the user does not see it jump. macOS
//! hides it, and a drawing stands where the user has left it and follows the
//! hand. If this process ends in any way, macOS shows the pointer again.
//!
//! Applications show no tooltip for a pointer that was hidden when it came. So
//! it is visible for the moment in which it arrives, and hidden while it rests.
use crate::{direct::find_private, show};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{NSCursor, NSScreen};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSNumber, NSPoint, NSString};
use objc2_quartz_core::CALayer;
use std::{
    cell::OnceCell,
    ffi::{c_int, c_void},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        OnceLock,
    },
};

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
}

/// macOS counts how often it was hidden, so this must not happen twice.
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// The drawing stands at the place of the user.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// Only the application in front may hide the pointer, unless it has asked for
/// more. There is no public way to ask.
fn may_hide() -> bool {
    type Connection = unsafe extern "C" fn() -> c_int;
    type Set = unsafe extern "C" fn(c_int, c_int, *const c_void, *const c_void) -> c_int;
    static MAY: OnceLock<bool> = OnceLock::new();
    *MAY.get_or_init(|| {
        let (Some(connection), Some(set)) = (
            find_private("SLSMainConnectionID"),
            find_private("SLSSetConnectionProperty"),
        ) else {
            return false;
        };
        let (key, yes) = (
            NSString::from_str("SetsCursorInBackground"),
            NSNumber::new_bool(true),
        );
        unsafe {
            let connection = std::mem::transmute::<*mut c_void, Connection>(connection)();
            let set = std::mem::transmute::<*mut c_void, Set>(set);
            // Both are the same for Core Foundation.
            let (key, yes) = (Retained::as_ptr(&key), Retained::as_ptr(&yes));
            set(connection, connection, key.cast(), yes.cast()) == 0
        }
    })
}

/// Draws a pointer at the place of the user, and hides the real one or not.
pub fn replace(at: (f64, f64), hidden: bool) {
    if !may_hide() {
        return;
    }
    if !DRAWN.swap(true, SeqCst) {
        place(at);
    }
    hide(hidden);
}
fn hide(hidden: bool) {
    if HIDDEN.swap(hidden, SeqCst) != hidden {
        let change = match hidden {
            true => CGDisplayHideCursor,
            false => CGDisplayShowCursor,
        };
        unsafe { change(CGMainDisplayID()) };
    }
}
pub fn show() {
    hide(false);
    if DRAWN.swap(false, SeqCst) {
        show::on_main(|mtm| with(mtm, |d| d.panel.orderOut(None)));
    }
}
/// The hand of the user has moved on.
pub fn place(at: (f64, f64)) {
    show::on_main(move |mtm| {
        let top = NSScreen::screens(mtm).iter().next();
        let Some(top) = top.map(|s| s.frame().size.height) else {
            return;
        };
        if DRAWN.load(SeqCst) {
            with(mtm, |d| {
                let corner = NSPoint::new(at.0 - d.tip.x, top - at.1 + d.tip.y);
                d.panel.setFrameTopLeftPoint(corner);
                d.panel.orderFrontRegardless();
            });
        }
    });
}

struct Drawing {
    panel: Retained<show::Panel>,
    tip: NSPoint,
}
fn with(mtm: MainThreadMarker, work: impl FnOnce(&Drawing)) {
    thread_local! {
        static DRAWING: OnceCell<Drawing> = const { OnceCell::new() };
    }
    DRAWING.with(|d| {
        work(d.get_or_init(|| {
            let arrow = NSCursor::arrowCursor();
            let image = arrow.image();
            let size = image.size();
            let (panel, root) = show::clear_panel(mtm, size);
            // Above the sign of the lock.
            panel.setLevel(103);
            let layer = CALayer::layer();
            layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
            layer.setBounds(show::rect(0.0, 0.0, size.width, size.height));
            layer.setContentsScale(2.0);
            unsafe { layer.setContents(Some(&image)) };
            root.addSublayer(&layer);
            Drawing {
                panel,
                tip: arrow.hotSpot(),
            }
        }))
    });
}
