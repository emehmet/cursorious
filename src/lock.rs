//! Working in front. The agent then uses the real pointer and keyboard, so the
//! screen is kept for it: a sign at the bottom of the screen says so, what the
//! user clicks or types reaches no application, and a click brings a warning.
//!
//! Two presses of Escape or a click on the stop button end it at once. The
//! input is held back by an event listener of this process. If the process
//! ends in any way, macOS removes the listener and the input is free again.
use crate::{ax, consent, mouse, show, stop, turkish};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSScreen, NSWorkspace};
use objc2_core_foundation::{CFRetained, CFType, CGAffineTransform, CGPoint, CGSize};
use objc2_core_graphics::CGColor;
use objc2_foundation::{ns_string, NSArray, NSNumber, NSString, NSUserDefaults};
use objc2_quartz_core::{
    kCAFillModeForwards, CABasicAnimation, CAKeyframeAnimation, CALayer, CAMediaTiming, CATextLayer,
};
use std::{
    cell::RefCell,
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        mpsc::channel,
        Mutex, MutexGuard,
    },
    thread::spawn,
    time::{Duration, Instant},
};

/// The agent thinks between two calls. The screen stays its own meanwhile.
const LINGER: Duration = Duration::from_secs(8);
const WARNING: Duration = Duration::from_millis(3500);
const MODE: &str = "workInBackground";

// ---------------------------------------------------------------- the choice

/// What the user has chosen. `None` until they have answered.
fn chosen() -> Option<bool> {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(MODE);
    defaults
        .objectForKey(&key)
        .is_some()
        .then(|| defaults.boolForKey(&key))
}

pub fn in_background() -> bool {
    chosen().unwrap_or(true)
}

fn choose(background: bool) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(background, &NSString::from_str(MODE));
}

/// The menu item.
pub fn toggle() {
    choose(!in_background());
}

/// Asks once how the agent should work, and remembers the answer. Without one
/// it works in the background, which disturbs nobody. Blocks meanwhile.
pub fn ask_for_mode(ticket: u64) -> bool {
    static UNANSWERED: AtomicBool = AtomicBool::new(false);
    if let Some(background) = chosen() {
        return background;
    }
    if UNANSWERED.load(SeqCst) {
        return true;
    }
    let (header, message, back, front) = if turkish() {
        (
            "Arkada çalışayım mı?",
            "Arkada çalışırsam sen Mac’ini kullanmaya devam edersin.\n\nÖnde çalışırsam ekran o sırada bana ayrılır: tıklamaların ve yazdıkların uygulamalara gitmez. Esc’e iki kez basarak ya da ekranın altındaki Durdur düğmesiyle hemen durdurabilirsin.\n\nSeçimini menüden değiştirebilirsin.",
            "Arkada çalış",
            "Önde çalış",
        )
    } else {
        (
            "Work in the background?",
            "In the background, you can keep using your Mac.\n\nIn front, the screen is reserved meanwhile: your clicks and keys reach no application. Press Esc twice or click Stop at the bottom of the screen to end it at once.\n\nYou can change this in the menu.",
            "In the Background",
            "In Front",
        )
    };
    match consent::answer(header, message, front, back, ticket) {
        Some(front) => choose(!front),
        None => UNANSWERED.store(true, SeqCst),
    }
    in_background()
}

// ------------------------------------------------------------------ the lock

