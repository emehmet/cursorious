//! Working in front. The agent then uses the real pointer and keyboard, so the
//! screen is kept for it: a sign at the bottom of the screen says so, what the
//! user clicks or types reaches no application, and a click brings a warning.
//!
//! Two presses of Escape or a click on the stop button end it at once. The
//! input is held back by an event listener of this process. If the process
//! ends in any way, macOS removes the listener and the input is free again.
use crate::{
    ax, mouse, show, stop,
    tap::{self, Ref, ESCAPE, KEY_DOWN},
    turkish,
};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CGAffineTransform, CGPoint, CGSize};
use objc2_core_graphics::CGColor;
use objc2_foundation::{ns_string, NSArray, NSNumber};
use objc2_quartz_core::{kCAFillModeForwards, CAKeyframeAnimation, CALayer, CAMediaTiming};
use std::{
    cell::RefCell,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        mpsc::{channel, Sender},
        Mutex, MutexGuard,
    },
    thread::spawn,
    time::{Duration, Instant},
};

const COMMAND: u64 = 0x10_0000;
/// The agent thinks between two calls. The screen stays its own meanwhile.
const LINGER: Duration = Duration::from_secs(8);
const WARNING: Duration = Duration::from_millis(3500);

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
pub struct Hold {
    is_last: bool,
}
impl Hold {
    pub fn start(label: &str, is_last: bool) -> Result<Self, String> {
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
                return Err("The screen could not be reserved, so nothing was done. Ask the user to check the Accessibility permission of Cursorious.".into());
            }
            state.listening = true;
        }
        state.holds += 1;
        if !LOCKED.swap(true, SeqCst) {
            let label = label.to_string();
            show::on_main(move |mtm| appear(mtm, &label));
        }
        Ok(Self { is_last })
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(state) = guard(&STATE).as_mut() {
            state.holds = state.holds.saturating_sub(1);
            // The agent has said that it needs the screen no longer.
            state.ends = Instant::now() + if self.is_last { Duration::ZERO } else { LINGER };
            if self.is_last && state.holds == 0 {
                free();
            }
        }
    }
}

/// The agent has read a window, so it is still at work.
pub fn touch() {
    if let Some(state) = guard(&STATE).as_mut().filter(|_| LOCKED.load(SeqCst)) {
        state.ends = Instant::now() + LINGER;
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
        // Hovering may have kept it.
        mouse::give_back();
    }
}

extern "C" fn on_event(_proxy: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    let of_user = tap::is_of_user(kind, event, info);
    if tap::is_move(kind) {
        mouse::seen(unsafe { mouse::place(event) }, of_user);
    }
    if !of_user {
        return event;
    }
    // The pointer still moves, so that the user can reach the stop button, and
    // keys that were already down can be released.
    if !tap::is_held(kind, || LOCKED.load(SeqCst), &HELD) {
        return event;
    }
    let nothing = ptr::null_mut();
    if kind == KEY_DOWN {
        let is_escape = tap::key_code(event) == ESCAPE;
        if is_escape && tap::flags(event) & COMMAND != 0 {
            // The window for forcing an application to quit.
            return event;
        }
        if tap::is_repeat(event) {
            return nothing;
        }
        if is_escape && stop::escape_of_user() {
            eprintln!("Stopped with a double Escape.");
            return nothing;
        }
    } else if tap::is_press(kind) {
        let (x, y) = mouse::of_user(unsafe { mouse::place(event) });
        let on_stop = guard(&BUTTONS)
            .iter()
            .any(|[l, t, r, b]| x >= *l && x < *r && y >= *t && y < *b);
        if on_stop {
            eprintln!("Stopped with the button.");
            stop::stop();
            return nothing;
        }
    } else {
        return nothing;
    }
    show::on_main(|_| warn());
    nothing
}

