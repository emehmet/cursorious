//! Keeps the user's input out of the work of the agent. A click or a key of
//! theirs in the middle of its steps would end up among them.
//!
//! Usually only the window it works in is kept: what the user clicks, scrolls
//! or types there reaches nothing, and everything else stays theirs. When the
//! agent needs the real pointer and keyboard, the whole screen is kept. A sign
//! says so, and a click that is held back brings a warning.
//!
//! Two presses of Escape or a click on the stop button end it at once. The
//! input is held back by an event listener of this process. If the process
//! ends in any way, macOS removes the listener and the input is free again.
use crate::{
    ax,
    cover::{self, Found},
    direct, mouse,
    owners::{self, Owner},
    show, stop,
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
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::SeqCst},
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

/// What belongs to the agent.
#[derive(Clone, PartialEq, Debug)]
enum Kept {
    Screen,
    Window(Claim),
}

/// One window of an application, and the dialogs that open while the agent
/// works in it.
#[derive(Clone, PartialEq, Debug)]
pub struct Claim {
    pub pid: i32,
    /// The name of the application, for the sign.
    pub app: String,
}
impl Claim {
    /// `beside`: the user is in another window of the application.
    fn holds(&self, found: Found, owner: Option<Owner>, beside: bool) -> bool {
        // An open menu. The agent opens none here, so it is one of the user's.
        const MENU: i64 = 101;
        found.pid == self.pid
            && found.level < MENU
            && match owner {
                Some(owner) => owner == Owner::Agent,
                // Such as a popover, which comes without the keyboard.
                None => !beside,
            }
    }
    fn holds_at(&self, at: (f64, f64)) -> bool {
        cover::window_at(at).is_some_and(|found| {
            let owner = owners::owner(found.pid, found.number);
            self.holds(found, owner, KEYS.load(SeqCst) == BESIDE)
        })
    }
}

/// Keys for macOS itself: other applications, Spotlight, desktops, pictures of
/// the screen, and the window for forcing an application to quit.
fn is_for_system(code: i64, flags: u64) -> bool {
    const SHIFT: u64 = 0x2_0000;
    const CONTROL: u64 = 0x4_0000;
    const OPTION: u64 = 0x8_0000;
    let has = |flag| flags & flag != 0;
    match code {
        // Tab and Space.
        48 | 49 => has(COMMAND),
        // The arrows.
        123..=126 => has(CONTROL),
        // 3, 4 and 5.
        20 | 21 | 23 => has(COMMAND) && has(SHIFT),
        ESCAPE => has(COMMAND) && has(OPTION),
        // Q, which locks the screen.
        12 => has(COMMAND) && has(CONTROL),
        _ => false,
    }
}

/// Whether an application may open a window at this key. Going to another
/// application opens none.
fn may_open(code: i64, flags: u64) -> bool {
    const RETURN: i64 = 36;
    const ENTER: i64 = 76;
    (flags & COMMAND != 0 || code == RETURN || code == ENTER) && !is_for_system(code, flags)
}

