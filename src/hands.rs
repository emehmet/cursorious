//! The steps of one call: press, draw, type and wait in one application.
use crate::{
    ax::{self, Control, Focus, Press, Rect, Window},
    background::{Active, Guard, Target},
    consent,
    cover::Cover,
    keys, mouse, policy, stop,
};
use enigo::{Axis, Direction, Enigo, Keyboard, Mouse, Settings};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

pub const MAX_STEPS: usize = 60;
const READ_LIMIT: Duration = Duration::from_millis(1500);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Names {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Handover {
    from: [f64; 2],
    app: String,
    to: [f64; 2],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Place {
    Point([f64; 2]),
    Name(String),
}

/// A list item, and the one it goes next to.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Move {
    item: String,
    #[serde(default)]
    above: Option<String>,
    #[serde(default)]
    below: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Ring {
    center: [f64; 2],
    radius: f64,
    items: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Press(Names),
    Fill(BTreeMap<String, String>),
    Hover(Place),
    Click([f64; 2]),
    DoubleClick([f64; 2]),
    Drag(Vec<Place>),
    Move(Move),
    DragTo(Handover),
    TypeRing(Ring),
    Type(String),
    Key(String),
    Scroll([f64; 3]),
    WaitText(String),
    WaitMs(u64),
}

/// `opening`: the application may be started without any further step.
pub fn validate(steps: &[Step], opening: bool) -> Result<(), String> {
    if steps.is_empty() && opening {
        return Ok(());
    }
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("Send 1 to {MAX_STEPS} steps."));
    }
    let plain = |t: &str, max: usize| {
        if t.is_empty() || t.chars().count() > max || t.chars().any(char::is_control) {
            Err(format!("Text must be 1 to {max} characters without line breaks. Use a key step for Return."))
        } else {
            Ok(())
        }
    };
    let finite = |v: &[f64]| {
        if v.iter().all(|n| n.is_finite() && n.abs() < 20_000.0) {
            Ok(())
        } else {
            Err("A number is out of range.".to_string())
        }
    };
    for step in steps {
        match step {
            Step::Press(Names::Many(n)) if n.is_empty() || n.len() > 60 => {
                return Err("Press 1 to 60 controls per step.".into())
            }
            Step::Press(_) | Step::WaitText(_) | Step::Hover(Place::Name(_)) => {}
            Step::Hover(Place::Point(p)) => finite(p)?,
            Step::Fill(fields) => {
                if fields.is_empty() || fields.len() > 40 {
                    return Err("Fill 1 to 40 fields per step.".into());
                }
                fields
                    .values()
                    .filter(|t| !t.is_empty())
                    .try_for_each(|t| plain(t, 2000))?
            }
            Step::Click(p) | Step::DoubleClick(p) => finite(p)?,
            Step::Scroll(p) => finite(p)?,
            Step::DragTo(h) => finite(&[h.from[0], h.from[1], h.to[0], h.to[1]])?,
            Step::Drag(points) => {
                if points.len() < 2 || points.len() > 400 {
                    return Err("A drag needs 2 to 400 points.".into());
                }
                points.iter().try_for_each(|p| match p {
                    Place::Point(p) => finite(p),
                    Place::Name(_) => Ok(()),
                })?
            }
            Step::Move(m) if m.above.is_some() == m.below.is_some() => {
                return Err("A move needs either \"above\" or \"below\".".into())
            }
            Step::Move(_) => {}
            Step::TypeRing(r) => {
                finite(&[r.center[0], r.center[1], r.radius])?;
                if r.items.is_empty() || r.items.len() > 60 {
                    return Err("A ring needs 1 to 60 items.".into());
                }
                r.items.iter().try_for_each(|t| plain(t, 20))?
            }
            Step::Type(t) => plain(t, 2000)?,
            Step::Key(k) => keys::parse(k).map(|_| ())?,
            Step::WaitMs(n) if *n > 5000 => return Err("Wait at most 5000 ms.".into()),
            Step::WaitMs(_) => {}
        }
    }
    Ok(())
}

/// The other applications that these steps reach into.
pub fn receivers(steps: &[Step]) -> Vec<String> {
    let mut names: Vec<String> = steps
        .iter()
        .filter_map(|s| match s {
            Step::DragTo(h) => Some(h.app.clone()),
            _ => None,
        })
        .collect();
    names.dedup();
    names
}

pub fn look(pid: i32, positions: bool, started: Instant) -> Result<Value, String> {
    Ok(report(pid, &read(pid)?, positions, started))
}

const UNTITLED: &str = "(no title)";

/// The titles as clients see and send them.
fn titles(windows: &[(String, bool)]) -> Vec<String> {
    windows
        .iter()
        .map(|(title, _)| match title.trim() {
            "" => UNTITLED.to_string(),
            title => shorten(title),
        })
        .collect()
}