fn listen(ready: &Sender<bool>) {
    let is_over = || {
        let state = guard(&STATE);
        let rests = |s: &State| s.holds == 0 && Instant::now() > s.ends;
        if state.as_ref().is_some_and(rests) || ax::screen_locked() {
            free();
        }
        !LOCKED.load(SeqCst)
    };
    let ends = || {
        // While nobody can reserve it again.
        let mut state = guard(&STATE);
        let is_free = !LOCKED.load(SeqCst);
        if let Some(state) = state.as_mut().filter(|_| is_free) {
            state.listening = false;
        }
        is_free
    };
    let ready = |listens: bool| {
        let _ = ready.send(listens);
    };
    tap::listen(on_event, &HELD, ready, is_over, ends);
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

/// The pointer of the agent in a hurry, like the icon in the menu bar. It is
/// 40 points wide and 36 high.
fn logo() -> Retained<CALayer> {
    let orange = show::color(1.0, 0.42, 0.1, 1.0);
    let logo = CALayer::layer();
    logo.setBounds(show::rect(0.0, 0.0, 40.0, 36.0));
    let pointer = CALayer::layer();
    pointer.setPosition(CGPoint::new(4.0, 4.5));
    pointer.setAffineTransform(CGAffineTransform {
        a: 1.25,
        b: 0.0,
        c: 0.0,
        d: 1.25,
        tx: 0.0,
        ty: 0.0,
    });
    let (arrow, lines) = show::arrow(&orange);
    arrow.setShadowColor(Some(&orange));
    arrow.setShadowOffset(CGSize::new(0.0, 0.0));
    arrow.setShadowRadius(6.0);
    arrow.setShadowOpacity(0.7);
    pointer.addSublayer(&arrow);
    for (i, line) in lines.iter().enumerate() {
        if !show::still() {
            let delay = 0.15 * i as f64;
            show::repeat(line, "opacity", 0.25, 1.0, 0.45, delay);
            show::repeat(line, "transform.translation.x", 0.0, 2.0, 0.45, delay);
        }
        pointer.addSublayer(line);
    }
    if !show::still() {
        show::repeat(&arrow, "shadowOpacity", 0.3, 0.95, 0.9, 0.0);
    }
    logo.addSublayer(&pointer);
    logo
}

fn surface(tint: &CGColor, radius: f64) -> Retained<CALayer> {
    let layer = CALayer::layer();
    layer.setBackgroundColor(Some(tint));
    layer.setCornerRadius(radius);
    layer.setShadowColor(Some(&show::color(0.0, 0.0, 0.0, 1.0)));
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
        root.setBackgroundColor(Some(&show::color(0.0, 0.0, 0.0, 0.14)));

        let (text, text_size) = show::label(&title, 14.0, true);
        let (stop, stop_size) = show::label(button_title, 13.0, true);
        let button_width = stop_size.width + 46.0;
        let width = 16.0 + 40.0 + 12.0 + text_size.width + 18.0 + button_width + 10.0;
        // Above the Dock.
        let bottom = usable.origin.y - full.origin.y + 22.0;
        let (left, upper) = (
            (full.size.width - width) / 2.0,
            full.size.height - bottom - HEIGHT,
        );
        let pill = surface(&show::color(0.09, 0.1, 0.13, 0.95), HEIGHT / 2.0);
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
        button.setBackgroundColor(Some(&show::color(0.86, 0.16, 0.14, 1.0)));
        button.setCornerRadius(18.0);
        let button_left = width - 10.0 - button_width;
        button.setFrame(show::rect(button_left, 10.0, button_width, 36.0));
        let square = CALayer::layer();
        square.setBackgroundColor(Some(&show::color(1.0, 1.0, 1.0, 1.0)));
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

        let (first, first_size) = show::label(&warning, 14.0, true);
        let (second, second_size) = show::label(way_out, 13.0, false);
        let wide = first_size.width.max(second_size.width) + 36.0;
        let bubble = surface(&show::color(0.8, 0.27, 0.02, 0.98), 16.0);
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
            if show::still() {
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
