//! Keeps an application in the background when a step makes it open a dialog.
//!
//! An application asks for the front with every dialog. macOS grants that when
//! the pointer happens to rest over a window of that application, as if the
//! user had clicked there. A small clear window under the pointer, shown only
//! while a step may open a dialog, makes macOS refuse.
use crate::ax;
use dispatch2::run_on_main;
use objc2::{rc::Retained, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::{cell::OnceCell, thread::sleep, time::Duration};

const SIDE: f64 = 24.0;

/// It is made once and then only shown and hidden.
fn window(mtm: MainThreadMarker) -> Retained<NSPanel> {
    thread_local! {
        static WINDOW: OnceCell<Retained<NSPanel>> = const { OnceCell::new() };
    }
    WINDOW.with(|window| {
        let make = || {
            let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
                NSPanel::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDE, SIDE)),
                NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                NSBackingStoreType::Buffered,
                false,
            );
            panel.setOpaque(false);
            panel.setHasShadow(false);
            panel.setHidesOnDeactivate(false);
            panel.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.5, 0.01)));
            // Said explicitly, or macOS looks through a clear window.
            panel.setIgnoresMouseEvents(false);
            panel.setLevel(NSStatusWindowLevel);
            panel.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::IgnoresCycle
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            panel
        };
        window.get_or_init(make).clone()
    })
}

/// The number of the window that a click would reach now.
fn under_pointer(mtm: MainThreadMarker) -> isize {
    NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(NSEvent::mouseLocation(), 0, mtm)
}

/// A window on the screen, as the window server knows it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Found {
    pub pid: i32,
    pub number: u32,
    pub level: i64,
}

/// The window that a click of the user at this point reaches. What lets clicks
/// through, such as our own drawing, does not count, and a cover makes way.
pub fn window_at(at: (f64, f64)) -> Option<Found> {
    let number = run_on_main(move |mtm| {
        if window(mtm).isVisible() {
            window(mtm).orderOut(None);
        }
        // AppKit counts from the bottom of the first screen.
        let top = NSScreen::screens(mtm).iter().next()?.frame().size.height;
        let at = NSPoint::new(at.0, top - at.1);
        Some(NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(
            at, 0, mtm,
        ))
    })?;
    let (pid, level) = ax::window_owner(number)?;
    let number = u32::try_from(number).ok()?;
    Some(Found { pid, number, level })
}

/// The window is there until this is dropped.
pub struct Cover(());
impl Cover {
    /// `None` when the pointer is not over that application, as usual.
    pub fn over(pid: i32) -> Option<Self> {
        if ax::window_owner(run_on_main(under_pointer)).map(|(owner, _)| owner) != Some(pid) {
            return None;
        }
        run_on_main(|mtm| {
            let (window, at) = (window(mtm), NSEvent::mouseLocation());
            window.setFrameOrigin(NSPoint::new(at.x - SIDE / 2.0, at.y - SIDE / 2.0));
            window.orderFrontRegardless();
        });
        let cover = Self(());
        for _ in 0..30 {
            if run_on_main(|mtm| under_pointer(mtm) == window(mtm).windowNumber()) {
                break;
            }
            sleep(Duration::from_millis(2));
        }
        Some(cover)
    }
}
impl Drop for Cover {
    fn drop(&mut self) {
        run_on_main(|mtm| window(mtm).orderOut(None));
    }
}