/// Makes one window the one that this call works with. `restore`: a minimized
/// window may be brought back, which the user will see.
pub fn choose_window(pid: i32, name: &str, restore: bool) -> Result<ax::Chosen, String> {
    let windows = ax::windows(pid);
    let titles = titles(&windows);
    let names: Vec<&str> = titles.iter().map(String::as_str).collect();
    let index = pick_index(&names, name).map_err(|e| {
        if is_missing(&e) {
            format!(
                "No window is named \"{name}\". Open windows: {}.",
                json!(titles)
            )
        } else {
            e.replace("controls", "windows")
        }
    })?;
    if windows[index].1 && !restore {
        return Err(format!(
            "The window \"{name}\" is minimized. Use do with \"front\": true if that does not disturb the user."
        ));
    }
    ax::choose(pid, index).ok_or_else(|| format!("The window \"{name}\" has just closed."))
}

/// The window as clients see it, and which others there are.
fn report(pid: i32, window: &Window, positions: bool, started: Instant) -> Value {
    let mut result = describe(window, positions, started);
    let windows = ax::windows(pid);
    if windows.len() > 1 {
        let list = titles(&windows).into_iter().zip(&windows);
        result["windows"] = list
            .map(|(title, (_, minimized))| match minimized {
                true => format!("{title} (minimized)"),
                false => title,
            })
            .collect();
    }
    result
}

fn describe(window: &Window, positions: bool, started: Instant) -> Value {
    let origin = window.rect;
    let place = |rect: Option<Rect>| {
        let (x, y) = rect?.center();
        Some([(x - origin.x).round() as i64, (y - origin.y).round() as i64])
    };
    let entry = |label: String, rect: Option<Rect>| match place(rect) {
        Some(at) => json!([label, at[0], at[1]]),
        None => json!([label]),
    };
    let controls: Vec<Value> = window
        .controls
        .iter()
        .filter(|c| {
            positions || !c.name.is_empty() || c.value.as_ref().is_some_and(|v| !v.is_empty())
        })
        .map(|c| {
            let mut label = shorten(&c.name);
            if c.role != "Button" || c.name.is_empty() {
                label = format!("{label} [{}]", c.role).trim().to_string();
            }
            if !c.enabled {
                label.push_str(" (disabled)");
            }
            if let Some(value) = &c.value {
                label.push_str(&format!(" = \"{}\"", shorten(value)));
            }
            if positions {
                entry(label, c.rect())
            } else {
                json!(label)
            }
        })
        .collect();
    let texts: Vec<Value> = window
        .texts
        .iter()
        .map(|(t, rect)| {
            if positions {
                entry(shorten(t), *rect)
            } else {
                json!(shorten(t))
            }
        })
        .collect();
    let areas: Vec<Value> = window
        .areas
        .iter()
        .map(|(name, rect)| match (positions, place(*rect), rect) {
            (true, Some(at), Some(r)) => {
                json!([shorten(name), at[0], at[1], r.w as i64, r.h as i64])
            }
            _ => json!(shorten(name)),
        })
        .collect();
    json!({
        "areas": areas,
        "title": shorten(&window.title),
        "size": [origin.w as i64, origin.h as i64],
        "texts": texts,
        "controls": controls,
        "ms": started.elapsed().as_millis() as u64,
    })
}

