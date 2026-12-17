//! Whether the user is watching the agent, and the button for when they are not.
//!
//! Work begins in front, and a small button shows that it is going on. As long
//! as the user stays with the window the agent works in, every window it goes to comes to the front as well. Once the user
//! goes to another window, the agent goes on behind it and nothing comes
//! forward. A click on the button leads to the window the agent is using.
use crate::{
    ax,
    shield::{self, Claim},
    show, stop, turkish,
};
use dispatch2::run_on_main;
use objc2::{define_class, msg_send, rc::Retained, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSEvent, NSFont, NSFontWeightSemibold, NSScreen, NSStatusWindowLevel, NSView, NSWorkspace,
};
use objc2_core_foundation::{CFRetained, CFType, CGAffineTransform, CGPoint, CGSize};
use objc2_core_graphics::CGColor;
use objc2_foundation::{ns_string, NSNumber, NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use objc2_quartz_core::{CABasicAnimation, CALayer, CAMediaTiming, CATextLayer};
use std::{
    cell::{Cell, RefCell},
    sync::{Mutex, MutexGuard},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

/// Calls that follow each other within this time are one piece of work, so a
/// user who has left it is not disturbed by the next one.
const TOGETHER: Duration = Duration::from_secs(120);
/// The agent thinks between two calls. After this the button goes away, and it
/// comes back with the next call.
const THINKING: Duration = Duration::from_secs(12);
const TICK: Duration = Duration::from_millis(200);
const WARNING: Duration = Duration::from_millis(2500);
const PATIENCE: Duration = Duration::from_secs(30);

// ----------------------------------------------------------------- the work

#[derive(Clone)]
struct Work {
    pid: i32,
    window: Option<u32>,
    /// All windows of the application when the agent was last seen there.
    known: Vec<u32>,
    app: String,
    who: String,
    busy: bool,
    last: Instant,
    /// What was true when it was last looked at.
    watched: bool,
    /// The agent cannot go on before the user comes.
    waits: bool,
    /// The agent has said that this was its last call.
    finished: bool,
    /// All windows of this work, with their applications.
    used: Vec<(i32, u32)>,
}
static WORK: Mutex<Option<Work>> = Mutex::new(None);
/// Whether the thread that looks after the button runs.
static FOLLOWED: Mutex<bool> = Mutex::new(false);

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn current() -> Option<Work> {
    guard(&WORK).clone().filter(|w| !w.is_over())
}

/// Whether the window in front is the agent's. One it did not know is a dialog
/// or a document that its last steps have opened.
fn is_its_window(window: Option<u32>, known: &[u32], front: Option<u32>) -> bool {
    match (window, front) {
        (Some(window), Some(front)) => window == front || !known.contains(&front),
        _ => true,
    }
}

impl Work {
    fn is_over(&self) -> bool {
        !self.busy && self.last.elapsed() > TOGETHER
    }
    /// The button shows, and the windows are kept for the agent.
    fn goes_on(&self) -> bool {
        self.busy || !self.finished && self.last.elapsed() < THINKING
    }
    fn uses(&mut self, pid: i32, window: Option<u32>) {
        self.used.extend(window.map(|window| (pid, window)));
        self.used.sort_unstable();
        self.used.dedup();
    }
    fn claim(&self) -> Claim {
        let mut claim = Claim {
            windows: self.used.clone(),
            // Once the user is elsewhere, a new window may be their own.
            opens: (self.busy || self.watched).then(|| (self.pid, self.known.clone())),
            keyboard: None,
        };
        claim.keyboard = ax::focused_pid().filter(|pid| {
            ax::focused_number(*pid).is_some_and(|window| claim.holds(*pid, window))
                && ax::focus_in(*pid) != ax::Focus::Secret
        });
        claim
    }
    fn in_sight(&self) -> bool {
        if !ax::is_running(self.pid) {
            // Its application was closed, which says nothing about the user.
            return self.watched;
        }
        ax::has_focus(self.pid)
            && is_its_window(self.window, &self.known, ax::focused_number(self.pid))
    }
}

/// Whether the next steps may come to the front. New work always may.
pub fn user_watches() -> bool {
    current().is_none_or(|work| work.in_sight())
}

/// The window this application was last used in, if it is part of the work.
pub fn window_in(pid: i32) -> Option<u32> {
    current().filter(|w| w.pid == pid)?.window
}

/// A call runs until this is dropped.
pub struct Call {
    pid: i32,
    is_last: bool,
}
impl Call {
    pub fn start(pid: i32, app: &str, who: &str, watched: bool, is_last: bool) -> Self {
        let window = ax::window_number(pid);
        let before = current().filter(Work::goes_on);
        let mut work = Work {
            pid,
            window,
            known: ax::window_numbers(pid),
            app: app.into(),
            who: who.into(),
            busy: true,
            last: Instant::now(),
            watched,
            waits: false,
            finished: false,
            used: before.map(|work| work.used).unwrap_or_default(),
        };
        work.uses(pid, window);
        shield::set(Some(work.claim()));
        *guard(&WORK) = Some(work);
        let mut followed = guard(&FOLLOWED);
        if !*followed {
            *followed = true;
            spawn(follow);
        }
        Self { pid, is_last }
    }
}
impl Drop for Call {
    fn drop(&mut self) {
        let (window, known) = (ax::window_number(self.pid), ax::window_numbers(self.pid));
        // Nothing is left of it after a stop.
        if let Some(work) = guard(&WORK).as_mut() {
            work.uses(self.pid, window);
            work.window = window.or(work.window);
            work.known = known;
            work.busy = false;
            work.finished = self.is_last;
            work.last = Instant::now();
        }
    }
}

/// The agent has read a window, so it is still at it.
pub fn touch() {
    if let Some(work) = guard(&WORK).as_mut().filter(|w| !w.is_over()) {
        work.last = Instant::now();
    }
}

/// The user has stopped everything.
pub fn end() {
    *guard(&WORK) = None;
    shield::set(None);
    show::on_main(|_| vanish());
}

/// When the user last asked for the agent's window.
static VISIT: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether the user is on the way there, or has been asked to come. The window
/// then comes to the front because they want it, not on its own.
pub fn is_visit() -> bool {
    current().is_some_and(|work| work.waits)
        || guard(&VISIT).is_some_and(|at| at.elapsed() < Duration::from_millis(2500))
}

/// When the user last clicked or typed in a window of the agent.
static WARNED: Mutex<Option<Instant>> = Mutex::new(None);

/// The button tells them why nothing has happened.
pub fn warn() {
    *guard(&WARNED) = Some(Instant::now());
}

/// Something needs the front while the user is elsewhere. The button says so,
/// and this blocks until they come or some time has passed.
pub fn call_user(ticket: u64) -> Result<(), String> {
    let was_busy = current().is_some_and(|work| work.busy);
    let set = |waits: bool| {
        if let Some(work) = guard(&WORK).as_mut() {
            (work.waits, work.busy, work.last) = (waits, waits || was_busy, Instant::now());
        }
    };
    set(true);
    let until = Instant::now() + PATIENCE;
    let result = loop {
        stop::keep_awake();
        if stop::count() != ticket {
            break Err("Stopped by the user.".into());
        }
        if user_watches() {
            *guard(&VISIT) = Some(Instant::now());
            break Ok(());
        }
        if Instant::now() > until {
            break Err("The user was asked to come, with the button on the screen, and is still working in another window. Tell them to click that button, or go on in another way.".into());
        }
        sleep(Duration::from_millis(100));
    };
    set(false);
    result
}

/// Shows the button while the agent works.
fn follow() {
    let mut shown: Option<Face> = None;
    loop {
        let work = current();
        let going = work.as_ref().filter(|work| work.goes_on());
        let claim = going.map(Work::claim);
        // Unless it was all stopped while the windows were looked at.
        {
            let now = guard(&WORK);
            shield::set(claim.filter(|_| now.is_some()));
        }
        let warns = guard(&WARNED).is_some_and(|at| at.elapsed() < WARNING);
        let face = going.map(|work| Face {
            title: match turkish() {
                true if warns && !work.waits => format!("Burada {} çalışıyor", work.who),
                false if warns && !work.waits => format!("{} is working here", work.who),
                _ if !work.waits => format!("{} · {}", work.who, work.app),
                true => format!("{} seni bekliyor, tıkla", work.who),
                false => format!("{} needs you, click", work.who),
            },
            waits: work.waits,
            warns,
        });
        if face != shown {
            shown.clone_from(&face);
            show::on_main(move |mtm| match face {
                Some(face) => appear(mtm, &face),
                None => vanish(),
            });
        }
        if work.is_none() {
            let mut followed = guard(&FOLLOWED);
            if current().is_none() {
                *followed = false;
                return;
            }
        }
        sleep(TICK);
    }
}

// --------------------------------------------------------------- the button

#[derive(Clone, PartialEq)]
struct Face {
    title: String,
    waits: bool,
    warns: bool,
}

const HEIGHT: f64 = 46.0;
const STOP: f64 = 28.0;
const EDGE: f64 = 9.0;
/// Farther than this is no click any more.
const SHAKY: f64 = 4.0;
const PLACE: [&str; 2] = ["buttonX", "buttonY"];

struct Button {
    panel: Retained<show::Panel>,
    root: Retained<CALayer>,
}
thread_local! {
    static BUTTON: RefCell<Option<Button>> = const { RefCell::new(None) };
    /// Where the pointer and the button were when the mouse went down, and
    /// whether the button has been moved since.
    static DRAG: Cell<(NSPoint, NSPoint, bool)> =
        const { Cell::new((NSPoint::ZERO, NSPoint::ZERO, false)) };
}

define_class!(
    /// Counts from the top, like the other drawings.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct Surface;

    impl Surface {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
        /// One click is enough, as the button is never active.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if let Some(window) = self.window() {
                DRAG.set((NSEvent::mouseLocation(), window.frame().origin, false));
            }
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _event: &NSEvent) {
            let (from, origin, moved) = DRAG.get();
            let now = NSEvent::mouseLocation();
            let (dx, dy) = (now.x - from.x, now.y - from.y);
            if !moved && dx.hypot(dy) < SHAKY {
                return;
            }
            DRAG.set((from, origin, true));
            if let Some(window) = self.window() {
                window.setFrameOrigin(NSPoint::new(origin.x + dx, origin.y + dy));
            }
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let Some(window) = self.window() else {
                return;
            };
            if DRAG.get().2 {
                let frame = kept_on_screen(self.mtm(), window.frame());
                window.setFrameOrigin(frame.origin);
                let defaults = NSUserDefaults::standardUserDefaults();
                for (key, value) in PLACE.iter().zip([frame.origin.x, frame.origin.y]) {
                    defaults.setDouble_forKey(value, &NSString::from_str(key));
                }
            } else if event.locationInWindow().x > window.frame().size.width - STOP - 2.0 * EDGE {
                eprintln!("Stopped with the button.");
                stop::stop();
            } else {
                visit();
            }
        }
    }
);