struct State {
    /// Calls that are running now.
    holds: usize,
    ends: Instant,
    listening: bool,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
static LOCKED: AtomicBool = AtomicBool::new(false);
/// The kinds of mouse buttons whose press was held back. Their release must not
/// arrive alone either.
static HELD: AtomicU32 = AtomicU32::new(0);
/// Where the stop buttons are: left, top, right and bottom on the screen.
static BUTTONS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The screen belongs to the agent while this exists and shortly after.
pub struct Hold(());
impl Hold {
    pub fn start(label: &str) -> Result<Self, String> {
        let mut state = guard(&STATE);
        let state = state.get_or_insert_with(|| State {
            holds: 0,
            ends: Instant::now(),
            listening: false,
        });
        if !state.listening {
            let (send, receive) = channel();
            spawn(move || listen(&send));
            if receive.recv() != Ok(true) {
                return Err("The screen could not be reserved, so nothing was done. Ask the user to check the Accessibility permission of Cursorious, or to choose working in the background in its menu.".into());
            }
            state.listening = true;
        }
        state.holds += 1;
        if !LOCKED.swap(true, SeqCst) {
            let label = label.to_string();
            show::on_main(move |mtm| appear(mtm, &label));
        }
        Ok(Self(()))
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(state) = guard(&STATE).as_mut() {
            state.holds = state.holds.saturating_sub(1);
            state.ends = Instant::now() + LINGER;
        }
    }
}

/// The user has the screen again at once.
pub fn release() {
    let _state = guard(&STATE);
    free();
}
fn free() {
    if LOCKED.swap(false, SeqCst) {
        guard(&BUTTONS).clear();
        show::on_main(|_| vanish());
    }
}

type Ref = *mut c_void;
type Callback = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events: u64,
        callback: Callback,
        info: Ref,
    ) -> Ref;
    fn CGEventTapEnable(tap: Ref, enable: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetFlags(event: Ref) -> u64;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopDefaultMode: Ref;
    fn CFMachPortCreateRunLoopSource(alloc: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRunInMode(mode: Ref, seconds: f64, once: u8) -> i32;
    fn CFRelease(value: *const c_void);
}

const KEY_DOWN: u32 = 10;
const SCROLL: u32 = 22;
/// Press, release and drag of the left, the right and any other button.
const BUTTON_EVENTS: [[u32; 3]; 3] = [[1, 2, 6], [3, 4, 7], [25, 26, 27]];
const SENDER: u32 = 41;
const KEY_CODE: u32 = 9;
const IS_REPEAT: u32 = 8;
const ESCAPE: i64 = 53;
const COMMAND: u64 = 0x10_0000;
const DISABLED: [u32; 2] = [0xFFFF_FFFE, 0xFFFF_FFFF];

/// What happens to an event of the user.
#[derive(Debug, PartialEq)]
enum Fate {
    Pass,
    Hold,
    /// Held back, and the user learns why.
    Warn,
}

/// The pointer still moves, so that the user can reach the stop button, and
/// keys that were already down can be released.
fn fate(kind: u32, locked: bool, held: &AtomicU32) -> Fate {
    for (i, [press, release, drag]) in BUTTON_EVENTS.into_iter().enumerate() {
        let bit = 1 << i;
        let is_held = held.load(SeqCst) & bit != 0;
        if kind == press && locked {
            held.fetch_or(bit, SeqCst);
            return Fate::Warn;
        }
        if kind == release && is_held {
            held.fetch_and(!bit, SeqCst);
            return Fate::Hold;
        }
        if kind == drag && is_held {
            return Fate::Hold;
        }
    }
    match kind {
        KEY_DOWN if locked => Fate::Warn,
        SCROLL if locked => Fate::Hold,
        _ => Fate::Pass,
    }
}

/// `info` points to the listener, which is set right after it was created.
extern "C" fn on_event(_proxy: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    let nothing = ptr::null_mut();
    unsafe {
        if DISABLED.contains(&kind) {
            let tap = (*info.cast::<AtomicU64>()).load(SeqCst) as Ref;
            if !tap.is_null() {
                CGEventTapEnable(tap, true);
            }
            return event;
        }
        if CGEventGetIntegerValueField(event, SENDER) == i64::from(std::process::id()) {
            return event;
        }
        match fate(kind, LOCKED.load(SeqCst), &HELD) {
            Fate::Pass => return event,
            Fate::Hold => return nothing,
            Fate::Warn => {}
        }
        if kind == KEY_DOWN {
            let is_escape = CGEventGetIntegerValueField(event, KEY_CODE) == ESCAPE;
            if is_escape && CGEventGetFlags(event) & COMMAND != 0 {
                // The window for forcing an application to quit.
                return event;
            }
            if CGEventGetIntegerValueField(event, IS_REPEAT) != 0 {
                return nothing;
            }
            if is_escape && stop::escape_of_user() {
                eprintln!("Stopped with a double Escape.");
                return nothing;
            }
        } else {
            let (x, y) = mouse::place(event);
            let on_stop = guard(&BUTTONS)
                .iter()
                .any(|[l, t, r, b]| x >= *l && x < *r && y >= *t && y < *b);
            if on_stop {
                eprintln!("Stopped with the button.");
                stop::stop();
                return nothing;
            }
        }
        show::on_main(|_| warn());
        nothing
    }
}

/// Runs on a thread of its own, so that a busy application holds up nothing.
fn listen(ready: &std::sync::mpsc::Sender<bool>) {
    let kinds = BUTTON_EVENTS
        .into_iter()
        .flatten()
        .chain([KEY_DOWN, SCROLL]);
    let events = kinds.fold(0u64, |mask, kind| mask | 1 << kind);
    let own = AtomicU64::new(0);
    unsafe {
        // The session, first in line, and allowed to hold events back.
        let info = (&own as *const AtomicU64).cast_mut().cast();
        let tap = CGEventTapCreate(1, 0, 0, events, on_event, info);
        if tap.is_null() {
            let _ = ready.send(false);
            return;
        }
        own.store(tap as u64, SeqCst);
        let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        let _ = ready.send(true);
        let mut free_since: Option<Instant> = None;
        loop {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0);
            let mut state = guard(&STATE);
            let Some(state) = state.as_mut() else {
                continue;
            };
            let over = state.holds == 0 && Instant::now() > state.ends;
            if over || ax::screen_locked() {
                free();
            }
            if LOCKED.load(SeqCst) {
                free_since = None;
                continue;
            }
            // A button that is still down is waited for, but not for long.
            let since = *free_since.get_or_insert_with(Instant::now);
            if HELD.load(SeqCst) == 0 || since.elapsed() > Duration::from_secs(2) {
                HELD.store(0, SeqCst);
                state.listening = false;
                break;
            }
        }
        CGEventTapEnable(tap, false);
        CFMachPortInvalidate(tap);
        CFRelease(source);
        CFRelease(tap);
    }
}