/// A known issuer prefix and the checksum every payment card number passes.
fn is_card(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| match (u32::from(b - b'0'), i % 2) {
            (d, 0) => d,
            (d, _) if d > 4 => d * 2 - 9,
            (d, _) => d * 2,
        })
        .sum();
    // Issuer prefixes in use: 3, 4, 5, 6, 9 and 2221 to 2720.
    let issuer = digits.get(..4).and_then(|p| p.parse::<u32>().ok());
    let known = issuer.is_some_and(|p| matches!(p, 3000..=6999 | 9000..=9999 | 2221..=2720));
    known && (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

/// Window text goes to the client, so keys and card numbers are left out.
fn hide_secrets(text: &str) -> String {
    const PREFIXES: &[&str] = &[
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "aiza",
        "akia",
    ];
    let only_digits = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    let mut words: Vec<&str> = text.split(' ').collect();
    for word in &mut words {
        let lower = word.to_lowercase();
        let plain = word.replace('-', "");
        if (word.len() >= 16 && PREFIXES.iter().any(|p| lower.starts_with(p)))
            || (only_digits(&plain) && is_card(&plain))
        {
            *word = "[hidden]";
        }
    }
    // Card numbers are usually written in groups of four.
    for i in 0..words.len().saturating_sub(3) {
        let group = &words[i..i + 4];
        if group.iter().all(|w| w.len() == 4 && only_digits(w)) && is_card(&group.concat()) {
            words[i..i + 4].fill("[hidden]");
        }
    }
    words.join(" ")
}

fn shorten(text: &str) -> String {
    let text = hide_secrets(&text.replace(['\n', '\r'], " "));
    match text.char_indices().nth(160) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// Reads the window. Web content describes itself only some time after the
/// first question, so the first reading of an application may take longer.
fn read(pid: i32) -> Result<Window, String> {
    let silent = |w: &Window| w.controls.iter().all(|c| c.name.is_empty());
    let mut window = ax::read_window(pid, READ_LIMIT)?;
    if silent(&window) && first_visit(pid) {
        ax::ask_for_page(pid);
        for _ in 0..8 {
            sleep(ms(250));
            window = ax::read_window(pid, READ_LIMIT)?;
            if !silent(&window) {
                break;
            }
        }
    }
    Ok(window)
}

/// Reading some windows takes long. Those are not read more often than needed.
const QUICK: Duration = Duration::from_millis(150);

/// Reads the window once it has stopped changing, so that clients do not have
/// to guess how long to wait.
fn settled(pid: i32) -> Result<Window, String> {
    let same = |a: &Window, b: &Window| {
        a.title == b.title
            && a.texts == b.texts
            && a.controls.len() == b.controls.len()
            && a.controls
                .iter()
                .zip(&b.controls)
                .all(|(a, b)| a.name == b.name && a.value == b.value && a.enabled == b.enabled)
    };
    let started = Instant::now();
    let mut last = ax::read_window(pid, READ_LIMIT)?;
    if started.elapsed() > QUICK {
        return Ok(last);
    }
    sleep(ms(120));
    while started.elapsed() < ms(800) {
        let next = ax::read_window(pid, READ_LIMIT)?;
        let done = same(&last, &next);
        last = next;
        if done {
            break;
        }
        sleep(ms(60));
    }
    Ok(last)
}

/// True once per process.
fn first_visit(pid: i32) -> bool {
    static SEEN: Mutex<Option<HashSet<i32>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.get_or_insert_with(HashSet::new).insert(pid)
}

/// Exact name, ignoring case. `Name#2` picks the second of several.
fn pick<'a>(controls: &'a [Control], query: &str) -> Result<&'a Control, String> {
    let names: Vec<&str> = controls.iter().map(|c| c.name.as_str()).collect();
    let error = match pick_index(&names, query) {
        Ok(i) => return Ok(&controls[i]),
        Err(e) => e,
    };
    // Clients often send the label exactly as look shows it.
    for role in controls.iter().map(|c| c.role).collect::<HashSet<_>>() {
        if let Some(name) = query.trim().strip_suffix(&format!(" [{role}]")) {
            let same: Vec<_> = controls.iter().filter(|c| c.role == role).collect();
            let names: Vec<&str> = same.iter().map(|c| c.name.as_str()).collect();
            return pick_index(&names, name).map(|i| same[i]);
        }
    }
    Err(error)
}

/// Whether the name was not there at all, rather than there several times.
fn is_missing(error: &str) -> bool {
    error.starts_with("No control")
}

/// Where something with this name is: a control, a displayed text, an area, or
/// an unnamed control that shows the name, as files in Finder do.
fn locate(window: &Window, name: &str) -> Result<Rect, String> {
    let found = match pick(&window.controls, name) {
        Ok(control) => control.rect(),
        Err(e) if !is_missing(&e) => return Err(e),
        Err(e) => {
            let named = |list: &[(String, Option<Rect>)]| {
                let names: Vec<&str> = list.iter().map(|(n, _)| n.as_str()).collect();
                pick_index(&names, name).map(|i| list[i].1)
            };
            let shown = || {
                let unnamed: Vec<&Control> = window
                    .controls
                    .iter()
                    .filter(|c| c.name.is_empty())
                    .collect();
                let values: Vec<&str> = unnamed
                    .iter()
                    .map(|c| c.value.as_deref().unwrap_or_default())
                    .collect();
                pick_index(&values, name).map(|i| unnamed[i].rect())
            };
            let or = |found: Result<_, String>, next: &dyn Fn() -> Result<_, String>| match found {
                Err(e) if is_missing(&e) => next(),
                other => other,
            };
            or(or(named(&window.texts), &|| named(&window.areas)), &shown).map_err(|other| {
                if is_missing(&other) {
                    e
                } else {
                    other
                }
            })?
        }
    };
    let rect = found.ok_or_else(|| format!("\"{name}\" has no position."))?;
    let ((x, y), w) = (rect.center(), window.rect);
    if x < w.x || y < w.y || x >= w.x + w.w || y >= w.y + w.h {
        return Err(format!("\"{name}\" is scrolled out of view."));
    }
    Ok(rect)
}

fn pick_index(names: &[&str], query: &str) -> Result<usize, String> {
    let find = |name: &str| -> Vec<usize> {
        let wanted = name.trim().to_lowercase();
        (0..names.len())
            .filter(|i| !wanted.is_empty() && names[*i].trim().to_lowercase() == wanted)
            .collect()
    };
    match find(query).as_slice() {
        [one] => return Ok(*one),
        [] => {}
        many => {
            let n = many.len();
            return Err(format!(
                "{n} controls are named \"{query}\". Use \"{query}#1\" to \"{query}#{n}\"."
            ));
        }
    }
    if let Some((name, nth)) = query.rsplit_once('#') {
        if let Some(n) = nth.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) {
            if let Some(i) = find(name).get(n) {
                return Ok(*i);
            }
        }
    }
    Err(format!("No control is named \"{query}\"."))
}

/// An unnamed click must not get around the approval a risky control needs.
fn allowed(name: &str) -> Result<(), String> {
    if policy::is_risky_name(name) && !consent::allow_all() {
        return Err(format!(
            "That point is on \"{name}\". Press it by name so the user can approve it."
        ));
    }
    Ok(())
}