/// Takes the user to the window the agent is using.
fn visit() {
    if let Some(work) = current() {
        visit_window(work.pid, work.window);
    }
}

/// Takes the user to one of the agent's windows.
pub fn visit_window(pid: i32, window: Option<u32>) {
    *guard(&VISIT) = Some(Instant::now());
    // A busy application may answer late.
    spawn(move || ax::show_window(pid, window));
}

/// Inside the screen it is on, or the first one if that is gone.
fn kept_on_screen(mtm: MainThreadMarker, frame: NSRect) -> NSRect {
    let screens: Vec<NSRect> = NSScreen::screens(mtm)
        .iter()
        .map(|s| s.visibleFrame())
        .collect();
    let (cx, cy) = (
        frame.origin.x + frame.size.width / 2.0,
        frame.origin.y + frame.size.height / 2.0,
    );
    let holds = |s: &&NSRect| {
        (s.origin.x..s.origin.x + s.size.width).contains(&cx)
            && (s.origin.y - 100.0..s.origin.y + s.size.height + 100.0).contains(&cy)
    };
    let Some(screen) = screens.iter().find(holds).or(screens.first()) else {
        return frame;
    };
    let within = |at: f64, size: f64, from: f64, room: f64| at.min(from + room - size).max(from);
    let (origin, size) = (screen.origin, screen.size);
    NSRect::new(
        NSPoint::new(
            within(frame.origin.x, frame.size.width, origin.x, size.width),
            within(frame.origin.y, frame.size.height, origin.y, size.height),
        ),
        frame.size,
    )
}