struct State {
    /// Calls that are running now.
    holds: usize,
    ends: Instant,
    listening: bool,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
static LOCKED: AtomicBool = AtomicBool::new(false);
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
/// Where the keyboard of the user was when it was last asked for.
static KEYS: AtomicU8 = AtomicU8::new(AWAY);
/// In another application.
const AWAY: u8 = 0;
const IN_WINDOW: u8 = 1;
/// In that application, but not in the kept window.
const BESIDE: u8 = 2;
/// The kinds of mouse buttons whose press was held back. Their release must not
/// arrive alone either.
static HELD: AtomicU32 = AtomicU32::new(0);
/// Where the stop buttons are: left, top, right and bottom on the screen.
static BUTTONS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());
/// Where the sign for a window is. A click on it leads to that window.
static SIGN: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The screen or the window belongs to the agent while this exists and shortly
/// after.
pub struct Hold {
    is_last: bool,
}
impl Hold {
    /// The whole screen, for the real pointer and keyboard.
    pub fn screen(label: &str, is_last: bool) -> Result<Self, String> {
        Self::start(Kept::Screen, label, is_last)
    }
    /// Only one window. Everything else stays with the user.
    pub fn window(claim: Claim, label: &str, is_last: bool) -> Result<Self, String> {
        Self::start(Kept::Window(claim), label, is_last)
    }
    fn start(kept: Kept, label: &str, is_last: bool) -> Result<Self, String> {
        // Asked beforehand, as the listener waits for the state, and with it all
        // input of the user.
        let keys = match &kept {
            Kept::Window(claim) => where_keys(claim),
            Kept::Screen => AWAY,
        };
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
                return Err("The user could not be kept out of the window, so nothing was done. Ask the user to check the Accessibility permission of Cursorious.".into());
            }
            state.listening = true;
        }
        state.holds += 1;
        let window = match &kept {
            Kept::Screen => None,
            Kept::Window(claim) => Some(claim.clone()),
        };
        if window.is_some() {
            // Hovering may have kept it, and clicks are let through from now on.
            mouse::give_back();
        }
        let before = guard(&KEPT).replace(kept.clone());
        KEYS.store(keys, SeqCst);
        let is_new = !LOCKED.swap(true, SeqCst);
        if window.is_some() && !matches!(before, Some(Kept::Window(_))) {
            spawn(watch_keys);
        }
        // Another window of the same application needs no new sign.
        let sign = |kept: &Kept| match kept {
            Kept::Screen => None,
            Kept::Window(claim) => Some(claim.app.clone()),
        };
        if is_new || before.as_ref().map(sign) != Some(sign(&kept)) {
            let label = label.to_string();
            let app = window.map(|claim| claim.app);
            show::on_main(move |mtm| appear(mtm, &label, app.as_deref()));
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

/// Gives the user everything back when a last call ends, also one that fails
/// before it has reserved anything.
pub struct Last;
impl Drop for Last {
    fn drop(&mut self) {
        let state = guard(&STATE);
        if state.as_ref().is_some_and(|s| s.holds == 0) {
            free();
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
        *guard(&KEPT) = None;
        KEYS.store(AWAY, SeqCst);
        guard(&BUTTONS).clear();
        guard(&SIGN).clear();
        show::on_main(|_| vanish());
        // Hovering may have kept it.
        mouse::give_back();
    }
}

/// Where a key of the user goes now. A password field takes their keys, as the
/// agent never fills one.
fn where_keys(claim: &Claim) -> u8 {
    if !direct::in_front(claim.pid) {
        owners::away(claim.pid);
        return AWAY;
    }
    if ax::focused_pid().is_some_and(|pid| pid != claim.pid) {
        return BESIDE;
    }
    match ax::focused_owner(claim.pid) {
        Some(Owner::User | Owner::Unclear) => BESIDE,
        Some(Owner::Agent) if ax::focus_in(claim.pid) == ax::Focus::Secret => BESIDE,
        _ => IN_WINDOW,
    }
}
/// Asking an application takes as long as it is busy. So this is found out
/// beforehand, and no key of the user ever waits for it.
fn watch_keys() {
    for turn in 0_u32.. {
        let claim = match &*guard(&KEPT) {
            Some(Kept::Window(claim)) => claim.clone(),
            _ => return,
        };
        let keys = where_keys(&claim);
        if turn % 5 == 0 {
            match keys {
                BESIDE => ax::note_sheets(claim.pid),
                // What opens while the user is elsewhere is noted at once, or it
                // would look like theirs when they come.
                AWAY => drop(ax::focused_owner(claim.pid)),
                _ => {}
            }
        }
        // It may have been given back or changed meanwhile.
        if matches!(&*guard(&KEPT), Some(Kept::Window(now)) if *now == claim) {
            KEYS.store(keys, SeqCst);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

fn is_in(places: &[[f64; 4]], (x, y): (f64, f64)) -> bool {
    let mut places = places.iter();
    places.any(|[l, t, r, b]| x >= *l && x < *r && y >= *t && y < *b)
}
fn is_on_stop(at: (f64, f64)) -> bool {
    is_in(&guard(&BUTTONS), at)
}
fn is_on_sign(at: (f64, f64)) -> bool {
    is_in(&guard(&SIGN), at)
}

/// The user wants to see the window that is kept from them. The agent goes on.
/// The click itself reaches nothing in it.
fn show_window() {
    let pid = match &*guard(&KEPT) {
        Some(Kept::Window(claim)) => claim.pid,
        _ => return,
    };
    crate::guard::let_come(pid);
    // Not here, as all input waits for the listener.
    spawn(move || {
        if ax::come_to_agent(pid) {
            crate::guard::until_left(pid);
        } else {
            crate::guard::forget_call(pid);
            show::on_main(|_| warn());
        }
    });
}

/// Whether the agent has what this click, scrolling or key of the user is for.
fn is_kept(kind: u32, event: Ref) -> bool {
    if !LOCKED.load(SeqCst) {
        return false;
    }
    let claim = match &*guard(&KEPT) {
        Some(Kept::Window(claim)) => claim.clone(),
        kept => return kept.is_some(),
    };
    if kind == KEY_DOWN {
        // Until it is known where they are in that application, a key could end
        // up among those of the agent.
        return KEYS.load(SeqCst) != BESIDE
            && direct::in_front(claim.pid)
            && !is_for_system(tap::key_code(event), tap::flags(event));
    }
    let at = unsafe { mouse::place(event) };
    if tap::is_press(kind) {
        return is_on_stop(at) || is_on_sign(at) || claim.holds_at(at);
    }
    // Scrolling comes in bursts at one place.
    type Seen = (Instant, (f64, f64), Claim, bool);
    static LAST: Mutex<Option<Seen>> = Mutex::new(None);
    let mut last = guard(&LAST);
    if let Some((then, place, of, held)) = &*last {
        if then.elapsed() < Duration::from_millis(100) && *place == at && *of == claim {
            return *held;
        }
    }
    let held = claim.holds_at(at);
    *last = Some((Instant::now(), at, claim, held));
    held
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
    let is_held = tap::is_held(kind, || is_kept(kind, event), &HELD);
    if tap::is_press(kind) {
        owners::pressed(is_held, unsafe { mouse::place(event) });
    } else if kind == KEY_DOWN && !is_held && may_open(tap::key_code(event), tap::flags(event)) {
        owners::key_passed();
    }
    if !is_held {
        // In their own window as well. This listener tells their keys from those of
        // the agent.
        let is_escape = kind == KEY_DOWN && tap::key_code(event) == ESCAPE;
        let is_plain = is_escape && tap::flags(event) & COMMAND == 0 && !tap::is_repeat(event);
        if is_plain && stop::escape_of_user() {
            eprintln!("Stopped with a double Escape.");
        }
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
        let at = mouse::of_user(unsafe { mouse::place(event) });
        if is_on_stop(at) {
            eprintln!("Stopped with the button.");
            stop::stop();
            return nothing;
        }
        if kind == tap::LEFT_DOWN {
            show_window();
        }
        if is_on_sign(at) {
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

/// `app`: only a window of that application is kept.
fn appear(mtm: MainThreadMarker, who: &str, app: Option<&str>) {
    const HEIGHT: f64 = 56.0;
    let (title, warning) = match (app, turkish()) {
        (None, true) => (
            format!("{who} ekranı kullanıyor"),
            format!("Ekran şu an kullanılıyor, {who} çalışıyor"),
        ),
        (None, false) => (
            format!("{who} is using the screen"),
            format!("The screen is in use, {who} is working"),
        ),
        (Some(app), true) => (
            format!("{who} çalışıyor: {app}"),
            format!("Bu pencereyi şu an {who} kullanıyor"),
        ),
        (Some(app), false) => (
            format!("{who} is working: {app}"),
            format!("{who} is using this window now"),
        ),
    };
    let (button_title, way_out) = if turkish() {
        (
            "Durdur",
            "Durdurmak için Esc’e iki kez bas ya da Durdur’a tıkla",
        )
    } else {
        ("Stop", "Press Esc twice or click Stop to end it")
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
    let mut places = Vec::new();
    let mut signs = Vec::new();
    // The sign for one window stands out of the way, on the first screen only.
    let count = if app.is_some() { 1 } else { usize::MAX };
    for screen in screens.iter().take(count) {
        let (full, usable) = (screen.frame(), screen.visibleFrame());
        let (panel, root) = show::clear_panel(mtm, full.size);
        panel.setFrame_display(full, false);
        // Above menus, the Dock and dialogs.
        panel.setLevel(102);
        if app.is_none() {
            // A light veil shows that the screen is taken.
            root.setBackgroundColor(Some(&show::color(0.0, 0.0, 0.0, 0.14)));
        }

        let (text, text_size) = show::label(&title, 14.0, true);
        let (stop, stop_size) = show::label(button_title, 13.0, true);
        let button_width = stop_size.width + 46.0;
        let width = 16.0 + 40.0 + 12.0 + text_size.width + 18.0 + button_width + 10.0;
        // Above the Dock.
        let bottom = usable.origin.y - full.origin.y + 22.0;
        let left = match app {
            Some(_) => full.size.width - width - 22.0,
            None => (full.size.width - width) / 2.0,
        };
        let upper = full.size.height - bottom - HEIGHT;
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
        let middle = left + width / 2.0 - wide / 2.0;
        bubble.setFrame(show::rect(
            middle.min(full.size.width - wide - 22.0),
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
        if app.is_some() {
            let (x, y) = (x - button_left, y - 10.0);
            places.push([x, y, x + width, y + HEIGHT]);
        }
        panel.orderFrontRegardless();
        signs.push(Sign {
            panel,
            pill,
            bubble,
        });
    }
    *guard(&BUTTONS) = buttons;
    *guard(&SIGN) = places;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_window_of_the_work_and_its_dialogs_are_kept() {
        let claim = Claim {
            pid: 7,
            app: "TextEdit".into(),
        };
        let holds = |pid, level, owner, beside| {
            let number = 70;
            claim.holds(Found { pid, number, level }, owner, beside)
        };
        assert!(holds(7, 0, Some(Owner::Agent), false));
        assert!(holds(7, 0, Some(Owner::Agent), true), "still theirs");
        assert!(!holds(7, 0, Some(Owner::User), false), "another document");
        assert!(holds(7, 0, None, false), "a popover of the agent");
        assert!(!holds(7, 0, Some(Owner::Unclear), false));
        assert!(!holds(7, 0, None, true), "a popover of the user");
        assert!(!holds(7, 101, None, false), "a menu the user has opened");
        assert!(!holds(9, 0, None, false), "another application");
    }
    #[test]
    fn a_place_ends_before_its_edge() {
        let places = [[10.0, 20.0, 30.0, 40.0]];
        assert!(is_in(&places, (10.0, 20.0)) && is_in(&places, (29.9, 39.9)));
        assert!(!is_in(&places, (30.0, 25.0)) && !is_in(&places, (15.0, 40.0)));
        assert!(!is_in(&[], (15.0, 25.0)));
    }
    #[test]
    fn keys_for_macos_pass() {
        assert!(is_for_system(48, 0x10_0000), "Command-Tab");
        assert!(!is_for_system(48, 0), "Tab");
        assert!(!is_for_system(13, 0x10_0000), "Command-W");
        assert!(is_for_system(12, 0x14_0000), "Control-Command-Q");
        assert!(!is_for_system(12, 0x10_0000), "Command-Q");
        assert!(may_open(45, 0x10_0000), "Command-N");
        assert!(may_open(36, 0), "Return");
        assert!(!may_open(45, 0) && !may_open(48, 0x10_0000));
        assert!(is_for_system(21, 0x12_0000), "a picture of the screen");
    }
}