fn menu_needs_front(name: &str) -> String {
    format!("An open menu would take the keyboard from the user. Choose an item with {{\"fill\":{{\"{name}\":\"item\"}}}}, or send \"front\": true if that does not disturb the user.")
}

struct Hands {
    pid: i32,
    rect: Rect,
    /// The stop counter this call started with.
    ticket: u64,
    /// The client may bring the application forward.
    may_front: bool,
    /// Approved applications that something may be dropped on.
    receivers: HashMap<String, i32>,
    enigo: Option<Enigo>,
}

impl Hands {
    fn check(&self) -> Result<(), String> {
        stop::keep_awake();
        if stop::count() != self.ticket {
            return Err("Stopped by the user.".into());
        }
        Ok(())
    }

    fn pause(&self, time: Duration) -> Result<(), String> {
        let until = Instant::now() + time;
        loop {
            self.check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            sleep(left.min(ms(50)));
        }
    }

    /// Brings the application forward once. If the user then switches away, the
    /// next input is refused instead of landing in the wrong window.
    fn front(&mut self) -> Result<&mut Enigo, String> {
        self.check()?;
        if self.enigo.is_none() {
            if !ax::bring_to_front(self.pid) {
                return Err("The application could not be brought to the front.".into());
            }
            if !ax::raise_chosen(self.pid) {
                return Err("The chosen window could not be brought to the front.".into());
            }
            self.enigo = Some(Enigo::new(&Settings::default()).map_err(|e| e.to_string())?);
        }
        if !ax::has_focus(self.pid) {
            return Err("Another application is in front now. No input was sent.".into());
        }
        self.enigo.as_mut().ok_or_else(|| "No input device.".into())
    }

    /// Input at a point reaches whatever window of the application is on top.
    fn clear(&self, at: (f64, f64)) -> Result<(), String> {
        if ax::is_clear(self.pid, at.0, at.1) {
            return Ok(());
        }
        Err("Another window of the same application covers that point of the chosen window. No input was sent. Press controls by name, or send \"front\": true if that does not disturb the user.".into())
    }

    /// Gives the window the keyboard inside its application.
    fn keyboard(&self, target: &Target) -> Result<Active, String> {
        let active = target.focus()?;
        if self.wait_for(|| ax::has_keys(self.pid))? {
            return Ok(active);
        }
        Err("The chosen window did not take the keyboard. Nothing was typed. Use fill, or send \"front\": true if that does not disturb the user.".into())
    }

    /// The window, when the input has to reach it behind the user's own.
    fn behind(&self) -> Result<Option<Target>, String> {
        self.check()?;
        if self.may_front || ax::has_focus(self.pid) {
            return Ok(None);
        }
        let window = ax::window_number(self.pid).ok_or_else(|| ax::no_window(self.pid))?;
        let rect = ax::window_rect(self.pid).ok_or("The window has no position.")?;
        Ok(Some(Target {
            pid: self.pid,
            window,
            origin: (rect.x, rect.y),
        }))
    }

    fn point(&self, p: [f64; 2]) -> Result<(f64, f64), String> {
        if p[0] < 0.0 || p[1] < 0.0 || p[0] >= self.rect.w || p[1] >= self.rect.h {
            return Err(format!("Point {p:?} is outside the window."));
        }
        Ok((self.rect.x + p[0], self.rect.y + p[1]))
    }

    /// The point must belong to this application, and an unnamed click must not
    /// get around the approval a risky control needs.
    fn uncovered(&self, at: (f64, f64), clicking: bool) -> Result<(), String> {
        let name = self.owned(at, self.pid)?;
        if clicking {
            allowed(&name)?;
        }
        Ok(())
    }

    /// The name of what is visible at a point that has to belong to `pid`.
    fn owned(&self, at: (f64, f64), pid: i32) -> Result<String, String> {
        let name = std::cell::OnceCell::new();
        // A window that was just activated needs a moment to come out on top.
        self.wait_for(|| {
            let found = ax::at(at.0, at.1).filter(|(owner, _)| *owner == pid);
            found.is_some_and(|(_, n)| name.set(n).is_ok())
        })?;
        name.into_inner()
            .ok_or_else(|| "Another window covers that point. No input was sent.".into())
    }

    fn go(&mut self, at: (f64, f64)) -> Result<(), String> {
        self.front()?;
        mouse::move_to(at)
    }

    fn click(&mut self, at: (f64, f64), count: i64, checked: bool) -> Result<(), String> {
        if let Some(target) = self.behind()? {
            self.clear(at)?;
            let _cover = Cover::over(self.pid);
            let found = ax::inside(self.pid, at.0, at.1);
            if let Some(control) = found.filter(|_| !checked) {
                allowed(&control.name)?;
                if matches!(control.role, "PopUpButton" | "MenuButton") {
                    return Err(menu_needs_front(&control.name));
                }
                let button = matches!(
                    control.role,
                    "Button" | "CheckBox" | "RadioButton" | "Link" | "MenuItem"
                );
                if button && count == 1 && control.press() == Press::Done {
                    return Ok(());
                }
            }
            return target.click(at, count);
        }
        self.front()?;
        self.uncovered(at, !checked)?;
        self.go(at)?;
        sleep(ms(12));
        for n in 1..=count {
            self.front()?;
            mouse::press(at, n)?;
            sleep(ms(12));
            mouse::release(at, n)?;
            sleep(ms(30));
        }
        Ok(())
    }