/// Where the user has put it, at first in the lower right corner.
fn place(mtm: MainThreadMarker, size: NSSize) -> NSRect {
    let defaults = NSUserDefaults::standardUserDefaults();
    let keys = PLACE.map(NSString::from_str);
    let origin = if defaults.objectForKey(&keys[0]).is_some() {
        NSPoint::new(
            defaults.doubleForKey(&keys[0]),
            defaults.doubleForKey(&keys[1]),
        )
    } else {
        let first = NSScreen::screens(mtm).iter().next();
        let area = first.map_or(NSRect::ZERO, |s| s.visibleFrame());
        NSPoint::new(
            area.origin.x + area.size.width - size.width - 20.0,
            area.origin.y + 20.0,
        )
    };
    kept_on_screen(mtm, NSRect::new(origin, size))
}

fn color(r: f64, g: f64, b: f64, a: f64) -> CFRetained<CGColor> {
    CGColor::new_srgb(r, g, b, a)
}

fn label(text: &str) -> (Retained<CATextLayer>, CGSize) {
    let layer = CATextLayer::layer();
    let font = NSFont::systemFontOfSize_weight(13.0, unsafe { NSFontWeightSemibold });
    // An NSFont is a CTFont as well.
    unsafe { layer.setFont(Some(&*Retained::as_ptr(&font).cast::<CFType>())) };
    layer.setFontSize(13.0);
    layer.setForegroundColor(Some(&color(1.0, 1.0, 1.0, 1.0)));
    layer.setContentsScale(2.0);
    unsafe { layer.setString(Some(NSString::from_str(text).as_ref())) };
    let size = layer.preferredFrameSize();
    (layer, size)
}

