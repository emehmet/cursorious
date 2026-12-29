//! Keeps the user's input out of the work of the agent. A click or a key of
//! theirs in the middle of its steps would end up among them.
//!
//! Usually only the window it works in is kept: what the user clicks, scrolls
//! or types there reaches nothing, and everything else stays theirs. When the
//! agent needs the real pointer and keyboard, the whole screen is kept. A sign
//! says so, and a click that is held back brings a warning. For work in a tab of
//! Chrome there is only the sign, and nothing but a click on that is kept.
//!
//! Two presses of Escape or a click on the stop button end it at once. The
//! input is held back by an event listener of this process. If the process
//! ends in any way, macOS removes the listener and the input is free again.
use crate::{
    ax,
    chrome::channel::find_tab,
    cover::{self, Found},
    direct, mouse,
    owners::{self, Owner},
    server, show, stop,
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
    cell::{Cell, RefCell},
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
/// So long Chrome has to come to the front with the window of the tab.
const COMES: Duration = Duration::from_millis(700);
const WARNING: Duration = Duration::from_millis(3500);
/// How long the sign shows the camera, and how long a sign only for that stands.
const CAMERA: Duration = Duration::from_millis(1000);
const SMALL: Duration = Duration::from_millis(1500);

// ------------------------------------------------------------------ the lock

/// What belongs to the agent.
#[derive(Clone, PartialEq, Debug)]
enum Kept {
    Screen,
    Window(Claim),
    /// With its site and its number. The user goes on beside the agent, so all input is
    /// theirs.
    Tab(String, u32),
}
/// The screen or a window, and a tab. They are kept side by side, as the end of one
/// is not the end of the other.
const FRONT: usize = 0;
const TAB: usize = 1;
impl Kept {
    fn place(&self) -> usize {
        match self {
            Kept::Tab(..) => TAB,
            _ => FRONT,
        }
    }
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

#[derive(Clone, Copy)]
struct Use {
    /// Calls that are running now.
    holds: usize,
    ends: Instant,
}
struct State {
    uses: [Use; 2],
    listening: bool,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
static LOCKED: AtomicBool = AtomicBool::new(false);
/// Each with who has it.
static KEPT: Mutex<[Option<(Kept, String)>; 2]> = Mutex::new([None, None]);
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
/// Where the sign for a window or a tab is. A click on that leads there, and none reaches
/// what is behind it.
static SIGN: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());
/// Where the sign was that the user has just stopped with, and when. It is gone at
/// once, but the second click of a double click is still meant for it.
type Stopped = Option<(Instant, Vec<[f64; 4]>)>;
static STOPPED: Mutex<Stopped> = Mutex::new(None);
const SECOND_CLICK: Duration = Duration::from_millis(700);

/// Goes up each time the whole screen is given back.
static SCREENS: AtomicU64 = AtomicU64::new(0);

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The window that is kept, if it is one.
fn claimed() -> Option<Claim> {
    match &guard(&KEPT)[FRONT] {
        Some((Kept::Window(claim), _)) => Some(claim.clone()),
        _ => None,
    }
}

/// While the whole screen is kept, also between two calls: a number that is another one
/// once the user has had it back.
pub fn screen() -> Option<u64> {
    let kept = guard(&KEPT);
    let is_screen = matches!(kept[FRONT], Some((Kept::Screen, _)));
    is_screen.then(|| SCREENS.load(SeqCst))
}
fn replace(place: usize, new: (Kept, String)) -> Option<(Kept, String)> {
    let mut kept = guard(&KEPT);
    let is_screen = place == FRONT && new.0 == Kept::Screen;
    let before = kept[place].replace(new);
    if !is_screen {
        gave_back(&before);
    }
    before
}
/// Only while `KEPT` is locked.
fn gave_back(before: &Option<(Kept, String)>) {
    if matches!(before, Some((Kept::Screen, _))) {
        SCREENS.fetch_add(1, SeqCst);
    }
}

/// The screen, the window or the tab belongs to the agent while this exists and
/// shortly after.
pub struct Hold {
    place: usize,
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
    /// Only the sign, with the way to stop.
    pub fn tab(site: &str, number: u32, label: &str, is_last: bool) -> Result<Self, String> {
        Self::start(Kept::Tab(site.into(), number), label, is_last)
    }
    fn start(kept: Kept, label: &str, is_last: bool) -> Result<Self, String> {
        let place = kept.place();
        // Asked beforehand, as the listener waits for the state, and with it all
        // input of the user.
        let keys = match &kept {
            Kept::Window(claim) => where_keys(claim),
            _ => AWAY,
        };
        let mut state = guard(&STATE);
        let state = state.get_or_insert_with(|| {
            let ends = Instant::now();
            State {
                uses: [Use { holds: 0, ends }; 2],
                listening: false,
            }
        });
        if !state.listening {
            let (send, receive) = channel();
            spawn(move || listen(&send));
            if receive.recv() != Ok(true) {
                let what = match place {
                    TAB => "The user could not be given a button to stop",
                    _ => "The user could not be kept out of the window",
                };
                return Err(format!("{what}, so nothing was done. Ask the user to check the Accessibility permission of Cursorious."));
            }
            state.listening = true;
        }
        state.uses[place].holds += 1;
        let is_window = matches!(kept, Kept::Window(_));
        if is_window {
            // Hovering may have kept it, and clicks are let through from now on.
            mouse::give_back();
        }
        let before = replace(place, (kept, label.into()));
        if place == FRONT {
            KEYS.store(keys, SeqCst);
        }
        LOCKED.store(true, SeqCst);
        if is_window && !matches!(before, Some((Kept::Window(_), _))) {
            spawn(watch_keys);
        }
        show::on_main(renew);
        Ok(Self { place, is_last })
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(state) = guard(&STATE).as_mut() {
            let of = &mut state.uses[self.place];
            of.holds = of.holds.saturating_sub(1);
            // The agent has said that it needs the screen no longer.
            of.ends = Instant::now() + if self.is_last { Duration::ZERO } else { LINGER };
            if self.is_last && of.holds == 0 {
                free(self.place);
            }
        }
    }
}

/// The agent has read a window, so it is still at work.
pub fn touch() {
    linger(FRONT);
}
/// The same for a tab.
pub fn touch_tab() {
    linger(TAB);
}
fn linger(place: usize) {
    if let Some(state) = guard(&STATE).as_mut() {
        state.uses[place].ends = Instant::now() + LINGER;
    }
}

/// Gives the user everything back when a last call ends, also one that fails
/// before it has reserved anything.
pub struct Last(usize);
impl Last {
    pub fn front() -> Self {
        Self(FRONT)
    }
    pub fn tab() -> Self {
        Self(TAB)
    }
}
impl Drop for Last {
    fn drop(&mut self) {
        let state = guard(&STATE);
        if state.as_ref().is_some_and(|s| s.uses[self.0].holds == 0) {
            free(self.0);
        }
    }
}

/// The user has everything again at once, and there is no sign any more.
pub fn release() {
    let _state = guard(&STATE);
    free(FRONT);
    free(TAB);
    // The small sign goes too, which keeps nothing.
    show::on_main(renew);
}
/// Nobody could click the answer to a question otherwise. The sign for a tab holds
/// nothing back, and the call goes on after the answer.
pub fn release_for_question() {
    let _state = guard(&STATE);
    free(FRONT);
}
fn free(place: usize) {
    {
        let mut kept = guard(&KEPT);
        let before = kept[place].take();
        if before.is_none() {
            return;
        }
        gave_back(&before);
        LOCKED.store(kept.iter().any(Option::is_some), SeqCst);
    }
    if place == FRONT {
        KEYS.store(AWAY, SeqCst);
        // Hovering may have kept it.
        mouse::give_back();
    }
    show::on_main(renew);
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
        let Some(claim) = claimed() else {
            return;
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
        if matches!(&guard(&KEPT)[FRONT], Some((Kept::Window(now), _)) if *now == claim) {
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

fn has_just_stopped() -> bool {
    let stopped = guard(&STOPPED);
    stopped
        .as_ref()
        .is_some_and(|(at, _)| at.elapsed() < SECOND_CLICK)
}
fn is_on_stopped(at: (f64, f64)) -> bool {
    let is_there = |s: &Stopped| s.as_ref().is_some_and(|(_, places)| is_in(places, at));
    has_just_stopped() && is_there(&guard(&STOPPED))
}

/// The user wants to see the window that is kept from them. The agent goes on.
/// The click itself reaches nothing in it.
fn show_window() {
    let Some(Claim { pid, .. }) = claimed() else {
        return;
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

/// The same for the tab, if the sign is for one. Chrome is sent back otherwise when it
/// comes to the front during a call, and so is the tab.
fn show_tab() {
    let number = match &*guard(&KEPT) {
        [None, Some((Kept::Tab(_, number), _))] => *number,
        _ => return,
    };
    spawn(move || {
        let Some((chrome, tab)) = find_tab(number) else {
            return;
        };
        let pid = chrome.pid();
        crate::guard::let_come(pid);
        chrome.show(tab);
        // Usually Chrome comes with its window. Asked earlier, another one could come first.
        let until = Instant::now() + COMES;
        while !direct::in_front(pid) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        ax::come_forward(pid);
        crate::guard::until_left(pid);
    });
}

/// Whether the agent has what this click, scrolling or key of the user is for.
fn is_kept(kind: u32, event: Ref) -> bool {
    if tap::is_press(kind) && is_on_stopped(unsafe { mouse::place(event) }) {
        return true;
    }
    if !LOCKED.load(SeqCst) {
        return false;
    }
    let is_screen = matches!(&guard(&KEPT)[FRONT], Some((Kept::Screen, _)));
    if is_screen {
        return true;
    }
    if kind != KEY_DOWN {
        let at = unsafe { mouse::place(event) };
        if is_on_stop(at) || is_on_sign(at) {
            return true;
        }
    }
    // Beside a tab everything else is the user's.
    let Some(claim) = claimed() else {
        return false;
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
        return claim.holds_at(at);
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
        if is_on_stopped(at) {
            return nothing;
        }
        if is_on_stop(at) {
            eprintln!("Stopped with the button.");
            let places = [guard(&SIGN).clone(), guard(&BUTTONS).clone()].concat();
            *guard(&STOPPED) = Some((Instant::now(), places));
            stop::stop();
            return nothing;
        }
        if kind == tap::LEFT_DOWN {
            show_window();
        }
        if is_on_sign(at) {
            if kind == tap::LEFT_DOWN {
                show_tab();
            }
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
        let is_locked = ax::screen_locked();
        for place in [FRONT, TAB] {
            let rests = |s: &State| s.uses[place].holds == 0 && Instant::now() > s.uses[place].ends;
            if is_locked || state.as_ref().is_some_and(rests) {
                free(place);
            }
        }
        !LOCKED.load(SeqCst) && !has_just_stopped()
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
    pill: Pill,
    /// Only where something can be held back.
    bubble: Option<Retained<CALayer>>,
}

thread_local! {
    static SIGNS: RefCell<Vec<Sign>> = const { RefCell::new(Vec::new()) };
    /// What they say.
    static TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// When the last picture of a tab was taken, and the call that it was for.
    static TAKEN: Cell<Option<(Instant, u64)>> = const { Cell::new(None) };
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

/// The title, and the warning for a click that is held back. For a tab none is.
fn texts(kept: &Kept, who: &str, turkish: bool) -> (String, Option<String>) {
    let title = match (kept, turkish) {
        (Kept::Screen, true) => format!("{who} ekranı kullanıyor"),
        (Kept::Screen, false) => format!("{who} is using the screen"),
        (Kept::Window(Claim { app: at, .. }) | Kept::Tab(at, _), true) => {
            format!("{who} çalışıyor: {at}")
        }
        (Kept::Window(Claim { app: at, .. }) | Kept::Tab(at, _), false) => {
            format!("{who} is working: {at}")
        }
    };
    let warning = match (kept, turkish) {
        (Kept::Screen, true) => format!("Ekran şu an kullanılıyor, {who} çalışıyor"),
        (Kept::Screen, false) => format!("The screen is in use, {who} is working"),
        (Kept::Window(_), true) => format!("Bu pencereyi şu an {who} kullanıyor"),
        (Kept::Window(_), false) => format!("{who} is using this window now"),
        (Kept::Tab(..), _) => return (title, None),
    };
    (title, Some(warning))
}

fn small_title(turkish: bool) -> &'static str {
    match turkish {
        true => "Sekmenin resmi alındı",
        false => "Picture of the tab taken",
    }
}

/// The agent has got a picture of its tab. That tab is behind the one of the user, so
/// nothing is drawn over the page, and the sign says it.
pub fn taken(ticket: u64) {
    #[cfg(test)]
    tests::TOLD.set(tests::TOLD.get() + 1);
    // Tests show nothing on the screen of whoever runs them.
    if cfg!(test) || server::answers().is_some() || !show::may_flash(stop::count() != ticket) {
        return;
    }
    let at = Instant::now();
    show::on_main(move |mtm| {
        TAKEN.set(Some((at, ticket)));
        renew(mtm);
        SIGNS.with(|signs| signs.borrow().iter().for_each(|sign| sign.pill.snap()));
    });
    spawn(move || {
        std::thread::sleep(SMALL);
        show::on_main(renew);
    });
}
/// Whether the small sign for this picture still stands. A stop ends it.
fn is_fresh((at, ticket): (Instant, u64), now: Instant, count: u64) -> bool {
    count == ticket && now.duration_since(at) < SMALL
}

/// Makes the sign say what is kept now. There is one for all: what is held back
/// from the user comes first, as they may want to know why. A picture of a tab has a
/// small one where no other stands.
fn renew(mtm: MainThreadMarker) {
    let now = guard(&KEPT).iter().flatten().next().cloned();
    let taken = TAKEN.get();
    let taken = taken.filter(|taken| is_fresh(*taken, Instant::now(), stop::count()));
    let title = match (&now, taken) {
        (Some((kept, who)), _) => texts(kept, who, turkish()).0,
        (None, Some(_)) => small_title(turkish()).into(),
        (None, None) => return vanish(),
    };
    // Another window of the same application needs no new sign.
    if TITLE.with(|t| t.borrow().as_ref() == Some(&title)) {
        return;
    }
    appear(mtm, &title, now.as_ref());
    TITLE.with(|t| *t.borrow_mut() = Some(title));
    // The other sign may have gone in the middle of the light, with a last call.
    if now.is_none() && taken.is_some_and(|(at, _)| at.elapsed() < show::FLASH) {
        SIGNS.with(|signs| signs.borrow().iter().for_each(|sign| sign.pill.snap()));
    }
}

const HEIGHT: f64 = 56.0;

/// The body of a sign.
struct Pill {
    body: Retained<CALayer>,
    /// Gives its place to the camera for a moment. The small sign has only that.
    logo: Option<Retained<CALayer>>,
    camera: Retained<CALayer>,
    white: Retained<CALayer>,
    width: f64,
    /// Where the button begins, if it has one. It ends 10 points before the edge.
    button: Option<f64>,
}
impl Pill {
    fn new(title: &str, button: Option<&str>) -> Self {
        let dark = show::color(0.09, 0.1, 0.13, 0.95);
        let body = surface(&dark, HEIGHT / 2.0);
        let middle = CGPoint::new(16.0 + 20.0, HEIGHT / 2.0);
        let logo = button.map(|_| logo());
        if let Some(logo) = &logo {
            logo.setPosition(middle);
            body.addSublayer(logo);
        }
        let camera = show::camera(&show::color(1.0, 0.42, 0.1, 1.0), &dark);
        camera.setPosition(middle);
        camera.setOpacity(if logo.is_some() { 0.0 } else { 1.0 });
        body.addSublayer(&camera);
        let (text, size) = show::label(title, 14.0, true);
        let upper = (HEIGHT - size.height) / 2.0;
        text.setFrame(show::rect(68.0, upper, size.width, size.height));
        body.addSublayer(&text);
        let mut width = 68.0 + size.width + 24.0;
        let button = button.map(|title| {
            let (stop, size) = show::label(title, 13.0, true);
            let left = width - 6.0;
            let wide = size.width + 46.0;
            width = left + wide + 10.0;
            let button = CALayer::layer();
            button.setBackgroundColor(Some(&show::color(0.86, 0.16, 0.14, 1.0)));
            button.setCornerRadius(18.0);
            button.setFrame(show::rect(left, 10.0, wide, 36.0));
            let square = CALayer::layer();
            square.setBackgroundColor(Some(&show::color(1.0, 1.0, 1.0, 1.0)));
            square.setCornerRadius(2.0);
            square.setFrame(show::rect(14.0, 13.0, 10.0, 10.0));
            button.addSublayer(&square);
            let upper = (36.0 - size.height) / 2.0;
            stop.setFrame(show::rect(32.0, upper, size.width, size.height));
            button.addSublayer(&stop);
            body.addSublayer(&button);
            left
        });
        let white = show::white(HEIGHT / 2.0);
        white.setFrame(show::rect(0.0, 0.0, width, HEIGHT));
        body.addSublayer(&white);
        Self {
            body,
            logo,
            camera,
            white,
            width,
            button,
        }
    }
    /// A picture was taken.
    fn snap(&self) {
        show::light(&self.white);
        if let Some(logo) = &self.logo {
            let moments = |from, to| [(0.0, from), (0.85, from), (1.0, to)];
            show::play(logo, "opacity", CAMERA, &moments(0.0, 1.0));
            show::play(&self.camera, "opacity", CAMERA, &moments(1.0, 0.0));
        }
    }
}

/// `of`: what is kept and who has it. The small sign keeps nothing.
fn appear(mtm: MainThreadMarker, title: &str, of: Option<&(Kept, String)>) {
    let kept = of.map(|(kept, _)| kept);
    let is_screen = kept == Some(&Kept::Screen);
    let warning = of.and_then(|(kept, who)| texts(kept, who, turkish()).1);
    let (button_title, way_out) = if turkish() {
        (
            "Durdur",
            "Durdurmak için Esc’e iki kez bas ya da Durdur’a tıkla",
        )
    } else {
        ("Stop", "Press Esc twice or click Stop to end it")
    };
    vanish();
    let screens = NSScreen::screens(mtm);
    let Some(top) = screens.iter().next().map(|s| s.frame().size.height) else {
        return;
    };
    let mut buttons = Vec::new();
    let mut places = Vec::new();
    let mut signs = Vec::new();
    // The sign for a window or a tab stands out of the way, on the first screen only.
    let count = if is_screen { usize::MAX } else { 1 };
    for screen in screens.iter().take(count) {
        let (full, usable) = (screen.frame(), screen.visibleFrame());
        let (panel, root) = show::clear_panel(mtm, full.size);
        panel.setFrame_display(full, false);
        // Above menus, the Dock and dialogs.
        panel.setLevel(102);
        if is_screen {
            // A light veil shows that the screen is taken.
            root.setBackgroundColor(Some(&show::color(0.0, 0.0, 0.0, 0.14)));
        }

        let pill = Pill::new(title, of.map(|_| button_title));
        let width = pill.width;
        // Above the Dock.
        let bottom = usable.origin.y - full.origin.y + 22.0;
        let left = match is_screen {
            true => (full.size.width - width) / 2.0,
            false => full.size.width - width - 22.0,
        };
        let upper = full.size.height - bottom - HEIGHT;
        pill.body.setFrame(show::rect(left, upper, width, HEIGHT));
        root.addSublayer(&pill.body);

        let bubble = warning.as_ref().map(|warning| {
            let (first, first_size) = show::label(warning, 14.0, true);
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
            bubble
        });

        // Events count from the top of the first screen.
        let x = full.origin.x + left;
        let y = top - full.origin.y - full.size.height + upper;
        if let Some(button) = pill.button {
            buttons.push([x + button, y + 10.0, x + width - 10.0, y + 46.0]);
        }
        if matches!(kept, Some(Kept::Window(_) | Kept::Tab(..))) {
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
    guard(&BUTTONS).clear();
    guard(&SIGN).clear();
    TITLE.with(|title| *title.borrow_mut() = None);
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
            let Some(bubble) = &sign.bubble else {
                continue;
            };
            show::change(0.15, || bubble.setOpacity(1.0));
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
            sign.pill.body.addAnimation_forKey(&shake, Some(key));
        }
    });
    spawn(move || {
        std::thread::sleep(WARNING);
        show::on_main(move |_| {
            if WARNINGS.load(SeqCst) == number {
                SIGNS.with(|signs| {
                    for bubble in signs.borrow().iter().filter_map(|s| s.bubble.as_ref()) {
                        show::change(0.3, || bubble.setOpacity(0.0));
                    }
                });
            }
        });
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    thread_local! {
        /// How often this thread has told of a picture.
        pub static TOLD: Cell<u32> = const { Cell::new(0) };
    }
    use crate::chrome::channel::{tab_number, tests::Place};
    use objc2_core_foundation::CFRetained;
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventType, CGMouseButton, CGScrollEventUnit,
    };
    use serde_json::json;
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
    /// Nothing of this is sent anywhere, it only goes to our own listener.
    fn mouse_at(kind: CGEventType, x: f64, y: f64) -> CFRetained<CGEvent> {
        let at = CGPoint::new(x, y);
        CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Left).unwrap()
    }
    fn is_held_back(event: &CGEvent) -> bool {
        const SOMEBODY: i64 = 1;
        let sender = CGEventField::EventSourceUnixProcessID;
        CGEvent::set_integer_value_field(Some(event), sender, SOMEBODY);
        let kind = CGEvent::r#type(Some(event)).0;
        let event = ptr::from_ref(event).cast_mut().cast();
        on_event(ptr::null_mut(), kind, event, ptr::null_mut()).is_null()
    }
    fn keep(all: [Option<Kept>; 2]) {
        *guard(&KEPT) = all.map(|kept| Some((kept?, "Claude".into())));
        LOCKED.store(true, SeqCst);
        *guard(&BUTTONS) = vec![[10.0, 20.0, 30.0, 40.0]];
        *guard(&SIGN) = vec![[2.0, 20.0, 30.0, 40.0]];
        *guard(&STOPPED) = None;
    }
    fn tab() -> Option<Kept> {
        // No tab has this number.
        Some(Kept::Tab("https://shop.example".into(), 0))
    }
    fn document() -> Option<Kept> {
        Some(Kept::Window(Claim {
            // No process of this Mac has such a number.
            pid: 200_000,
            app: "TextEdit".into(),
        }))
    }

    #[test]
    fn a_tab_keeps_nothing_but_the_sign() {
        let _alone = guard(&stop::ALONE);
        keep([None, tab()]);
        let key = CGEvent::new_keyboard_event(None, 0, true).unwrap();
        assert!(!is_held_back(&key));
        let wheel = CGScrollEventUnit::Line;
        let scrolling = CGEvent::new_scroll_wheel_event2(None, wheel, 1, 3, 0, 0).unwrap();
        for (x, is_on_it) in [(300.0, false), (15.0, true)] {
            CGEvent::set_location(Some(&scrolling), CGPoint::new(x, 25.0));
            assert_eq!(is_held_back(&scrolling), is_on_it);
        }
        let stops = stop::count();
        // Beside the button nothing stops, but nothing behind the sign is clicked.
        for (x, y, is_on_it) in [(5.0, 25.0, true), (300.0, 300.0, false)] {
            for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
                assert_eq!(is_held_back(&mouse_at(kind, x, y)), is_on_it);
            }
        }
        assert_eq!(stop::count(), stops);
        assert!(is_held_back(&mouse_at(
            CGEventType::LeftMouseDown,
            15.0,
            25.0
        )));
        assert_eq!(stop::count(), stops + 1);
        assert!(
            !LOCKED.load(SeqCst),
            "the sign goes, and nothing is kept any more"
        );
        // Nothing gets a release alone.
        assert!(is_held_back(&mouse_at(
            CGEventType::LeftMouseUp,
            15.0,
            25.0
        )));
        // The second click of a double click, and what comes later.
        let click = [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp];
        vanish();
        for (x, is_there) in [(15.0, true), (300.0, false)] {
            for kind in click {
                assert_eq!(is_held_back(&mouse_at(kind, x, 25.0)), is_there);
            }
        }
        assert_eq!(stop::count(), stops + 1);
        guard(&STOPPED).as_mut().unwrap().0 -= SECOND_CLICK;
        for kind in click {
            assert!(!is_held_back(&mouse_at(kind, 15.0, 25.0)));
        }
    }
    #[test]
    fn a_click_on_the_sign_shows_the_tab() {
        // No other test can stop meanwhile.
        let place = Place::new();
        let mut chrome = place.chrome();
        let number = tab_number(&chrome.channel, 7);
        let tab = || Some(Kept::Tab("https://shop.example".into(), number));
        let click = |x| is_held_back(&mouse_at(CGEventType::LeftMouseDown, x, 25.0));
        keep([None, tab()]);
        assert!(!click(300.0));
        assert!(chrome.hears_nothing());
        assert!(click(5.0));
        for cmd in ["activate", "show"] {
            let command = chrome.command();
            assert_eq!((&command["cmd"], &command["tab"]), (&json!(cmd), &json!(7)));
        }
        // Then the sign is for the window.
        keep([document(), tab()]);
        assert!(click(5.0));
        assert!(chrome.hears_nothing());
        release();
    }
    #[test]
    fn a_question_keeps_the_tab_and_the_sign() {
        let _alone = guard(&stop::ALONE);
        let kept = || guard(&KEPT).clone().map(|kept| kept.map(|(kept, _)| kept));
        for front in [document(), Some(Kept::Screen)] {
            keep([front, tab()]);
            release_for_question();
            assert_eq!(kept(), [None, tab()]);
            assert!(LOCKED.load(SeqCst) && is_on_stop((15.0, 25.0)));
        }
        keep([document(), None]);
        release_for_question();
        assert!(!LOCKED.load(SeqCst), "nobody could click the answer");
        // One ends without the other.
        keep([document(), tab()]);
        free(TAB);
        assert_eq!(kept(), [document(), None]);
        assert!(LOCKED.load(SeqCst));
        release();
        assert_eq!(kept(), [None, None]);
    }
    #[test]
    fn each_time_the_screen_is_given_back_it_counts_as_another() {
        let _alone = guard(&stop::ALONE);
        keep([document(), tab()]);
        assert_eq!(screen(), None);
        let mut seen = vec![];
        for give_back in [release_for_question, release, || free(FRONT)] {
            keep([Some(Kept::Screen), tab()]);
            assert_eq!(screen(), screen());
            seen.push(screen().unwrap());
            give_back();
            assert_eq!(screen(), None);
        }
        seen.dedup();
        assert_eq!(seen.len(), 3);
        // The next call works behind others again.
        keep([Some(Kept::Screen), None]);
        let before = screen();
        replace(FRONT, (document().unwrap(), "AI".into()));
        assert_eq!(screen(), None);
        keep([Some(Kept::Screen), None]);
        assert!(before.is_some() && screen() != before);
        release();
    }
    #[test]
    fn the_sign_for_a_tab_names_its_site_and_has_no_warning() {
        let texts = |kept: Option<Kept>, turkish| texts(&kept.unwrap(), "Claude", turkish);
        let title = |title: &str| (title.into(), None);
        assert_eq!(
            texts(tab(), true),
            title("Claude çalışıyor: https://shop.example")
        );
        assert_eq!(
            texts(tab(), false),
            title("Claude is working: https://shop.example")
        );
        assert!(texts(document(), false).1.is_some());
    }
    #[test]
    fn the_small_sign_goes_by_itself_and_with_a_stop() {
        let at = Instant::now();
        let after = |ms| at + Duration::from_millis(ms);
        assert!(is_fresh((at, 4), at, 4) && is_fresh((at, 4), after(1499), 4));
        assert!(!is_fresh((at, 4), after(1500), 4));
        assert!(!is_fresh((at, 4), after(10), 5), "stopped");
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