    /// Applications notice a pointer that travels, not one that jumps.
    fn hover(&mut self, at: (f64, f64)) -> Result<(), String> {
        if self.behind()?.is_some() {
            return Err("Hover needs the real pointer and the window in front. Send \"front\": true if that does not disturb the user.".into());
        }
        self.front()?;
        self.uncovered(at, false)?;
        let (w, h) = (self.rect.x + self.rect.w, self.rect.y + self.rect.h);
        for d in [6.0, 4.0, 2.0, 0.0] {
            let near = (
                (at.0 - d).clamp(self.rect.x, w),
                (at.1 - d).clamp(self.rect.y, h),
            );
            self.go(near)?;
            sleep(ms(15));
        }
        self.pause(ms(250))
    }

    fn drag_to(&mut self, step: &Handover) -> Result<(), String> {
        let receiver = *self.receivers.get(&step.app).ok_or("Unknown receiver.")?;
        let from = self.point(step.from)?;
        let rect =
            ax::window_rect(receiver).ok_or_else(|| format!("{} has no open window.", step.app))?;
        let [x, y] = step.to;
        if x < 0.0 || y < 0.0 || x >= rect.w || y >= rect.h {
            return Err(format!(
                "Point {:?} is outside the window of {}.",
                step.to, step.app
            ));
        }
        let _guard = self.behind()?.map(|_| Guard::start(receiver));
        self.drag(&[from, (rect.x + x, rect.y + y)], receiver)
    }

    fn drag(&mut self, path: &[(f64, f64)], receiver: i32) -> Result<(), String> {
        if let Some(target) = self.behind()? {
            self.clear(path[0])?;
            if receiver == self.pid {
                path.iter().try_for_each(|at| self.clear(*at))?;
            }
            let mut fine = vec![path[0]];
            for pair in path.windows(2) {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let parts = ((bx - ax).abs().max((by - ay).abs()) / 8.0).ceil().max(1.0);
                fine.extend((1..=parts as usize).map(|i| {
                    let t = i as f64 / parts;
                    (ax + (bx - ax) * t, ay + (by - ay) * t)
                }));
            }
            return target.drag(&fine, receiver, || self.check());
        }
        self.front()?;
        let last = path.len() - 1;
        for (i, at) in path.iter().enumerate() {
            let owner = if i == last { receiver } else { self.pid };
            self.owned(*at, owner)?;
        }
        self.go(path[0])?;
        sleep(ms(15));
        self.front()?;
        mouse::press(path[0], 1)?;
        sleep(ms(15));
        let mut last = path[0];
        let moved = path.windows(2).try_for_each(|pair| {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let parts = ((bx - ax).abs().max((by - ay).abs()) / 14.0)
                .ceil()
                .max(1.0);
            (1..=parts as usize).try_for_each(|i| {
                let t = i as f64 / parts;
                self.front()?;
                last = (ax + (bx - ax) * t, ay + (by - ay) * t);
                mouse::drag_to(last)?;
                sleep(ms(4));
                Ok::<(), String>(())
            })?;
            // Drawing applications cut a corner that is passed at full speed.
            // A path of many points is a curve and has no corners to keep.
            if path.len() <= 20 {
                sleep(ms(20));
            }
            Ok(())
        });
        sleep(ms(15));
        // The button is released whatever happened on the way.
        let released = mouse::release(last, 1);
        sleep(ms(30));
        moved.and(released)
    }

    /// Replaces what a field holds, then reads it back.
    fn fill(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        if self.behind()?.is_none() {
            self.front()?;
        }
        self.expect(window, name)?;
        let field = pick(&window.controls, name)?;
        if field.role == "PopUpButton" {
            return self.choose(window, name, text);
        }
        if !matches!(field.role, "TextField" | "TextArea" | "ComboBox") {
            return Err(format!("\"{name}\" is a {}, not a text field.", field.role));
        }
        let behind = self.behind()?;
        // Held until the field is done. Some pages drop the focus of a field
        // when their window stops being active.
        let mut active = behind.map(|t| t.focus()).transpose()?;
        field.request_focus();
        if !self.wait_for(|| field.is_focused(self.pid))? {
            let at = field.rect().ok_or(format!("\"{name}\" has no position."))?;
            self.click(at.center(), 1, true)?;
            if let Some(target) = behind {
                active = Some(target.focus()?);
            }
            if !self.wait_for(|| field.is_focused(self.pid))? {
                return Err(format!(
                    "\"{name}\" did not take the focus. Nothing was typed."
                ));
            }
        }
        if let Some(target) = behind {
            let (code, flags) = keys::to_code(&keys::parse("cmd+a")?)?;
            target.stroke(code, flags)?;
            if text.is_empty() {
                // 51: backspace.
                target.stroke(51, 0)?;
            } else {
                target.characters(text, || self.check())?;
            }
        } else {
            self.key("cmd+a")?;
            if text.is_empty() {
                self.key("backspace")?;
            } else {
                self.write(text)?;
            }
        }
        let holds = || field.read_value().unwrap_or_default();
        if self.wait_for(|| holds().trim() == text.trim())? {
            return Ok(());
        }
        if behind.is_some() {
            field.set_value(text);
            if self.wait_for(|| holds().trim() == text.trim())? {
                return Ok(());
            }
        }
        drop(active);
        Err(format!("\"{name}\" now holds \"{}\".", shorten(&holds())))
    }