fn repeat(layer: &CALayer, key: &str, from: f64, to: f64, seconds: f64, delay: f64) {
    let key = NSString::from_str(key);
    let motion = CABasicAnimation::animationWithKeyPath(Some(&key));
    unsafe {
        motion.setFromValue(Some(NSNumber::new_f64(from).as_ref()));
        motion.setToValue(Some(NSNumber::new_f64(to).as_ref()));
    }
    motion.setDuration(seconds);
    motion.setTimeOffset(delay);
    motion.setAutoreverses(true);
    motion.setRepeatCount(f32::INFINITY);
    layer.addAnimation_forKey(&motion, Some(&key));
}

/// The pointer of the agent, like the icon in the menu bar. It is 34 points
/// wide and 30 high, and its lines move while the agent works.
fn logo(tint: &CGColor, moves: bool) -> Retained<CALayer> {
    let logo = CALayer::layer();
    logo.setBounds(show::rect(0.0, 0.0, 34.0, 30.0));
    let pointer = CALayer::layer();
    pointer.setPosition(CGPoint::new(3.0, 3.5));
    pointer.setAffineTransform(CGAffineTransform {
        a: 1.08,
        b: 0.0,
        c: 0.0,
        d: 1.08,
        tx: 0.0,
        ty: 0.0,
    });
    let (arrow, lines) = show::arrow(tint);
    pointer.addSublayer(&arrow);
    for (i, line) in lines.iter().enumerate() {
        if moves {
            let delay = 0.15 * i as f64;
            repeat(line, "opacity", 0.25, 1.0, 0.45, delay);
            repeat(line, "transform.translation.x", 0.0, 2.0, 0.45, delay);
        }
        pointer.addSublayer(line);
    }
    logo.addSublayer(&pointer);
    logo
}