// --------------------------------------------------------------- the drawing

/// One for each screen.
struct Sign {
    panel: Retained<show::Panel>,
    pill: Retained<CALayer>,
    bubble: Retained<CALayer>,
}

thread_local! {
    static SIGNS: RefCell<Vec<Sign>> = const { RefCell::new(Vec::new()) };
}
/// The newest warning. An older one must not hide it.
static WARNINGS: AtomicU64 = AtomicU64::new(0);

fn color(r: f64, g: f64, b: f64, a: f64) -> CFRetained<CGColor> {
    CGColor::new_srgb(r, g, b, a)
}

fn label(text: &str, size: f64, strong: bool) -> (Retained<CATextLayer>, CGSize) {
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

fn still() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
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

/// The pointer of the agent in a hurry, like the icon in the menu bar. It is
/// 40 points wide and 36 high.
fn logo() -> Retained<CALayer> {
    let orange = color(1.0, 0.42, 0.1, 1.0);
    let logo = CALayer::layer();
    logo.setBounds(show::rect(0.0, 0.0, 40.0, 36.0));
    let lines = [(3.0, 10.0, 9.0), (0.0, 17.0, 13.0), (5.0, 24.0, 10.0)];
    for (i, (x, y, width)) in lines.into_iter().enumerate() {
        let line = CALayer::layer();
        line.setBackgroundColor(Some(&orange));
        line.setCornerRadius(1.4);
        line.setFrame(show::rect(x, y, width, 2.8));
        if !still() {
            let delay = 0.18 * i as f64;
            repeat(&line, "opacity", 0.25, 1.0, 0.45, delay);
            repeat(&line, "transform.translation.x", -2.5, 2.0, 0.45, delay);
        }
        logo.addSublayer(&line);
    }
    let arrow = show::arrow();
    arrow.setFillColor(Some(&orange));
    arrow.setStrokeColor(Some(&color(1.0, 1.0, 1.0, 1.0)));
    arrow.setLineWidth(1.4);
    arrow.setContentsScale(2.0);
    arrow.setPosition(CGPoint::new(15.0, 6.0));
    arrow.setAffineTransform(CGAffineTransform {
        a: 1.22,
        b: 0.0,
        c: 0.0,
        d: 1.22,
        tx: 0.0,
        ty: 0.0,
    });
    arrow.setShadowColor(Some(&orange));
    arrow.setShadowOffset(CGSize::new(0.0, 0.0));
    arrow.setShadowRadius(7.0);
    arrow.setShadowOpacity(0.7);
    if !still() {
        repeat(&arrow, "shadowOpacity", 0.3, 0.95, 0.9, 0.0);
    }
    logo.addSublayer(&arrow);
    logo
}

fn surface(tint: &CGColor, radius: f64) -> Retained<CALayer> {
    let layer = CALayer::layer();
    layer.setBackgroundColor(Some(tint));
    layer.setCornerRadius(radius);
    layer.setShadowColor(Some(&color(0.0, 0.0, 0.0, 1.0)));
    layer.setShadowOpacity(0.35);
    layer.setShadowRadius(14.0);
    layer.setShadowOffset(CGSize::new(0.0, 5.0));
    layer
}

fn appear(mtm: MainThreadMarker, who: &str) {
    const HEIGHT: f64 = 56.0;
    let (title, button_title, warning, way_out) = if turkish() {
        (
            format!("{who} ekranı kullanıyor"),
            "Durdur",
            format!("Ekran şu an kullanılıyor, {who} çalışıyor"),
            "Durdurmak için Esc’e iki kez bas ya da Durdur’a tıkla",
        )
    } else {
        (
            format!("{who} is using the screen"),
            "Stop",
            format!("The screen is in use, {who} is working"),
            "Press Esc twice or click Stop to end it",
        )
    };
    vanish();
    if !LOCKED.load(SeqCst) {
        return;
    }
    let screens = NSScreen::screens(mtm);
    let Some(top) = screens.iter().next().map(|s| s.frame().size.height) else {
        return;
    };
    let mut buttons = Vec::new();
    let mut signs = Vec::new();
    for screen in &screens {
        let (full, usable) = (screen.frame(), screen.visibleFrame());
        let (panel, root) = show::clear_panel(mtm, full.size);
        panel.setFrame_display(full, false);
        // Above menus, the Dock and dialogs.
        panel.setLevel(102);
        // A light veil shows that the screen is taken.
        root.setBackgroundColor(Some(&color(0.0, 0.0, 0.0, 0.14)));

        let (text, text_size) = label(&title, 14.0, true);
        let (stop, stop_size) = label(button_title, 13.0, true);
        let button_width = stop_size.width + 46.0;
        let width = 16.0 + 40.0 + 12.0 + text_size.width + 18.0 + button_width + 10.0;
        // Above the Dock.
        let bottom = usable.origin.y - full.origin.y + 22.0;
        let (left, upper) = (
            (full.size.width - width) / 2.0,
            full.size.height - bottom - HEIGHT,
        );
        let pill = surface(&color(0.09, 0.1, 0.13, 0.95), HEIGHT / 2.0);
        pill.setFrame(show::rect(left, upper, width, HEIGHT));
        let logo = logo();
        logo.setPosition(CGPoint::new(16.0 + 20.0, HEIGHT / 2.0));
        pill.addSublayer(&logo);
        text.setFrame(show::rect(
            68.0,
            (HEIGHT - text_size.height) / 2.0,
            text_size.width,
            text_size.height,
        ));
        pill.addSublayer(&text);
        let button = CALayer::layer();
        button.setBackgroundColor(Some(&color(0.86, 0.16, 0.14, 1.0)));
        button.setCornerRadius(18.0);
        let button_left = width - 10.0 - button_width;
        button.setFrame(show::rect(button_left, 10.0, button_width, 36.0));
        let square = CALayer::layer();
        square.setBackgroundColor(Some(&color(1.0, 1.0, 1.0, 1.0)));
        square.setCornerRadius(2.0);
        square.setFrame(show::rect(14.0, 13.0, 10.0, 10.0));
        button.addSublayer(&square);
        stop.setFrame(show::rect(
            32.0,
            (36.0 - stop_size.height) / 2.0,
            stop_size.width,
            stop_size.height,
        ));
        button.addSublayer(&stop);
        pill.addSublayer(&button);
        root.addSublayer(&pill);

        let (first, first_size) = label(&warning, 14.0, true);
        let (second, second_size) = label(way_out, 13.0, false);
        let wide = first_size.width.max(second_size.width) + 36.0;
        let bubble = surface(&color(0.8, 0.27, 0.02, 0.98), 16.0);
        bubble.setFrame(show::rect(
            (full.size.width - wide) / 2.0,
            upper - 14.0 - 62.0,
            wide,
            62.0,
        ));
        for (line, size, y) in [(first, first_size, 11.0), (second, second_size, 33.0)] {
            let x = (wide - size.width) / 2.0;
            line.setFrame(show::rect(x, y, size.width, size.height));
            bubble.addSublayer(&line);
        }
        bubble.setOpacity(0.0);
        root.addSublayer(&bubble);

        // Events count from the top of the first screen.
        let (x, y) = (
            full.origin.x + left + button_left,
            top - full.origin.y - full.size.height + upper + 10.0,
        );
        buttons.push([x, y, x + button_width, y + 36.0]);
        panel.orderFrontRegardless();
        signs.push(Sign {
            panel,
            pill,
            bubble,
        });
    }
    *guard(&BUTTONS) = buttons;
    SIGNS.with(|s| *s.borrow_mut() = signs);
}

fn vanish() {
    SIGNS.with(|signs| {
        for sign in signs.borrow_mut().drain(..) {
            sign.panel.orderOut(None);
        }
    });
}

/// Says why the click did nothing.
fn warn() {
    let number = WARNINGS.fetch_add(1, SeqCst) + 1;
    SIGNS.with(|signs| {
        for sign in signs.borrow().iter() {
            show::change(0.15, || sign.bubble.setOpacity(1.0));
            if still() {
                continue;
            }
            let key = ns_string!("transform.translation.x");
            let shake = CAKeyframeAnimation::animationWithKeyPath(Some(key));
            let values: Vec<_> = [0.0, -9.0, 8.0, -5.0, 3.0, 0.0]
                .map(NSNumber::new_f64)
                .into_iter()
                .collect();
            let values: Vec<_> = values.iter().map(|v| v.as_ref()).collect();
            unsafe { shake.setValues(Some(&NSArray::from_slice(&values))) };
            shake.setDuration(0.38);
            shake.setFillMode(unsafe { kCAFillModeForwards });
            sign.pill.addAnimation_forKey(&shake, Some(key));
        }
    });
    spawn(move || {
        std::thread::sleep(WARNING);
        show::on_main(move |_| {
            if WARNINGS.load(SeqCst) == number {
                SIGNS.with(|signs| {
                    for sign in signs.borrow().iter() {
                        show::change(0.3, || sign.bubble.setOpacity(0.0));
                    }
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_release_is_held_back_only_with_its_press() {
        let held = AtomicU32::new(0);
        // Pressed before the screen was reserved.
        assert_eq!(fate(2, true, &held), Fate::Pass);
        assert_eq!(fate(1, true, &held), Fate::Warn);
        assert_eq!(fate(6, true, &held), Fate::Hold);
        // The stop button has freed the screen in the meantime.
        assert_eq!(fate(2, false, &held), Fate::Hold);
        assert_eq!(fate(1, false, &held), Fate::Pass);
        assert_eq!(fate(2, false, &held), Fate::Pass);
    }
    #[test]
    fn keys_are_held_back_only_while_the_screen_is_reserved() {
        let held = AtomicU32::new(0);
        assert_eq!(fate(KEY_DOWN, true, &held), Fate::Warn);
        assert_eq!(fate(11, true, &held), Fate::Pass, "a key is released");
        assert_eq!(fate(5, true, &held), Fate::Pass, "the pointer moves");
        assert_eq!(fate(KEY_DOWN, false, &held), Fate::Pass);
    }
}