    /// Picks an item of a pop-up button.
    fn choose(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        let wanted = text.trim().to_lowercase();
        let shows =
            |c: &Control| c.read_value().unwrap_or_default().trim().to_lowercase() == wanted;
        let Some(target) = self.behind()? else {
            self.press(window, &[name.to_string()])?;
            self.pause(ms(150))?;
            if let Err(e) = self.press(window, &[text.to_string()]) {
                let _ = self.key("escape");
                return Err(e);
            }
            let shown = self.wait_for(|| pick(&window.controls, name).is_ok_and(shows))?;
            return shown
                .then_some(())
                .ok_or(format!("\"{name}\" does not show \"{text}\"."));
        };
        // An open menu would take the keyboard from the user. Typing the name
        // of an item into the closed button picks it too.
        let button = pick(&window.controls, name)?;
        if shows(button) {
            return Ok(());
        }
        let _active = target.focus()?;
        button.request_focus();
        if !self.wait_for(|| button.is_focused(self.pid))? {
            return Err(format!(
                "\"{name}\" did not take the focus. Nothing was chosen."
            ));
        }
        // A space would open the menu.
        let word = text.split_whitespace().next().unwrap_or_default();
        target.characters(word, || self.check())?;
        // macOS applies it once the typing has paused for a second.
        for _ in 0..6 {
            if self.wait_for(|| shows(button))? {
                return Ok(());
            }
        }
        let now = shorten(&button.read_value().unwrap_or_default());
        Err(format!("\"{name}\" now shows \"{now}\". Its items are only listed while the menu is open, which needs \"front\": true."))
    }

    /// Waits up to 400 ms.
    fn wait_for(&self, done: impl Fn() -> bool) -> Result<bool, String> {
        for _ in 0..20 {
            self.check()?;
            if done() {
                return Ok(true);
            }
            sleep(ms(20));
        }
        Ok(false)
    }

    /// Reads the window again until the name is there. An earlier step may still
    /// be bringing it up.
    fn expect(&self, window: &mut Window, name: &str) -> Result<(), String> {
        let until = Instant::now() + ms(700);
        while matches!(locate(window, name), Err(e) if is_missing(&e)) {
            self.check()?;
            if Instant::now() > until {
                break;
            }
            sleep(ms(40));
            *window = ax::read_window(self.pid, READ_LIMIT)?;
        }
        Ok(())
    }

    fn place(&self, window: &mut Window, place: &Place) -> Result<(f64, f64), String> {
        match place {
            Place::Point(p) => self.point(*p),
            Place::Name(name) => {
                self.expect(window, name)?;
                Ok(locate(window, name)?.center())
            }
        }
    }

    /// Drags a list item to just above or below another one.
    fn reorder(&mut self, window: &mut Window, step: &Move) -> Result<(), String> {
        // After an earlier move the items are still sliding to their places.
        *window = settled(self.pid)?;
        let (next_to, share) = match (&step.above, &step.below) {
            (Some(name), _) => (name, 0.15),
            (None, Some(name)) => (name, 0.85),
            (None, None) => return Err("A move needs a place.".into()),
        };
        let (x, from) = locate(window, &step.item)?.center();
        let target = locate(window, next_to)?;
        let (cx, cy) = target.center();
        let row = ax::row_rect(self.pid, cx, cy).unwrap_or(target);
        self.drag(&[(x, from), (x, row.y + row.h * share)], self.pid)
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        let behind = self.behind()?;
        let _active = match &behind {
            Some(target) => Some(self.keyboard(target)?),
            None => self.front().map(|_| None)?,
        };
        if ax::focus_in(self.pid) == Focus::Secret {
            return Err("A password field has focus. The user types passwords.".into());
        }
        if let Some(target) = behind {
            return target.characters(text, || self.check());
        }
        self.front()?.text(text).map_err(|e| e.to_string())?;
        sleep(ms(25));
        Ok(())
    }