fn appear(mtm: MainThreadMarker, face: &Face) {
    let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    let white = color(1.0, 1.0, 1.0, 1.0);
    let orange = color(1.0, 0.42, 0.1, 1.0);
    let (text, text_size) = label(&face.title);
    let width = (14.0 + 34.0 + 8.0 + text_size.width + 12.0 + STOP + EDGE).ceil();

    let pill = CALayer::layer();
    let tint = match face.waits || face.warns {
        true => color(0.8, 0.27, 0.02, 1.0),
        false => color(0.09, 0.1, 0.13, 0.96),
    };
    pill.setBackgroundColor(Some(&tint));
    pill.setCornerRadius(HEIGHT / 2.0);
    pill.setBorderWidth(1.0);
    pill.setBorderColor(Some(&color(1.0, 1.0, 1.0, 0.16)));
    pill.setFrame(show::rect(0.0, 0.0, width, HEIGHT));
    let logo = logo(
        if face.waits || face.warns {
            &white
        } else {
            &orange
        },
        !still,
    );
    logo.setPosition(CGPoint::new(14.0 + 17.0, HEIGHT / 2.0));
    text.setFrame(show::rect(
        56.0,
        (HEIGHT - text_size.height) / 2.0,
        text_size.width,
        text_size.height,
    ));
    pill.addSublayer(&logo);
    pill.addSublayer(&text);
    let stop = CALayer::layer();
    let red = match face.waits || face.warns {
        true => color(0.25, 0.05, 0.02, 1.0),
        false => color(0.86, 0.16, 0.14, 1.0),
    };
    stop.setBackgroundColor(Some(&red));
    stop.setCornerRadius(STOP / 2.0);
    stop.setFrame(show::rect(width - EDGE - STOP, EDGE, STOP, STOP));
    let square = CALayer::layer();
    square.setBackgroundColor(Some(&white));
    square.setCornerRadius(2.0);
    square.setFrame(show::rect(9.0, 9.0, 10.0, 10.0));
    stop.addSublayer(&square);
    pill.addSublayer(&stop);

    BUTTON.with_borrow_mut(|button| {
        let button = button.get_or_insert_with(|| {
            let size = NSSize::new(width, HEIGHT);
            let (panel, _) = show::clear_panel(mtm, size);
            let area = NSRect::new(NSPoint::ZERO, size);
            let view: Retained<Surface> =
                unsafe { msg_send![Surface::alloc(mtm), initWithFrame: area] };
            let root = CALayer::layer();
            view.setLayer(Some(&root));
            view.setWantsLayer(true);
            panel.setContentView(Some(&view));
            panel.setTitle(ns_string!("Cursorious"));
            panel.setIgnoresMouseEvents(false);
            panel.setHasShadow(true);
            // Above the windows of the user and the Dock, below their menus.
            panel.setLevel(NSStatusWindowLevel);
            Button { panel, root }
        });
        let size = NSSize::new(width, HEIGHT);
        let frame = match button.panel.isVisible() {
            // It may be under the pointer, or on the way to another place.
            true => NSRect::new(button.panel.frame().origin, size),
            false => place(mtm, size),
        };
        show::change(0.0, || {
            unsafe { button.root.setSublayers(None) };
            button.root.addSublayer(&pill);
        });
        button.panel.setFrame_display(frame, true);
        button.panel.invalidateShadow();
        button.panel.orderFrontRegardless();
    });
}

/// The button lets the pointer of the agent through until this is dropped.
pub struct Aside(());
impl Aside {
    /// `None` when the button is not over any of these points of the screen.
    pub fn from(points: &[(f64, f64)]) -> Option<Self> {
        let points = points.to_vec();
        let is_over = run_on_main(move |mtm| {
            let top = NSScreen::screens(mtm).iter().next()?.frame().size.height;
            BUTTON.with_borrow(|button| {
                let panel = &button.as_ref().filter(|b| b.panel.isVisible())?.panel;
                let NSRect { origin, size } = panel.frame();
                let holds = |(x, y): &(f64, f64)| {
                    (origin.x..origin.x + size.width).contains(x)
                        && (origin.y..origin.y + size.height).contains(&(top - y))
                };
                let is_over = points.iter().any(holds);
                is_over.then(|| panel.setIgnoresMouseEvents(true))
            })
        });
        is_over?;
        // The window server has to hear of it.
        sleep(Duration::from_millis(30));
        Some(Self(()))
    }
}
impl Drop for Aside {
    fn drop(&mut self) {
        show::on_main(|_| {
            BUTTON.with_borrow(|button| {
                if let Some(button) = button {
                    button.panel.setIgnoresMouseEvents(false);
                }
            });
        });
    }
}

fn vanish() {
    BUTTON.with_borrow(|button| {
        if let Some(button) = button {
            button.panel.orderOut(None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_window_of_the_agent_counts_as_watching() {
        let known = [7, 9];
        assert!(is_its_window(Some(7), &known, Some(7)));
        assert!(!is_its_window(Some(7), &known, Some(9)), "the user's own");
        assert!(is_its_window(Some(7), &known, Some(12)), "a new dialog");
        assert!(is_its_window(None, &known, Some(9)), "nothing to compare");
    }
}
