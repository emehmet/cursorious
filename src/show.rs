//! Shows the user where the agent works: a frame around its window and a
//! pointer of its own.
//!
//! It is only a drawing. It takes no clicks and no keyboard, and no step waits
//! for it. The panel stands directly above the window it belongs to, so that
//! whatever covers the window covers the drawing as well.
use crate::ax::{self, Rect};
use dispatch2::DispatchQueue;
use objc2::{define_class, msg_send, rc::Retained, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSPanel,
    NSScreen, NSView, NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_core_foundation::{CFRetained, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGMutablePath, CGPath};
use objc2_foundation::{ns_string, NSNumber, NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use objc2_quartz_core::{
    kCAAlignmentCenter, kCALineJoinRound, CABasicAnimation, CAKeyframeAnimation, CALayer,
    CAMediaTiming, CAShapeLayer, CATextLayer, CATransaction,
};
use std::{
    cell::{Cell, OnceCell},
    ptr::null,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering::SeqCst},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        OnceLock,
    },
    thread::spawn,
    time::{Duration, Instant},
};

/// Room around the window for the pointer and its label.
const MARGIN: f64 = 160.0;
/// Between two calls the agent thinks for a while. The frame stays until then.
const LINGER: Duration = Duration::from_millis(4000);
/// How often the drawing follows a window that the user moves.
const TICK: Duration = Duration::from_millis(60);
const RINGS: usize = 4;
const HIDDEN: &str = "hideAgentPointer";

static ACTIVE: AtomicBool = AtomicBool::new(false);
static PANEL: AtomicI64 = AtomicI64::new(0);

pub fn enabled() -> bool {
    !NSUserDefaults::standardUserDefaults().boolForKey(&NSString::from_str(HIDDEN))
}

/// The menu item.
pub fn toggle() {
    let hide = enabled();
    NSUserDefaults::standardUserDefaults().setBool_forKey(hide, &NSString::from_str(HIDDEN));
    if hide {
        stop();
    }
}

enum News {
    Work {
        window: u32,
        label: String,
    },
    Point {
        window: Option<u32>,
        at: (f64, f64),
        press: bool,
    },
    Path(Vec<(f64, f64)>),
    Rest,
    Stop,
}

fn tell(news: News) {
    static WORKER: OnceLock<Sender<News>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (send, receive) = channel();
        spawn(move || follow(&receive));
        send
    });
    let _ = worker.send(news);
}

/// The agent works in an application until this is dropped.
pub struct Session(());
impl Session {
    pub fn start(pid: i32, label: &str) -> Option<Self> {
        let window = enabled().then(|| ax::window_number(pid)).flatten()?;
        ACTIVE.store(true, SeqCst);
        let label = label.to_string();
        tell(News::Work { window, label });
        Some(Self(()))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        tell(News::Rest);
    }
}

/// Whether a drawing is wanted, so that nobody measures anything for nothing.
pub fn active() -> bool {
    ACTIVE.load(SeqCst)
}

/// The agent goes to this point of the screen, and presses there.
pub fn point(pid: i32, at: (f64, f64), press: bool) {
    if active() {
        let window = ax::window_number(pid);
        tell(News::Point { window, at, press });
    }
}

/// The agent drags along these points.
pub fn path(points: &[(f64, f64)]) {
    if active() {
        tell(News::Path(points.to_vec()));
    }
}

/// Nothing is shown any more.
pub fn stop() {
    if ACTIVE.swap(false, SeqCst) {
        tell(News::Stop);
    }
}

pub fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    });
}

fn draw(work: impl FnOnce(&Drawing) + Send + 'static) {
    on_main(move |mtm| {
        thread_local! {
            static DRAWING: OnceCell<Drawing> = const { OnceCell::new() };
        }
        DRAWING.with(|d| work(d.get_or_init(|| Drawing::new(mtm))));
    });
}

type Change = Box<dyn FnOnce(&Drawing) + Send>;