    fn key(&mut self, combo: &str) -> Result<(), String> {
        let keys = keys::parse(combo)?;
        if keys.contains(&keys::Named::Escape) {
            stop::sent_escape();
        }
        if let Some(target) = self.behind()? {
            let (code, flags) = keys::to_code(&keys)?;
            let _cover = Cover::over(self.pid);
            let _active = self.keyboard(&target)?;
            return target.stroke(code, flags);
        }
        let keys = keys
            .into_iter()
            .map(keys::to_enigo)
            .collect::<Result<Vec<_>, _>>()?;
        let enigo = self.front()?;
        let (last, modifiers) = keys.split_last().ok_or("No key.")?;
        let mut held = Vec::new();
        let mut result = Ok(());
        for m in modifiers {
            result = enigo.key(*m, Direction::Press);
            if result.is_err() {
                break;
            }
            held.push(*m);
        }
        if result.is_ok() {
            result = enigo.key(*last, Direction::Click);
        }
        for m in held.iter().rev() {
            let _ = enigo.key(*m, Direction::Release);
        }
        sleep(ms(40));
        result.map_err(|e| e.to_string())
    }

    fn press(&mut self, window: &mut Window, names: &[String]) -> Result<(), String> {
        for (i, name) in names.iter().enumerate() {
            self.check()?;
            self.expect(window, name)?;
            let done = format!("{i} of {} pressed.", names.len());
            let control = match pick(&window.controls, name) {
                Ok(control) => control,
                // A displayed text, such as a row of a list.
                Err(e) if is_missing(&e) => {
                    let at = locate(window, name)
                        .map_err(|e| format!("{e} {done}"))?
                        .center();
                    let cover = self.behind()?.map(|_| Cover::over(self.pid));
                    if cover.is_none() || !ax::select_row(self.pid, at.0, at.1) {
                        self.click(at, 1, false)
                            .map_err(|e| format!("{e} {done}"))?;
                    }
                    continue;
                }
                Err(e) => return Err(format!("{e} {done}")),
            };
            if !control.enabled {
                return Err(format!("\"{name}\" is disabled. {done}"));
            }
            if matches!(control.role, "PopUpButton" | "MenuButton") && self.behind()?.is_some() {
                return Err(format!("{} {done}", menu_needs_front(name)));
            }
            let cover = self.behind()?.map(|_| Cover::over(self.pid));
            let pressed = control.press();
            drop(cover);
            match pressed {
                Press::Done => {}
                Press::Unsupported => {
                    let at = control
                        .rect()
                        .ok_or_else(|| format!("\"{name}\" has no position. {done}"))?
                        .center();
                    self.click(at, 1, true).map_err(|e| format!("{e} {done}"))?;
                }
                Press::Unclear(code) => {
                    return Err(format!("\"{name}\" was pressed but the application did not confirm it ({code}). Look before repeating. {done}"))
                }
            }
            sleep(ms(8));
        }
        Ok(())
    }

    fn wait_text(&mut self, window: &mut Window, text: &str) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(5);
        let wanted = text.to_lowercase();
        loop {
            self.check()?;
            *window = ax::read_window(self.pid, READ_LIMIT)?;
            if window
                .texts
                .iter()
                .any(|(t, _)| t.to_lowercase().contains(&wanted))
            {
                return Ok(());
            }
            if Instant::now() > until {
                return Err(format!("\"{text}\" did not appear within 5 seconds."));
            }
            sleep(ms(60));
        }
    }
}

pub fn run(
    pid: i32,
    steps: &[Step],
    positions: bool,
    may_front: bool,
    receivers: HashMap<String, i32>,
    ticket: u64,
) -> Result<Value, String> {
    let started = Instant::now();
    let mut window = read(pid)?;
    // The first reading may have had to wait for a page, so time another one.
    let again = Instant::now();
    if let Ok(fresh) = ax::read_window(pid, READ_LIMIT) {
        window = fresh;
    }
    let quick = again.elapsed() < QUICK;
    let mut hands = Hands {
        pid,
        rect: window.rect,
        ticket,
        may_front,
        receivers,
        enigo: None,
    };
    let _guard = hands.behind()?.map(|_| Guard::start(pid));
    for (i, step) in steps.iter().enumerate() {
        // The step before may have replaced controls that keep their names.
        let passive = |s: &Step| matches!(s, Step::WaitMs(_) | Step::WaitText(_));
        let fresh = if i > 0 && !passive(step) && quick {
            ax::read_window(pid, READ_LIMIT).map(|w| window = w)
        } else {
            Ok(())
        };
        let result = fresh.and_then(|()| match step {
            Step::Press(Names::One(n)) => hands.press(&mut window, std::slice::from_ref(n)),
            Step::Press(Names::Many(names)) => hands.press(&mut window, names),
            Step::Fill(fields) => fields
                .iter()
                .try_for_each(|(name, text)| hands.fill(&mut window, name, text)),
            Step::Hover(place) => hands
                .place(&mut window, place)
                .and_then(|at| hands.hover(at)),
            Step::Click(p) => hands.point(*p).and_then(|at| hands.click(at, 1, false)),
            Step::DoubleClick(p) => hands.point(*p).and_then(|at| hands.click(at, 2, false)),
            Step::Drag(points) => points
                .iter()
                .map(|p| hands.place(&mut window, p))
                .collect::<Result<Vec<_>, _>>()
                .and_then(|path| hands.drag(&path, pid)),
            Step::Move(step) => hands.reorder(&mut window, step),
            Step::DragTo(step) => hands.drag_to(step),
            Step::TypeRing(ring) => ring.items.iter().enumerate().try_for_each(|(n, item)| {
                let angle = std::f64::consts::TAU * n as f64 / ring.items.len() as f64;
                let at = hands.point([
                    ring.center[0] + ring.radius * angle.sin(),
                    ring.center[1] - ring.radius * angle.cos(),
                ])?;
                hands.click(at, 1, false)?;
                hands.write(item)
            }),
            Step::Type(text) => hands.write(text),
            Step::Key(combo) => hands.key(combo),
            Step::Scroll([x, y, lines]) => hands.point([*x, *y]).and_then(|at| {
                if let Some(target) = hands.behind()? {
                    hands.clear(at)?;
                    return target.scroll(at, lines.round() as i32);
                }
                hands.front()?;
                hands.uncovered(at, false)?;
                hands.go(at)?;
                hands
                    .front()?
                    .scroll(lines.round() as i32, Axis::Vertical)
                    .map_err(|e| e.to_string())
            }),
            Step::WaitText(text) => hands.wait_text(&mut window, text),
            Step::WaitMs(n) => hands.pause(ms(*n)),
        });
        if let Err(e) = result {
            let e = format!("Step {} of {} failed: {e}", i + 1, steps.len());
            if stop::count() != ticket {
                return Err(e);
            }
            // Often a dialog is in the way. Seeing it saves the client a call.
            ax::forget_closed(pid);
            let now = settled(pid).map(|w| report(pid, &w, positions, started));
            return Err(now.map_or(e.clone(), |now| format!("{e}\nThe window now: {now}")));
        }
    }
    ax::forget_closed(pid);
    match settled(pid) {
        Ok(window) => Ok(report(pid, &window, positions, started)),
        // The steps may have closed it. That is no failure.
        Err(_) if ax::is_trusted() && ax::window_number(pid).is_none() => Ok(json!({
            "note": "All steps ran. The application has no open window now.",
            "windows": [],
            "ms": started.elapsed().as_millis() as u64,
        })),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn steps(v: Value) -> Result<Vec<Step>, String> {
        let s: Vec<Step> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        validate(&s, false).map(|_| s)
    }

    #[test]
    fn steps_are_parsed_strictly_and_bounded() {
        assert!(steps(json!([
            {"press":["All Clear","4"]},{"press":"Equals"},{"drag":[[1,2],[3,4]]},
            {"drag":["notes.txt","Archive"]},{"move":{"item":"A","above":"B"}},
            {"drag_to":{"from":[1,2],"app":"TextEdit","to":[3,4]}},
            {"type_ring":{"center":[10,10],"radius":5,"items":["12","1"]}},
            {"fill":{"Name":"A","Note":""}},{"hover":"Actions"},{"hover":[1,2]},
            {"key":"cmd+z"},{"scroll":[1,1,3]},{"wait_ms":10}
        ]))
        .is_ok());
        for bad in [
            json!([]),
            json!([{"shell":"ls"}]),
            json!([{"type":"two\nlines"}]),
            json!([{"drag":[[1,2]]}]),
            json!([{"key":"cmd+nope"}]),
            json!([{"wait_ms":60000}]),
            json!([{"fill":{}}]),
            json!([{"move":{"item":"A"}}]),
            json!([{"move":{"item":"A","above":"B","below":"C"}}]),
            json!([{"fill":{"Name":"two\nlines"}}]),
            json!([{"click":[1e9,2]}]),
            json!([{"press":"A","type":"B"}]),
        ] {
            assert!(steps(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_and_card_numbers_are_hidden_but_results_are_not() {
        assert_eq!(
            shorten("card 4111 1111 1111 1111 ok"),
            "card [hidden] [hidden] [hidden] [hidden] ok"
        );
        assert_eq!(shorten("4111111111111111"), "[hidden]");
        assert!(!shorten("token sk-abcdefghijklmnop1234").contains("abcdef"));
        for plain in [
            "45 + 18",
            "12.750",
            "2048 1024 512 256",
            "2048 2048 1024 1024",
            "Call 555 1234",
        ] {
            assert_eq!(shorten(plain), plain);
        }
    }

    #[test]
    fn windows_are_listed_as_they_can_be_sent_back() {
        let list = ["notes.txt", " ", "notes.txt"].map(|t| (t.to_string(), false));
        let titles = titles(&list);
        assert_eq!(titles, ["notes.txt", UNTITLED, "notes.txt"]);
        let names: Vec<&str> = titles.iter().map(String::as_str).collect();
        assert_eq!(pick_index(&names, "notes.txt#2"), Ok(2));
        assert_eq!(pick_index(&names, UNTITLED), Ok(1));
    }

    #[test]
    fn a_name_must_point_to_one_control() {
        let names = ["Save", "save", "Cancel", "C#"];
        assert_eq!(pick_index(&names, "cancel"), Ok(2));
        assert!(pick_index(&names, "Save").is_err());
        assert_eq!(pick_index(&names, "Save#2"), Ok(1));
        assert_eq!(pick_index(&names, "C#"), Ok(3));
        for bad in ["Save#3", "Save#0", "Gone", ""] {
            assert!(pick_index(&names, bad).is_err(), "{bad}");
        }
    }
}