/// Keeps the drawing on its window. It asks only the window server, which
/// answers at once even when the application is busy.
fn follow(news: &Receiver<News>) {
    let mut window: Option<u32> = None;
    let mut ends: Option<Instant> = None;
    let mut shown: Option<ax::Place> = None;
    loop {
        let next = match window {
            Some(_) => news.recv_timeout(TICK),
            None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut then: Option<Change> = None;
        match next {
            Ok(News::Work {
                window: number,
                label,
            }) => {
                (window, ends) = (Some(number), None);
                then = Some(Box::new(move |d| d.name(&label)));
            }
            Ok(News::Point {
                window: number,
                at,
                press,
            }) => {
                window = number.or(window);
                then = Some(Box::new(move |d| d.go(at, press)));
            }
            Ok(News::Path(points)) => then = Some(Box::new(move |d| d.trace(&points))),
            Ok(News::Rest) => ends = Some(Instant::now() + LINGER),
            Ok(News::Stop) => window = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if ends.is_some_and(|at| Instant::now() > at) {
            (window, ends) = (None, None);
            ACTIVE.store(false, SeqCst);
        }
        let place = window.and_then(|number| ax::place_of(number, PANEL.load(SeqCst)));
        match place {
            Some(place) if shown != Some(place) || !place.below_panel => {
                draw(move |d| d.stand(place));
            }
            None if shown.is_some() => draw(Drawing::hide),
            _ => {}
        }
        shown = place;
        if let Some(then) = then.filter(|_| place.is_some()) {
            draw(then);
        }
    }
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    pub struct Panel;

    impl Panel {
        /// macOS would push a panel that reaches beyond the screen back inside,
        /// and the frame would no longer fit its window.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, wanted: NSRect, _screen: Option<&NSScreen>) -> NSRect {
            wanted
        }
    }
);

define_class!(
    /// Counts from the top, as the positions of windows and controls do.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct Canvas;

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

struct Drawing {
    panel: Retained<Panel>,
    frame: Retained<CALayer>,
    pointer: Retained<CALayer>,
    tag: Retained<CALayer>,
    text: Retained<CATextLayer>,
    rings: Vec<Retained<CAShapeLayer>>,
    next_ring: Cell<usize>,
    /// The top left corner of the panel, counted from the top of the screen.
    corner: Cell<(f64, f64)>,
    window: Cell<Option<ax::Place>>,
    placed: Cell<bool>,
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(w, h))
}

/// Changes layers at once or within `seconds`.
pub fn change(seconds: f64, work: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(seconds <= 0.0);
    CATransaction::setAnimationDuration(seconds);
    work();
    CATransaction::commit();
}

pub fn color(r: f64, g: f64, b: f64, a: f64) -> CFRetained<CGColor> {
    CGColor::new_srgb(r, g, b, a)
}

pub fn label(text: &str, size: f64, strong: bool) -> (Retained<CATextLayer>, CGSize) {
    let layer = CATextLayer::layer();
    let weight = unsafe {
        match strong {
            true => NSFontWeightSemibold,
            false => NSFontWeightMedium,
        }
    };
    let font = NSFont::systemFontOfSize_weight(size, weight);
    // An NSFont is a CTFont as well.
    unsafe { layer.setFont(Some(&*Retained::as_ptr(&font).cast::<CFType>())) };
    layer.setFontSize(size);
    layer.setForegroundColor(Some(&color(1.0, 1.0, 1.0, 1.0)));
    layer.setContentsScale(2.0);
    unsafe { layer.setString(Some(NSString::from_str(text).as_ref())) };
    let size = layer.preferredFrameSize();
    (layer, size)
}

pub fn still() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

pub fn repeat(layer: &CALayer, key: &str, from: f64, to: f64, seconds: f64, delay: f64) {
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

/// A panel that nobody can click, and the layer to draw on.
pub fn clear_panel(mtm: MainThreadMarker, size: NSSize) -> (Retained<Panel>, Retained<CALayer>) {
    let area = NSRect::new(NSPoint::new(0.0, 0.0), size);
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let panel: Retained<Panel> = unsafe {
        msg_send![
            Panel::alloc(mtm),
            initWithContentRect: area,
            styleMask: style,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    // Otherwise closing it would free it a second time.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setHidesOnDeactivate(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setIgnoresMouseEvents(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    let root = CALayer::layer();
    let view: Retained<Canvas> = unsafe { msg_send![Canvas::alloc(mtm), initWithFrame: area] };
    view.setLayer(Some(&root));
    view.setWantsLayer(true);
    panel.setContentView(Some(&view));
    (panel, root)
}

fn add_corners(path: &CGMutablePath, corners: &[(f64, f64)]) {
    for (i, (x, y)) in corners.iter().enumerate() {
        unsafe {
            match i {
                0 => CGMutablePath::move_to_point(Some(path), null(), *x, *y),
                _ => CGMutablePath::add_line_to_point(Some(path), null(), *x, *y),
            }
        }
    }
    CGMutablePath::close_subpath(Some(path));
}

/// A pointer with its tip at 0, 0.
const ARROW: [(f64, f64); 7] = [
    (0.0, 0.0),
    (0.0, 17.6),
    (4.3, 13.7),
    (7.4, 21.2),
    (10.7, 19.8),
    (7.6, 12.5),
    (13.2, 12.5),
];
/// The lines of motion beside it. They begin along its slope.
fn line(i: usize) -> [(f64, f64); 4] {
    const HEIGHT: f64 = 1.5;
    let y = 0.4 + 3.5 * i as f64;
    let x = y * 1.06 + 5.4;
    let end = x + 9.0;
    [
        (x, y),
        (end, y),
        (end, y + HEIGHT),
        (x + HEIGHT * 1.06, y + HEIGHT),
    ]
}

fn shape(path: &CGMutablePath, color: &CGColor, outline: f64) -> Retained<CAShapeLayer> {
    let shape = CAShapeLayer::layer();
    shape.setPath(Some(path));
    shape.setFillColor(Some(color));
    shape.setStrokeColor(Some(color));
    // The stroke also rounds the corners.
    shape.setLineWidth(outline);
    shape.setLineJoin(unsafe { kCALineJoinRound });
    shape.setContentsScale(2.0);
    shape
}

/// The pointer of the agent, shaped like the icon in the menu bar: the arrow
/// and its four lines.
pub fn arrow(color: &CGColor) -> (Retained<CAShapeLayer>, Vec<Retained<CAShapeLayer>>) {
    let part = |corners: &[(f64, f64)], round: f64| {
        let path = CGMutablePath::new();
        add_corners(&path, corners);
        shape(&path, color, round)
    };
    (
        part(&ARROW, 0.9),
        (0..4).map(|i| part(&line(i), 0.5)).collect(),
    )
}

/// A white edge around all of it, to be seen on every background.
fn edge(color: &CGColor) -> Retained<CAShapeLayer> {
    let path = CGMutablePath::new();
    add_corners(&path, &ARROW);
    (0..4).for_each(|i| add_corners(&path, &line(i)));
    shape(&path, color, 3.2)
}

impl Drawing {
    fn new(mtm: MainThreadMarker) -> Self {
        let (panel, root) = clear_panel(mtm, NSSize::new(10.0, 10.0));
        let color = CGColor::new_srgb(1.0, 0.36, 0.08, 1.0);
        let white = CGColor::new_srgb(1.0, 1.0, 1.0, 1.0);
        let black = CGColor::new_srgb(0.0, 0.0, 0.0, 1.0);

        let frame = CALayer::layer();
        frame.setBorderColor(Some(&color));
        frame.setBorderWidth(3.0);
        frame.setCornerRadius(18.0);
        root.addSublayer(&frame);

        let rings: Vec<_> = (0..RINGS)
            .map(|_| {
                let ring = CAShapeLayer::layer();
                let path =
                    unsafe { CGPath::with_ellipse_in_rect(rect(-17.0, -17.0, 34.0, 34.0), null()) };
                ring.setPath(Some(&path));
                ring.setFillColor(None);
                ring.setStrokeColor(Some(&color));
                ring.setLineWidth(3.0);
                ring.setContentsScale(2.0);
                ring.setOpacity(0.0);
                root.addSublayer(&ring);
                ring
            })
            .collect();

        let pointer = CALayer::layer();
        pointer.setOpacity(0.0);
        let edge = edge(&white);
        edge.setShadowColor(Some(&black));
        edge.setShadowOpacity(0.35);
        edge.setShadowRadius(2.5);
        edge.setShadowOffset(CGSize::new(0.0, 1.0));
        pointer.addSublayer(&edge);
        let (arrow, lines) = arrow(&color);
        pointer.addSublayer(&arrow);
        lines.iter().for_each(|line| pointer.addSublayer(line));
        let tag = CALayer::layer();
        tag.setBackgroundColor(Some(&color));
        tag.setCornerRadius(9.0);
        let text = CATextLayer::layer();
        text.setFontSize(11.0);
        let font = NSFont::boldSystemFontOfSize(11.0);
        // An NSFont is a CTFont as well.
        unsafe { text.setFont(Some(&*Retained::as_ptr(&font).cast::<CFType>())) };
        text.setForegroundColor(Some(&white));
        text.setAlignmentMode(unsafe { kCAAlignmentCenter });
        text.setContentsScale(2.0);
        tag.addSublayer(&text);
        pointer.addSublayer(&tag);
        root.addSublayer(&pointer);

        PANEL.store(panel.windowNumber() as i64, SeqCst);
        Self {
            panel,
            frame,
            pointer,
            tag,
            text,
            rings,
            next_ring: Cell::new(0),
            corner: Cell::new((0.0, 0.0)),
            window: Cell::new(None),
            placed: Cell::new(false),
        }
    }

    /// Frames the window, from directly above it.
    fn stand(&self, place: ax::Place) {
        let mtm = self.panel.mtm();
        let screens = NSScreen::screens(mtm);
        let Some(first) = screens.iter().next() else {
            return;
        };
        // AppKit counts from the bottom of the first screen.
        let top = first.frame().size.height;
        let Rect { x, y, w, h } = place.rect;
        let corner = (x - MARGIN, y - MARGIN);
        let size = NSSize::new(w + 2.0 * MARGIN, h + 2.0 * MARGIN);
        let origin = NSPoint::new(corner.0, top - corner.1 - size.height);
        let moved = self.window.replace(Some(place)).map(|p| p.rect) != Some(place.rect);
        if moved {
            let old = self.corner.replace(corner);
            let was_shown = self.panel.isVisible();
            self.panel
                .setFrame_display(NSRect::new(origin, size), false);
            // What lies outside the screen, as in full screen, is not drawn.
            let (cx, cy) = place.rect.center();
            let screen = screens.iter().map(|s| s.frame()).find(|f| {
                let upper = top - f.origin.y - f.size.height;
                (f.origin.x..f.origin.x + f.size.width).contains(&cx)
                    && (upper..upper + f.size.height).contains(&cy)
            });
            let (mut l, mut t, mut r, mut b) = (x - 2.0, y - 2.0, x + w + 2.0, y + h + 2.0);
            if let Some(f) = screen {
                let upper = top - f.origin.y - f.size.height;
                (l, t) = (l.max(f.origin.x), t.max(upper));
                (r, b) = (
                    r.min(f.origin.x + f.size.width),
                    b.min(upper + f.size.height),
                );
            }
            change(0.0, || {
                self.frame
                    .setFrame(rect(l - corner.0, t - corner.1, r - l, b - t));
                // Within a moved window the pointer stays where it was. Between
                // two windows it stays on its place of the screen.
                if was_shown {
                    let p = self.pointer.position();
                    let (dx, dy) = (old.0 - corner.0, old.1 - corner.1);
                    self.pointer.setPosition(CGPoint::new(p.x + dx, p.y + dy));
                }
            });
        }
        self.panel.setLevel(place.level as isize);
        self.panel
            .orderWindow_relativeTo(NSWindowOrderingMode::Above, place.number as isize);
    }

    fn hide(&self) {
        self.panel.orderOut(None);
        self.window.set(None);
        self.placed.set(false);
        change(0.0, || self.pointer.setOpacity(0.0));
    }

    fn name(&self, label: &str) {
        change(0.0, || {
            unsafe {
                self.text
                    .setString(Some(NSString::from_str(label).as_ref()))
            };
            let size = self.text.preferredFrameSize();
            self.text.setFrame(rect(8.0, 2.0, size.width, size.height));
            self.tag
                .setFrame(rect(17.0, 23.0, size.width + 16.0, size.height + 5.0));
        });
    }

    /// Where a point of the screen is in the panel. Controls that are scrolled
    /// away have a place outside the window.
    fn inside(&self, at: (f64, f64)) -> Option<CGPoint> {
        let Rect { x, y, w, h } = self.window.get()?.rect;
        let within = (x..=x + w).contains(&at.0) && (y..=y + h).contains(&at.1);
        let corner = self.corner.get();
        within.then(|| CGPoint::new(at.0 - corner.0, at.1 - corner.1))
    }

    /// It glides from where it is now, so a quick row of steps flows.
    fn go(&self, at: (f64, f64), press: bool) {
        let Some(to) = self.inside(at) else {
            return;
        };
        if !self.placed.replace(true) {
            change(0.0, || {
                self.pointer
                    .setPosition(CGPoint::new(to.x + 50.0, to.y + 40.0));
            });
            CATransaction::flush();
        }
        let from = self.pointer.position();
        let way = (to.x - from.x).hypot(to.y - from.y);
        let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let seconds = if still {
            0.0
        } else {
            (way / 2500.0).clamp(0.12, 0.3)
        };
        change(seconds, || {
            self.pointer.setPosition(to);
            self.pointer.setOpacity(1.0);
        });
        if press {
            self.ring(to);
        }
    }

    fn ring(&self, at: CGPoint) {
        let i = self.next_ring.replace((self.next_ring.get() + 1) % RINGS);
        let ring = &self.rings[i];
        change(0.0, || ring.setPosition(at));
        for (key, from, to) in [("opacity", 0.9, 0.0), ("transform.scale", 0.3, 1.0)] {
            let key = NSString::from_str(key);
            let animation = CABasicAnimation::animationWithKeyPath(Some(&key));
            unsafe {
                animation.setFromValue(Some(NSNumber::new_f64(from).as_ref()));
                animation.setToValue(Some(NSNumber::new_f64(to).as_ref()));
            }
            animation.setDuration(0.55);
            ring.addAnimation_forKey(&animation, Some(&key));
        }
    }

    fn trace(&self, points: &[(f64, f64)]) {
        let corner = self.corner.get();
        let path = CGMutablePath::new();
        for (i, at) in points.iter().enumerate() {
            let (x, y) = (at.0 - corner.0, at.1 - corner.1);
            unsafe {
                match i {
                    0 => CGMutablePath::move_to_point(Some(&path), null(), x, y),
                    _ => CGMutablePath::add_line_to_point(Some(&path), null(), x, y),
                }
            }
        }
        let Some(end) = points.last() else {
            return;
        };
        self.placed.set(true);
        change(0.0, || {
            self.pointer.setOpacity(1.0);
            self.pointer
                .setPosition(CGPoint::new(end.0 - corner.0, end.1 - corner.1));
        });
        let key = ns_string!("position");
        let animation = CAKeyframeAnimation::animationWithKeyPath(Some(key));
        animation.setPath(Some(&path));
        animation.setDuration((points.len() as f64 * 0.012).clamp(0.4, 2.0));
        self.pointer.addAnimation_forKey(&animation, Some(key));
    }
}
