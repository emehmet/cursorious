//! The steps of one call: press, draw, type and wait in one application.
use crate::{
    ax::{self, Control, Focus, Press, Rect, Window},
    background::{Active, Guard, Target},
    consent,
    cover::Cover,
    image, keys, mouse, policy, show, stop,
    watch::{self, Aside},
};
use enigo::{Axis, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use objc2_app_kit::NSRunningApplication;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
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

/// Names and texts in the order they were sent. Choosing one field may change
/// which others are there.
#[derive(Clone, Debug)]
pub struct Fields(Vec<(String, String)>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Pairs;
        impl<'de> serde::de::Visitor<'de> for Pairs {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object with a text for each field")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Fields, A::Error> {
                let mut fields = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    fields.push(pair);
                }
                Ok(Fields(fields))
            }
        }
        from.deserialize_map(Pairs)
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Press(Names),
    Fill(Fields),
    Hover(Place),
    Click(Place),
    DoubleClick(Place),
    /// A path in the menu bar.
    Menu(Vec<String>),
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
    let text = |t: &str, max: usize, allowed: &[char]| {
        let refused = |c: char| c.is_control() && !allowed.contains(&c);
        if t.is_empty() || t.chars().count() > max || t.chars().any(refused) {
            Err(format!("Text must be 1 to {max} characters without line breaks. Use a key step for Return."))
        } else {
            Ok(())
        }
    };
    let plain = |t: &str, max: usize| text(t, max, &[]);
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
            Step::Press(_) | Step::WaitText(_) => {}
            Step::Hover(place) | Step::Click(place) | Step::DoubleClick(place) => {
                if let Place::Point(p) = place {
                    finite(p)?
                }
            }
            Step::Menu(path) if path.is_empty() || path.len() > 6 => {
                return Err(
                    "A menu step names the menu and the item, such as [\"File\",\"Save\"].".into(),
                )
            }
            Step::Menu(_) => {}
            Step::Fill(Fields(fields)) => {
                if fields.is_empty() || fields.len() > 40 {
                    return Err("Fill 1 to 40 fields per step.".into());
                }
                fields
                    .iter()
                    .map(|(_, text)| text)
                    .filter(|t| !t.is_empty())
                    .try_for_each(|t| plain(t, 2000))?
            }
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
            Step::Type(t) => text(t, 4000, &['\n', '\t'])?,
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
    let mut result = report(pid, &read(pid)?, positions, started);
    result["menus"] = json!(ax::menus(pid));
    Ok(result)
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
            "The window \"{name}\" is minimized. Use do with \"front\": true to ask the user for that."
        ));
    }
    ax::choose(pid, index).ok_or_else(|| format!("The window \"{name}\" has just closed."))
}

/// Without a name an application means its front window. That may be the user's
/// own while they are working elsewhere, so the agent stays with the window it
/// has used, and has to name one before it acts in theirs.
pub fn stay(pid: i32, last: Option<u32>, acts: bool) -> Result<Option<ax::Chosen>, String> {
    if let Some(chosen) = last.and_then(|number| ax::choose_number(pid, number)) {
        return Ok(Some(chosen));
    }
    let windows = ax::windows(pid);
    if acts && windows.len() > 1 && ax::has_focus(pid) {
        return Err(format!(
            "The user is working in this application. Say with \"window\" which one is meant. Open windows: {}.",
            json!(titles(&windows))
        ));
    }
    Ok(None)
}

/// The window as clients see it, and which others there are.
fn report(pid: i32, window: &Window, positions: bool, started: Instant) -> Value {
    let mut result = describe(window, positions || window.seen, started);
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
    if window.seen {
        result["menus"] = json!(ax::menus(pid));
    }
    if is_silent(window, is_browser(&bundle(pid))) && is_chromium(pid) && ax::is_covered(pid) {
        result["note"] = json!("Other windows have covered this one completely since its page was loaded, and such a page describes nothing. Ask the user to let a part of the window show once, or send \"front\": true to ask them for that.");
    }
    result
}

/// How look shows a control, without its state.
fn label(c: &Control) -> String {
    let name = shorten(&c.name);
    if c.role == "Button" && !name.is_empty() {
        return name;
    }
    format!("{name} [{}]", c.role).trim().to_string()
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
        // The toolbars of a spreadsheet would hide the sheet.
        .filter(|c| window.cells.is_empty() || !c.tool)
        .filter(|c| {
            positions || !c.name.is_empty() || c.value.as_ref().is_some_and(|v| !v.is_empty())
        })
        .map(|c| {
            let mut label = label(c);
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
    let mut room = 30_000usize;
    let texts: Vec<Value> = window
        .texts
        .iter()
        .map_while(|(t, rect)| {
            let text = clean(t, 4000);
            room = room.checked_sub(text.len())?;
            Some(match positions {
                true => entry(text, *rect),
                false => json!(text),
            })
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
    let mut result = json!({
        "title": shorten(&window.title),
        "size": [origin.w as i64, origin.h as i64],
        "areas": areas,
        "controls": controls,
        "texts": texts,
        "ms": started.elapsed().as_millis() as u64,
    });
    if texts.len() < window.texts.len() {
        result["texts_left_out"] = json!(window.texts.len() - texts.len());
    }
    if let Some(url) = &window.url {
        result["url"] = json!(clean(url, 2000));
    }
    if !window.cells.is_empty() {
        // The only radio buttons outside the toolbars are the sheets.
        let sheets = window.controls.iter().filter(|c| c.role == "RadioButton");
        let sheets: Vec<&str> = sheets.filter(|c| !c.tool).map(|c| &*c.name).collect();
        if sheets.len() > 1 {
            result["sheets"] = json!(sheets);
        }
        result["cells"] = json!(rows(window));
    }
    if window.seen {
        result["note"] = json!("This application describes nothing, so the texts were recognized in a picture: [text, x, y]. Press, click and double_click take these texts as names, and fill takes the caption in front of a field.");
    }
    result
}

/// Everything the window shows, to compare it with a later reading.
fn contents(window: &Window) -> Vec<String> {
    let controls = window.controls.iter();
    let controls = controls.map(|c| format!("{} {:?} {}", c.name, c.value, c.enabled));
    let texts = window.texts.iter().map(|(t, _)| t.clone());
    controls.chain(texts).chain(rows(window)).collect()
}

/// The filled cells of a spreadsheet, one text for every row.
fn rows(window: &Window) -> Vec<String> {
    let mut rows: Vec<(u32, String)> = Vec::new();
    for cell in window.cells.iter().filter(|c| !c.value.is_empty()) {
        let text = format!("{}={}", cell.name(), clean(&cell.value, 1000));
        match rows.last_mut() {
            Some((row, line)) if *row == cell.at.0 => {
                line.push_str(" | ");
                line.push_str(&text);
            }
            _ => rows.push((cell.at.0, text)),
        }
    }
    rows.into_iter().map(|(_, line)| line).collect()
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

/// A name or a value.
fn shorten(text: &str) -> String {
    clean(&text.replace(['\n', '\r'], " "), 160)
}

pub fn clean(text: &str, max: usize) -> String {
    let lines: Vec<String> = text.lines().map(hide_secrets).collect();
    let text = lines.join("\n");
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// The bundle identifier in lower case.
fn bundle(pid: i32) -> String {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleIdentifier())
        .map(|b| b.to_string().to_lowercase())
        .unwrap_or_default()
}

fn is_browser(bundle: &str) -> bool {
    const BROWSERS: &[&str] = &[
        "com.google.chrome",
        "org.chromium",
        "com.microsoft.edgemac",
        "com.brave.browser",
        "com.vivaldi",
        "com.operasoftware",
        "company.thebrowser",
    ];
    BROWSERS.iter().any(|b| bundle.starts_with(b))
}

/// Whether its windows are web pages drawn by Chromium.
fn is_chromium(pid: i32) -> bool {
    let electron = || {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        let path = app.bundleURL()?.path()?.to_string();
        let frameworks = std::path::Path::new(&path).join("Contents/Frameworks");
        Some(frameworks.join("Electron Framework.framework").exists())
    };
    is_browser(&bundle(pid)) || electron() == Some(true)
}

/// The page in the window has not described itself.
fn is_silent(window: &Window, browser: bool) -> bool {
    match browser {
        true => window.url.is_none(),
        false => window.controls.iter().all(|c| c.name.is_empty()),
    }
}

/// Reads the window. Web content describes itself only some time after the
/// first question, so the first reading of an application may take longer.
fn read(pid: i32) -> Result<Window, String> {
    let mut window = ax::read_window(pid, READ_LIMIT)?;
    let first = first_visit(pid);
    let browser = is_browser(&bundle(pid));
    let silent = |w: &Window| is_silent(w, browser);
    if silent(&window) && is_chromium(pid) && ax::is_covered(pid) {
        ax::ask_for_page(pid, browser);
        let until = Instant::now() + ms(2500);
        let glimpse = ax::glimpse(pid);
        while glimpse.is_some() && silent(&window) && Instant::now() < until {
            sleep(ms(60));
            window = ax::read_window(pid, READ_LIMIT)?;
        }
        drop(glimpse);
    } else if first && silent(&window) {
        ax::ask_for_page(pid, browser);
        for _ in 0..8 {
            sleep(ms(250));
            window = ax::read_window(pid, READ_LIMIT)?;
            if !silent(&window) {
                break;
            }
        }
    }
    if refresh(pid, &window) {
        window = ax::read_window(pid, READ_LIMIT)?;
    }
    recognize(pid, &mut window, false);
    Ok(window)
}

/// Nothing in it can be named.
fn is_blank(window: &Window) -> bool {
    window.controls.iter().all(|c| c.name.is_empty())
        && window.areas.is_empty()
        && window.cells.is_empty()
        && window.texts.len() <= 1
}

/// An application that describes nothing is read the way people do.
fn recognize(pid: i32, window: &mut Window, settled: bool) {
    if is_blank(window) && image::enabled() {
        if let Ok(found) = image::read(pid, settled) {
            window.texts = found.into_iter().map(|(t, r)| (t, Some(r))).collect();
            window.seen = true;
        }
    }
}

/// Reading some windows takes long. Those are not read more often than needed.
const QUICK: Duration = Duration::from_millis(150);

/// A page behind other windows does not report what has changed in it until it
/// is asked for something. Nothing moves, as the control is in view already.
fn refresh(pid: i32, window: &Window) -> bool {
    if window.url.is_none() || !ax::is_covered(pid) {
        return false;
    }
    // The controls of the window itself come first, those of the page last.
    let mut inner = window.controls.iter().rev();
    let asked = inner
        .find(|c| !c.name.is_empty() && c.rect().is_some())
        .is_some_and(Control::reveal);
    if asked {
        sleep(ms(60));
    }
    asked
}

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
    if is_blank(&last) {
        sleep(ms(100));
        last = ax::read_window(pid, READ_LIMIT)?;
        recognize(pid, &mut last, true);
        return Ok(last);
    }
    if started.elapsed() > QUICK {
        return Ok(last);
    }
    sleep(ms(120));
    refresh(pid, &last);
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
    // With the value behind it, or a long name with its end left out.
    let shown = query.split("] = \"").next().unwrap_or(query).trim();
    let shown = match query.contains("] = \"") {
        true => format!("{shown}]"),
        false => shown.trim_end_matches(" (disabled)").to_string(),
    };
    let mut same = controls
        .iter()
        .filter(|c| is_missing(&error) && (label(c) == shown || shorten(&c.name) == shown));
    match (same.next(), same.next()) {
        (Some(one), None) if !shown.is_empty() => Ok(one),
        _ => Err(error),
    }
}

/// Whether the name was not there at all, rather than there several times.
fn is_missing(error: &str) -> bool {
    error.starts_with("No control")
}

/// Where something with this name is: a control, a displayed text, an area, or
/// an unnamed control that shows the name, as files in Finder do.
fn locate(window: &Window, name: &str) -> Result<Rect, String> {
    if window.seen {
        return locate_seen(window, name);
    }
    if let Some(cell) = window.cells.iter().find(|c| c.name() == name) {
        return cell.rect().ok_or(format!("\"{name}\" has no position."));
    }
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

/// Whether it is there, but scrolled out of view.
fn is_out_of_view(error: &str) -> bool {
    error.ends_with("has no position.") || error.ends_with("is scrolled out of view.")
}

/// Asks the application to scroll to a control or a text.
fn reveal(window: &Window, name: &str) -> bool {
    if let Ok(control) = pick(&window.controls, name) {
        return control.reveal();
    }
    let texts: Vec<&str> = window.texts.iter().map(|(t, _)| t.as_str()).collect();
    pick_index(&texts, name).is_ok_and(|i| window.reveal_text(i))
}

fn is_clipped(window: &Window, name: &str) -> bool {
    if let Ok(control) = pick(&window.controls, name) {
        return control.is_clipped();
    }
    let texts: Vec<&str> = window.texts.iter().map(|(t, _)| t.as_str()).collect();
    pick_index(&texts, name).is_ok_and(|i| window.is_text_clipped(i))
}

/// The recognized text that follows on the same line, if it is close.
fn beside(window: &Window, caption: Rect) -> Option<(String, Rect)> {
    let (_, y) = caption.center();
    let end = caption.x + caption.w;
    let mut next: Vec<_> = window
        .texts
        .iter()
        .filter_map(|(t, rect)| Some((t, (*rect)?)))
        .filter(|(_, r)| (r.center().1 - y).abs() < caption.h * 0.7)
        .filter(|(_, r)| (end - 2.0..end + 90.0).contains(&r.x))
        .collect();
    next.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    next.first().map(|(t, r)| (t.to_string(), *r))
}

/// A recognized text. Neighbouring words may have been taken for one text, so a
/// part of it will do if it is there only once.
fn locate_seen(window: &Window, name: &str) -> Result<Rect, String> {
    let texts: Vec<&str> = window.texts.iter().map(|(t, _)| t.as_str()).collect();
    let error = match pick_index(&texts, name) {
        Ok(i) => return window.texts[i].1.ok_or("That text has no position.".into()),
        Err(e) if !is_missing(&e) => return Err(e),
        Err(_) => format!("No control is named \"{name}\". It is not among the recognized texts."),
    };
    let wanted = name.trim().to_lowercase();
    let mut parts = window.texts.iter().filter_map(|(t, rect)| {
        let text = t.to_lowercase();
        let start = text.find(&wanted)?;
        let before = text[..start].chars().count() as f64;
        let (all, part) = (text.chars().count() as f64, wanted.chars().count() as f64);
        let rect = (*rect)?;
        Some(Rect {
            x: rect.x + rect.w * before / all,
            w: rect.w * part / all,
            ..rect
        })
    });
    match (parts.next(), parts.next()) {
        (Some(one), None) if !wanted.is_empty() => Ok(one),
        _ => Err(error),
    }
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

/// Whether a cell shows what was typed. 1246.80 becomes 1246.8.
fn same_value(shown: &str, typed: &str) -> bool {
    let (shown, typed) = (shown.trim(), typed.trim());
    let number = |t: &str| t.replace(['$', '€', '₺', ','], "").parse::<f64>().ok();
    // LibreOffice corrects some capital letters.
    shown.to_lowercase() == typed.to_lowercase()
        || number(shown).is_some_and(|n| number(typed) == Some(n))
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
    format!("An open menu would take the keyboard from the user. Choose an item with {{\"fill\":{{\"{name}\":\"item\"}}}}, or send \"front\": true to ask the user for that.")
}

struct Hands {
    pid: i32,
    rect: Rect,
    /// The stop counter this call started with.
    ticket: u64,
    /// The client needs the front, and the user is there.
    may_front: bool,
    /// Real input of the current step has been sent.
    sent: bool,
    /// The current step has used the pointer behind other windows.
    pointed: bool,
    /// Such a step seemed to have no effect.
    ignored: bool,
    /// A web page has seen only the two ends of a drag.
    jumped: bool,
    /// Where the user's pointer was before this step took it, and where the
    /// step has left it.
    borrowed: Option<[(f64, f64); 2]>,
    /// Approved applications that something may be dropped on.
    receivers: HashMap<String, i32>,
    enigo: Option<Enigo>,
    /// LibreOffice: behind other windows it ignores the pointer, but its keys
    /// work, and every cell can be reached with them.
    office: bool,
    /// The window describes nothing. Such applications often use GTK.
    blind: bool,
    /// One of `DEAF_APPS`.
    deaf: bool,
}

/// Applications that ignore the pointer and the keyboard behind other windows.
const DEAF_APPS: &[&str] = &["com.ximian.pinta"];
const DEAF: &str = "This application ignores such input while it is behind other windows. Nothing was sent. Use a menu step, or send \"front\": true to ask the user for that. In LibreOffice, pressing a cell or a sheet and filling cells by name works as well.";

const STROKE: &str = "Behind other windows a web page sees only the two ends of a stroke. Nothing was sent. Send \"front\": true to ask the user for that.";
const NO_SCROLL: &str = "Scrolling behind other windows changed nothing here, so this application may ignore it. Send \"front\": true to ask the user for that.";

/// What sort of input a step sends.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Input {
    Keys,
    Click,
    Wheel,
}
impl Input {
    /// The pointer input of a step, if it has any.
    fn pointer(step: &Step) -> Option<Self> {
        match step {
            Step::Click(_) | Step::DoubleClick(_) | Step::Drag(_) | Step::DragTo(_) => {
                Some(Self::Click)
            }
            Step::Scroll(_) => Some(Self::Wheel),
            _ => None,
        }
    }
}

/// Whether an application takes pointer input behind other windows. macOS does
/// not tell, so this is learned from what its windows show afterwards.
#[derive(Clone, PartialEq, Debug)]
enum Hearing {
    Hears,
    /// This step seemed to have no effect there.
    Doubt(String),
    /// The same step then worked in front.
    Deaf,
}
impl Hearing {
    /// What a step adds to it. Nothing when it proves nothing.
    fn learn(known: Option<&Self>, step: &str, behind: bool, changed: bool) -> Option<Self> {
        match (behind, changed) {
            (true, true) => Some(Self::Hears),
            (true, false) => Some(Self::Doubt(step.into())),
            // Only the same step. Another one would have worked behind as well.
            (false, true) if known == Some(&Self::Doubt(step.into())) => Some(Self::Deaf),
            _ => None,
        }
    }
}

/// Kept until Cursorious quits, so a wrong guess does not stay forever.
static HEARING: Mutex<Option<HashMap<(String, Input), Hearing>>> = Mutex::new(None);

fn hearing(app: &str, input: Input) -> Option<Hearing> {
    let known = HEARING.lock().unwrap_or_else(|e| e.into_inner());
    known.as_ref()?.get(&(app.into(), input)).cloned()
}

/// The user has gone to another window at just that moment.
const LEFT: &str =
    "The user has gone to another window meanwhile. The rest of this step was not sent.";
const SHARED: &str = "The user is working in another window of this application, which would lose the keyboard. Nothing was sent. Press controls and fill fields by name, or send \"front\": true to ask the user for that.";

/// All problems that end once the user comes say so in this way.
fn needs_front(problem: &str) -> bool {
    problem.contains("\"front\": true")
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

    /// The real pointer and keyboard. If the user switches away, the next input
    /// is refused instead of landing in the wrong window.
    fn front(&mut self) -> Result<&mut Enigo, String> {
        self.check()?;
        if self.enigo.is_none() {
            if self.may_front && !ax::bring_to_front(self.pid) {
                return Err("The application could not be brought to the front.".into());
            }
            if self.may_front && !ax::raise_chosen(self.pid) {
                return Err("The chosen window could not be brought to the front.".into());
            }
            self.enigo = Some(Enigo::new(&Settings::default()).map_err(|e| e.to_string())?);
        }
        if !ax::has_focus(self.pid) || !ax::has_keys(self.pid) {
            return Err(LEFT.into());
        }
        self.enigo.as_mut().ok_or_else(|| "No input device.".into())
    }

    /// Input at a point reaches whatever window of the application is on top.
    fn clear(&self, at: (f64, f64)) -> Result<(), String> {
        if ax::is_clear(self.pid, at.0, at.1) {
            return Ok(());
        }
        Err("Another window of the same application covers that point of the chosen window. No input was sent. Press controls by name, or send \"front\": true to ask the user for that.".into())
    }

    /// Gives the window the keyboard inside its application.
    fn keyboard(&self, target: &Target) -> Result<Active, String> {
        self.reachable(Input::Keys)?;
        let active = target.focus()?;
        if self.wait_for(|| ax::has_keys(self.pid))? {
            return Ok(active);
        }
        Err(match ax::focused_title(self.pid) {
            Some(title) => format!("The window {title:?} of this application has the keyboard and does not give it away. Nothing was typed. Finish or close that one first, for example with \"window\": {title:?} and the step {{\"key\":\"escape\"}}. Then send these steps again."),
            None => "The chosen window did not take the keyboard. Nothing was typed. Use fill, or send \"front\": true to ask the user for that.".into(),
        })
    }

    /// An application has one keyboard for all its windows.
    fn not_shared(&self) -> Result<(), String> {
        match ax::has_focus(self.pid) {
            true => Err(SHARED.into()),
            false => Ok(()),
        }
    }

    /// Whether input behind other windows has an effect at all. LibreOffice
    /// takes keys there, but not the pointer.
    fn reachable(&self, input: Input) -> Result<(), String> {
        self.not_shared()?;
        let learned = || hearing(&bundle(self.pid), input) == Some(Hearing::Deaf);
        match self.deaf || (input != Input::Keys && self.office) || learned() {
            true => Err(DEAF.into()),
            false => Ok(()),
        }
    }

    /// The window, when the input has to reach it behind the user's own. Asked
    /// before every step, as the user may come and go at any time.
    fn behind(&self) -> Result<Option<Target>, String> {
        self.check()?;
        if self.may_front || (ax::has_focus(self.pid) && ax::has_keys(self.pid)) {
            return Ok(None);
        }
        self.target().map(Some)
    }

    fn target(&self) -> Result<Target, String> {
        let window = ax::window_number(self.pid).ok_or_else(|| ax::no_window(self.pid))?;
        let rect = ax::window_rect(self.pid).ok_or("The window has no position.")?;
        Ok(Target {
            pid: self.pid,
            window,
            origin: (rect.x, rect.y),
        })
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
        let home = self.borrowed.map(|[home, _]| home).or_else(mouse::location);
        self.borrowed = home.map(|home| [home, at]);
        mouse::move_to(at)
    }

    /// Puts the user's pointer back, unless they are moving it themselves.
    fn give_back(&mut self) {
        let Some([home, left]) = self.borrowed.take() else {
            return;
        };
        let near = |p: (f64, f64)| (p.0 - left.0).abs() < 3.0 && (p.1 - left.1).abs() < 3.0;
        if mouse::location().is_some_and(near) {
            let _ = mouse::move_to(home);
        }
    }

    fn click(&mut self, at: (f64, f64), count: i64, checked: bool) -> Result<(), String> {
        if let Some(target) = self.behind()? {
            self.clear(at)?;
            if self.office {
                return Err(DEAF.into());
            }
            show::point(self.pid, at, true);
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
                self.sent |= button && count == 1;
                if button && count == 1 && control.press() == Press::Done {
                    return Ok(());
                }
            }
            self.reachable(Input::Click)?;
            self.pointed = true;
            self.sent = true;
            return target.click(at, count, self.blind);
        }
        self.front()?;
        let _aside = Aside::from(&[at]);
        self.uncovered(at, !checked)?;
        show::point(self.pid, at, true);
        self.go(at)?;
        sleep(ms(12));
        for n in 1..=count {
            self.front()?;
            self.sent = true;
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
            return Err("Hover needs the real pointer and the window in front. Send \"front\": true to ask the user for that.".into());
        }
        self.front()?;
        let _aside = Aside::from(&[at]);
        self.uncovered(at, false)?;
        show::point(self.pid, at, false);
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
        let _aside = Aside::from(path);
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
            self.reachable(Input::Click)?;
            let page = ax::is_page(self.pid, path[0].0, path[0].1);
            if page && path.len() > 2 {
                return Err(STROKE.into());
            }
            self.pointed = true;
            self.sent = true;
            show::path(&fine);
            let dropped = target.drag(&fine, receiver, || self.check())?;
            self.jumped |= page && !dropped;
            return Ok(());
        }
        self.front()?;
        let last = path.len() - 1;
        for (i, at) in path.iter().enumerate() {
            let owner = if i == last { receiver } else { self.pid };
            self.owned(*at, owner)?;
        }
        show::path(path);
        self.go(path[0])?;
        sleep(ms(15));
        self.front()?;
        self.sent = true;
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
                self.borrowed = self.borrowed.map(|[home, _]| [home, last]);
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

    /// Chooses an item of the menu bar. No menu opens, so this works behind the
    /// user's window too.
    fn menu(&mut self, path: &[String]) -> Result<(), String> {
        let behind = self.behind()?;
        match &behind {
            None => self.front().map(|_| ())?,
            // The menu bar belongs to the window the user is in.
            Some(_) => self.not_shared()?,
        }
        let _cover = behind.as_ref().map(|_| Cover::over(self.pid));
        let mut item = ax::menu_item(self.pid, path)?;
        let mut _active = None;
        if let Some(target) = behind.filter(|_| !item.enabled) {
            // Many items are only available while the application is active.
            _active = Some(self.keyboard(&target)?);
            item = ax::menu_item(self.pid, path)?;
        }
        if !item.enabled {
            return Err(format!("\"{}\" is disabled.", path.join(" > ")));
        }
        match item.press() {
            Press::Unsupported => Err(format!("\"{}\" cannot be chosen.", path.join(" > "))),
            // An item that opens a dialog often answers only once it is closed.
            Press::Done | Press::Unclear(_) => Ok(()),
        }
    }

    /// Goes to a cell of the sheet, or to one of another sheet.
    fn go_to(&mut self, address: &str) -> Result<(), String> {
        self.cells(&[(address.to_string(), None)], |_| None)
    }

    /// Shows the user which control is used now.
    fn show(&self, control: &Control, press: bool) {
        if let Some(rect) = show::active().then(|| control.rect()).flatten() {
            show::point(self.pid, rect.center(), press);
        }
    }

    /// Writes into cells of LibreOffice the way a person at the keyboard does:
    /// over the box that holds the address of the cell.
    /// `place`: where a cell is, for the user to see.
    fn cells(
        &mut self,
        cells: &[(String, Option<String>)],
        place: impl Fn(&str) -> Option<Rect>,
    ) -> Result<(), String> {
        let shortcut = |combo: &str| keys::to_code(&keys::parse(combo)?);
        let (to_box, flags) = shortcut("cmd+shift+t")?;
        let (select_all, command) = shortcut("cmd+a")?;
        const RETURN: u16 = 36;
        const DELETE: u16 = 117;
        const ESCAPE: u16 = 53;
        // In front the same keys go the same way. Only the window needs no help
        // to have the keyboard. Every key is checked, as one in the wrong cell
        // replaces what it holds.
        let behind = self.behind()?;
        let _cover = behind.as_ref().map(|_| Cover::over(self.pid));
        let (target, _active) = match behind {
            Some(target) => {
                let active = self.keyboard(&target)?;
                (target, Some(active))
            }
            None => {
                self.front()?;
                (self.target()?, None)
            }
        };
        let in_front = _active.is_none();
        for (address, text) in cells {
            self.check()?;
            if in_front && self.behind()?.is_some() {
                return Err(format!("The user has gone to another window before {address}. The cells before it are filled."));
            }
            if let Some(rect) = show::active().then(|| place(address)).flatten() {
                show::point(self.pid, rect.center(), false);
            }
            let there = || ax::focused_cell(self.pid);
            let in_box = || ax::focused_text(self.pid);
            target.tap(to_box, flags)?;
            if !self.wait_for(|| in_box().is_some())? {
                return Err(format!(
                    "The box for the address of {address} did not open. Nothing was typed."
                ));
            }
            // It does not always select the old address itself.
            target.tap(select_all, command)?;
            target.characters(address, || self.check())?;
            // It may have completed the address to the name of a range.
            target.tap(DELETE, 0)?;
            if !self.wait_for(|| in_box().as_deref() == Some(address))? {
                stop::sent_escape();
                target.tap(ESCAPE, 0)?;
                return Err(format!(
                    "{address} could not be entered. Nothing was typed there."
                ));
            }
            target.tap(RETURN, 0)?;
            let cell = address.rsplit('.').next().unwrap_or(address);
            if !self.wait_for(|| there().as_deref() == Some(cell))? {
                return Err(format!(
                    "{address} could not be reached. Nothing was typed there."
                ));
            }
            if let Some(text) = text {
                if !text.is_empty() {
                    target.characters(text, || self.check())?;
                }
                // Removes what LibreOffice has added from the cells above, or
                // the content of a cell that is to be empty.
                target.tap(DELETE, 0)?;
                target.tap(RETURN, 0)?;
            }
        }
        Ok(())
    }

    /// Fills cells and checks those that are in view.
    fn fill_cells(
        &mut self,
        window: &mut Window,
        fields: &[(String, String)],
    ) -> Result<(), String> {
        if !self.office {
            return Err("Cells can only be filled in LibreOffice. Use click and type.".into());
        }
        let cells: Vec<_> = fields
            .iter()
            .map(|(name, text)| (name.to_uppercase(), Some(text.clone())))
            .collect();
        let before: HashMap<String, String> = window
            .cells
            .iter()
            .map(|c| (c.name(), c.value.clone()))
            .collect();
        self.cells(&cells, |address| {
            window.cells.iter().find(|c| c.name() == address)?.rect()
        })?;
        // Writing far to the right has scrolled the sheet. Back to the beginning
        // of the first row, so that the rows can be read and checked.
        let first = cells.iter().filter_map(|(n, _)| ax::cell_address(n)).min();
        if let Some((row, _, _)) = first {
            self.go_to(&format!("A{row}"))?;
        }
        let mut wrong = Vec::new();
        for _ in 0..8 {
            *window = ax::read_window(self.pid, READ_LIMIT)?;
            wrong = cells
                .iter()
                .filter_map(|(name, text)| {
                    let cell = window.cells.iter().find(|c| c.name() == *name)?;
                    let text = text.as_deref().unwrap_or_default();
                    // A formula, a date or a price may be shown in another way.
                    let changed = before.get(name) != Some(&cell.value);
                    let reads = same_value(&cell.value, text)
                        || (changed && !cell.value.is_empty() && !text.is_empty());
                    (!reads).then(|| format!("{name} holds \"{}\"", shorten(&cell.value)))
                })
                .collect();
            if wrong.is_empty() {
                return Ok(());
            }
            self.pause(ms(80))?;
        }
        Err(format!("Some cells were not filled: {}.", wrong.join(", ")))
    }

    /// Replaces what a field holds, then reads it back.
    /// Fills the field behind a recognized caption.
    fn fill_seen(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        self.expect(window, name)?;
        let caption = locate_seen(window, name)?;
        let value = beside(window, caption);
        let (x, y) = caption.center();
        let at = match &value {
            Some((_, rect)) => rect.center(),
            None => (x + caption.w / 2.0 + 40.0, y),
        };
        self.click(at, 1, false)?;
        self.key("cmd+a")?;
        if text.is_empty() {
            self.key("backspace")?;
        } else {
            self.write(text)?;
        }
        *window = settled(self.pid)?;
        // Recognition may misread a letter, so only an old value is a failure.
        let before = value.map(|(t, _)| t).unwrap_or_default();
        let now = beside(window, caption).map(|(t, _)| t).unwrap_or_default();
        if now == before && !same_value(&now, text) {
            return Err(format!("\"{name}\" still shows \"{}\".", shorten(&now)));
        }
        Ok(())
    }

    /// Puts a text into a field without any key press.
    fn set(&self, field: &Control, text: &str) -> Result<bool, String> {
        field.set_value(text);
        // A page that nobody can see reports its changes late.
        for _ in 0..8 {
            // Any request makes it report what has changed before.
            field.reveal();
            if self.wait_for(|| field.read_value().unwrap_or_default().trim() == text.trim())? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn fill(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        if self.behind()?.is_none() {
            self.front()?;
        }
        if window.seen {
            return self.fill_seen(window, name, text);
        }
        self.expect(window, name)?;
        // The caption of a field may be drawn before the field.
        let until = Instant::now() + ms(700);
        while matches!(pick(&window.controls, name), Err(e) if is_missing(&e))
            && Instant::now() < until
        {
            self.pause(ms(40))?;
            *window = ax::read_window(self.pid, READ_LIMIT)?;
        }
        let field = pick(&window.controls, name)?;
        if field.role == "PopUpButton" {
            return self.choose(window, name, text);
        }
        if !matches!(field.role, "TextField" | "TextArea" | "ComboBox") {
            return Err(format!("\"{name}\" is a {}, not a text field.", field.role));
        }
        let behind = self.behind()?;
        let holds = || field.read_value().unwrap_or_default();
        // A page that nobody can see loses keys, and reports a text so late that
        // it would be typed a second time.
        if behind.is_some() && window.url.is_some() && ax::is_covered(self.pid) {
            return match self.set(field, text)? {
                true => Ok(()),
                false => Err(format!("\"{name}\" holds \"{}\". Other windows cover this one completely, and its page takes no keys then.", shorten(&holds()))),
            };
        }
        if field.rect().is_none() && field.reveal() {
            self.wait_for(|| field.rect().is_some())?;
        }
        self.show(field, false);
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
                if behind.is_some() && self.set(field, text)? {
                    return Ok(());
                }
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
        if self.wait_for(|| holds().trim() == text.trim())?
            || (behind.is_some() && self.set(field, text)?)
        {
            return Ok(());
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
        self.show(button, true);
        let _glimpse = self.glimpse()?;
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

    /// A page that nobody can see takes no keys. While this is held, a bit of
    /// its window shows.
    fn glimpse(&self) -> Result<Option<ax::Glimpse>, String> {
        if self.behind()?.is_none() || !is_chromium(self.pid) || !ax::is_covered(self.pid) {
            return Ok(None);
        }
        let glimpse = ax::glimpse(self.pid);
        if glimpse.is_some() {
            self.pause(ms(250))?;
        }
        Ok(glimpse)
    }

    /// Runs a step, and learns from pointer input whether the application takes
    /// it behind other windows.
    fn act(&mut self, window: &mut Window, step: &Step) -> Result<(), String> {
        self.pointed = false;
        let Some(input) = Input::pointer(step) else {
            return self.step(window, step);
        };
        let app = bundle(self.pid);
        let known = hearing(&app, input);
        if matches!(known, Some(Hearing::Hears | Hearing::Deaf)) {
            return self.step(window, step);
        }
        let before = self.sight();
        self.step(window, step)?;
        // A window that describes nothing proves nothing.
        let Some(before) = before else {
            return Ok(());
        };
        let name = format!("{step:?}");
        let doubted = known == Some(Hearing::Doubt(name.clone()));
        if !self.pointed && !doubted {
            return Ok(());
        }
        let mut changed = self.changes(&before)?;
        if let (Step::Scroll([x, y, lines]), true, false) = (step, self.pointed, changed) {
            // It may have been at its end already. Then the other way works.
            self.step(window, &Step::Scroll([*x, *y, -lines]))?;
            changed = self.changes(&before)?;
            if changed {
                self.step(window, step)?;
            }
        }
        if let Some(new) = Hearing::learn(known.as_ref(), &name, self.pointed, changed) {
            let mut list = HEARING.lock().unwrap_or_else(|e| e.into_inner());
            list.get_or_insert_default().insert((app, input), new);
        }
        self.ignored |= self.pointed && !changed;
        // Scrolling twice does no harm, so the user is asked once. Whether to
        // repeat a click is up to the client, as it may have done something
        // that does not show.
        if self.pointed && !changed && input == Input::Wheel && known.is_none() {
            self.sent = false;
            return Err(NO_SCROLL.into());
        }
        Ok(())
    }

    /// What the window describes and where, independent of its own place.
    fn sight(&self) -> Option<Vec<String>> {
        let window = ax::read_window(self.pid, READ_LIMIT).ok()?;
        if is_blank(&window) {
            return None;
        }
        let at = |r: Option<Rect>| {
            r.map(|r| ((r.x - window.rect.x) as i64, (r.y - window.rect.y) as i64))
        };
        let controls = window.controls.iter();
        let controls = controls.map(|c| format!("{:?} {:?}", at(c.rect()), c.is_focused(self.pid)));
        let texts = window.texts.iter().map(|(_, r)| format!("{:?}", at(*r)));
        let areas = window.areas.iter();
        let areas = areas.map(|(name, r)| format!("{name} {:?}", at(*r)));
        let mut all = contents(&window);
        all.push(window.title.clone());
        all.extend(controls.chain(texts).chain(areas));
        Some(all)
    }

    /// Whether the window comes to show something else within half a second.
    fn changes(&self, before: &[String]) -> Result<bool, String> {
        for _ in 0..5 {
            self.pause(ms(100))?;
            if self.sight().is_none_or(|now| now != before) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The user has come to the window, and may have moved it. Pinta describes
    /// nothing for a moment while it comes to the front.
    fn welcome(&mut self, window: &mut Window) -> Result<(), String> {
        self.wait_for(|| {
            ax::renew_chosen(self.pid);
            ax::window_number(self.pid).is_some()
        })?;
        ax::raise_chosen(self.pid);
        self.wait_for(|| ax::has_focus(self.pid) && ax::has_keys(self.pid))?;
        let size = (self.rect.w, self.rect.h);
        let until = Instant::now() + ms(3000);
        *window = loop {
            match settled(self.pid) {
                Err(_) if Instant::now() < until => {
                    self.pause(ms(100))?;
                    ax::renew_chosen(self.pid);
                }
                result => break result?,
            }
        };
        self.rect = window.rect;
        match size == (self.rect.w, self.rect.h) {
            true => Ok(()),
            false => Err(
                "The user has come, but the window has another size now. Look at it again.".into(),
            ),
        }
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
        if window.seen {
            // A picture shows one moment. The last step may have changed it.
            *window = settled(self.pid)?;
            while locate(window, name).is_err() && Instant::now() < until {
                self.pause(ms(150))?;
                *window = settled(self.pid)?;
            }
            return Ok(());
        }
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

    /// Where it is, after scrolling there if necessary.
    fn visible(&self, window: &mut Window, name: &str) -> Result<Rect, String> {
        let mut found = locate(window, name);
        if window.seen {
            return found;
        }
        let before = found.as_ref().ok().map(|r| r.center());
        let hidden = match &found {
            Ok(_) => is_clipped(window, name),
            Err(e) => is_out_of_view(e),
        };
        if !hidden || !reveal(window, name) {
            return found;
        }
        // An open list may reach beyond what is around it. It does not move.
        let until = Instant::now() + ms(if before.is_some() { 400 } else { 1200 });
        while Instant::now() < until {
            self.pause(ms(40))?;
            *window = ax::read_window(self.pid, READ_LIMIT)?;
            found = locate(window, name);
            if found.as_ref().is_ok_and(|r| Some(r.center()) != before) {
                break;
            }
        }
        found
    }

    fn place(&self, window: &mut Window, place: &Place) -> Result<(f64, f64), String> {
        match place {
            Place::Point(p) => self.point(*p),
            Place::Name(name) => {
                self.expect(window, name)?;
                Ok(self.visible(window, name)?.center())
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

    /// In parts, so that the rest goes to the right window if the user leaves.
    fn write(&mut self, text: &str) -> Result<(), String> {
        let mut rest = text;
        while !rest.is_empty() {
            if self.behind()?.is_some() {
                return self.write_part(rest);
            }
            let end = rest.char_indices().nth(20).map_or(rest.len(), |(i, _)| i);
            match self.write_part(&rest[..end]) {
                // Found out before anything of this part was sent.
                Err(e) if e == LEFT => continue,
                result => result?,
            }
            rest = &rest[end..];
        }
        sleep(ms(25));
        Ok(())
    }

    fn write_part(&mut self, text: &str) -> Result<(), String> {
        let behind = self.behind()?;
        let _glimpse = self.glimpse()?;
        let _active = match &behind {
            Some(target) => Some(self.keyboard(target)?),
            None => self.front().map(|_| None)?,
        };
        if ax::focus_in(self.pid) == Focus::Secret {
            return Err("A password field has focus. The user types passwords.".into());
        }
        if let Some(target) = behind {
            self.sent = true;
            return target.characters(text, || self.check());
        }
        self.front()?;
        self.sent = true;
        for part in text.split_inclusive(['\n', '\t']) {
            let plain = part.trim_end_matches(['\n', '\t']);
            let enigo = self.front()?;
            if !plain.is_empty() {
                enigo.text(plain).map_err(|e| e.to_string())?;
            }
            // As characters these two are ignored by most applications.
            let key = match part.chars().last() {
                Some('\n') => Key::Return,
                Some('\t') => Key::Tab,
                _ => continue,
            };
            sleep(ms(15));
            let result = self.front()?.key(key, Direction::Click);
            result.map_err(|e| e.to_string())?;
            sleep(ms(15));
        }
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
            let _glimpse = self.glimpse()?;
            let _active = self.keyboard(&target)?;
            self.sent = true;
            return target.stroke(code, flags);
        }
        let keys = keys
            .into_iter()
            .map(keys::to_enigo)
            .collect::<Result<Vec<_>, _>>()?;
        self.front()?;
        self.sent = true;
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
            self.sent |= i > 0;
            if self.office && ax::cell_address(name).is_some() && !window.cells.is_empty() {
                self.go_to(name)?;
                continue;
            }
            self.expect(window, name)?;
            let done = format!("{i} of {} pressed.", names.len());
            // The last step may have made the page build its list anew.
            if pick(&window.controls, name).is_ok_and(|c| !c.exists()) {
                *window = ax::read_window(self.pid, READ_LIMIT)?;
                self.expect(window, name)?;
            }
            let control = match pick(&window.controls, name) {
                Ok(control) => control,
                // A displayed text, such as a row of a list.
                Err(e) if is_missing(&e) => {
                    let at = self
                        .visible(window, name)
                        .map_err(|e| format!("{e} {done}"))?
                        .center();
                    let cover = self.behind()?.map(|_| Cover::over(self.pid));
                    if cover.is_some() {
                        show::point(self.pid, at, true);
                    }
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
            // The sheets of LibreOffice confirm a press and ignore it.
            let sheet = self.office && control.role == "RadioButton" && !window.cells.is_empty();
            if sheet && self.behind()?.is_some() {
                let sheet = control.name.replace('\'', "''");
                self.go_to(&format!("$'{sheet}'.A1"))?;
                *window = settled(self.pid)?;
                continue;
            }
            self.show(control, true);
            let cover = self.behind()?.map(|_| Cover::over(self.pid));
            let pressed = control.press();
            drop(cover);
            match pressed {
                Press::Done => {}
                Press::Unsupported => {
                    let at = self
                        .visible(window, name)
                        .map_err(|e| format!("{e} {done}"))?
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
            recognize(self.pid, window, false);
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

    fn step(&mut self, window: &mut Window, step: &Step) -> Result<(), String> {
        match step {
            Step::Press(Names::One(n)) => self.press(window, std::slice::from_ref(n)),
            Step::Press(Names::Many(names)) => self.press(window, names),
            Step::Fill(Fields(fields))
                if !window.cells.is_empty()
                    && fields.iter().all(|(n, _)| ax::cell_address(n).is_some()) =>
            {
                self.fill_cells(window, fields)
            }
            Step::Fill(Fields(fields)) => fields
                .iter()
                .try_for_each(|(name, text)| self.fill(window, name, text)),
            Step::Hover(place) => self.place(window, place).and_then(|at| self.hover(at)),
            Step::Click(place) => self
                .place(window, place)
                .and_then(|at| self.click(at, 1, false)),
            Step::DoubleClick(place) => self
                .place(window, place)
                .and_then(|at| self.click(at, 2, false)),
            Step::Menu(path) => self.menu(path),
            Step::Drag(points) => points
                .iter()
                .map(|p| self.place(window, p))
                .collect::<Result<Vec<_>, _>>()
                .and_then(|path| self.drag(&path, self.pid)),
            Step::Move(step) => self.reorder(window, step),
            Step::DragTo(step) => self.drag_to(step),
            Step::TypeRing(ring) => ring.items.iter().enumerate().try_for_each(|(n, item)| {
                let angle = std::f64::consts::TAU * n as f64 / ring.items.len() as f64;
                let at = self.point([
                    ring.center[0] + ring.radius * angle.sin(),
                    ring.center[1] - ring.radius * angle.cos(),
                ])?;
                self.click(at, 1, false)?;
                self.write(item)
            }),
            Step::Type(text) => self.write(text),
            Step::Key(combo) => self.key(combo),
            Step::Scroll([x, y, lines]) => self.point([*x, *y]).and_then(|at| {
                if let Some(target) = self.behind()? {
                    self.clear(at)?;
                    self.reachable(Input::Wheel)?;
                    self.pointed = true;
                    self.sent = true;
                    return target.scroll(at, lines.round() as i32);
                }
                self.front()?;
                let _aside = Aside::from(&[at]);
                self.uncovered(at, false)?;
                show::point(self.pid, at, false);
                self.go(at)?;
                self.front()?
                    .scroll(lines.round() as i32, Axis::Vertical)
                    .map_err(|e| e.to_string())
            }),
            Step::WaitText(text) => self.wait_text(window, text),
            Step::WaitMs(n) => self.pause(ms(*n)),
        }
    }
}

pub fn run(
    pid: i32,
    steps: &[Step],
    positions: bool,
    may_front: bool,
    watched: bool,
    receivers: HashMap<String, i32>,
    ticket: u64,
) -> Result<Value, String> {
    let started = Instant::now();
    let mut window = read(pid)?;
    // The first reading may have had to wait for a page, so time another one.
    let again = Instant::now();
    let mut quick = false;
    if !window.seen {
        if let Ok(fresh) = ax::read_window(pid, READ_LIMIT) {
            window = fresh;
        }
        quick = again.elapsed() < QUICK;
    }
    let mut hands = Hands {
        pid,
        rect: window.rect,
        ticket,
        may_front,
        sent: false,
        pointed: false,
        ignored: false,
        jumped: false,
        borrowed: None,
        receivers,
        enigo: None,
        office: bundle(pid).starts_with("org.libreoffice"),
        deaf: DEAF_APPS.contains(&bundle(pid).as_str()),
        blind: window.seen,
    };
    if may_front && !steps.is_empty() {
        hands.front()?;
    } else if watched {
        // Some applications say only now that they have the focus.
        hands.wait_for(|| ax::has_focus(pid) && ax::has_keys(pid))?;
    }
    let mut guard = hands.behind()?.map(|_| Guard::start(pid));
    let before = (window.title.clone(), contents(&window));
    for (i, step) in steps.iter().enumerate() {
        // The user may have come since the last step.
        ax::renew_chosen(pid);
        // The step before may have replaced controls that keep their names.
        let passive = |s: &Step| matches!(s, Step::WaitMs(_) | Step::WaitText(_));
        let fresh = if i > 0 && !passive(step) && quick {
            ax::read_window(pid, READ_LIMIT).map(|w| window = w)
        } else {
            Ok(())
        };
        // The user may have left since the last step.
        if guard.is_none() && matches!(hands.behind(), Ok(Some(_))) {
            guard = Some(Guard::start(pid));
        }
        hands.sent = false;
        let mut result = fresh.and_then(|()| hands.act(&mut window, step));
        if !hands.sent && result.as_ref().is_err_and(|e| e == LEFT) {
            // Nothing has happened yet, so the step goes the other way.
            result = hands.act(&mut window, step);
        }
        if let Err(e) = &result {
            if !hands.sent && needs_front(e) && matches!(hands.behind(), Ok(Some(_))) {
                result = match watch::call_user(ticket) {
                    Ok(()) => {
                        // It must not send away the window they came to.
                        guard = None;
                        hands.welcome(&mut window)?;
                        hands.ignored = false;
                        hands.act(&mut window, step)
                    }
                    Err(why) => Err(format!("{e} {why}")),
                };
            }
        }
        // What hovering has brought up stays only as long as the pointer does.
        if !matches!(step, Step::Hover(_) | Step::WaitMs(_) | Step::WaitText(_)) {
            hands.give_back();
        }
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
        Ok(window) => {
            let mut result = report(pid, &window, positions, started);
            // Clients tend to repeat what had no effect in another way.
            let acts = |s: &Step| {
                !matches!(
                    s,
                    Step::WaitMs(_) | Step::WaitText(_) | Step::Scroll(_) | Step::Hover(_)
                )
            };
            if steps.iter().any(acts) && before == (window.title.clone(), contents(&window)) {
                result["unchanged"] = json!("The window shows the same as before these steps. If they were meant to change something here, it needs another way, for example a command in one of the menus.");
            }
            if hands.ignored {
                result["background"] = json!("A click, drag or scroll of this call ran behind the user's window and changed nothing that shows. The application may ignore that. If you are sure that it had no effect, send the same step with \"front\": true, and the user is asked to come. If it works then, Cursorious remembers it and asks by itself from then on.");
            }
            if hands.jumped {
                result["background"] = json!("The page saw where the drag of this call began and ended, but not the way between, as it ran behind the user's window. That is enough for most lists, not for drawing and some sliders. Check the result. If it is wrong, undo it and send the drag with \"front\": true.");
            }
            Ok(result)
        }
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
    #[test]
    fn learns_who_ignores_the_pointer() {
        use super::Hearing::{self, *};
        let doubt = Doubt("a".into());
        assert_eq!(Hearing::learn(None, "a", true, true), Some(Hears));
        assert_eq!(Hearing::learn(None, "a", true, false), Some(doubt.clone()));
        assert_eq!(Hearing::learn(Some(&doubt), "a", false, true), Some(Deaf));
        // Another step may only now have met something to act on.
        assert_eq!(Hearing::learn(Some(&doubt), "b", false, true), None);
        assert_eq!(Hearing::learn(Some(&doubt), "a", false, false), None);
        assert_eq!(Hearing::learn(None, "a", false, true), None);
        // Proof that it listens wins over an earlier doubt.
        assert_eq!(Hearing::learn(Some(&doubt), "b", true, true), Some(Hears));
    }

    use super::*;
    fn steps(v: Value) -> Result<Vec<Step>, String> {
        let s: Vec<Step> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        validate(&s, false).map(|_| s)
    }

    #[test]
    fn a_cell_may_show_a_number_in_another_way() {
        assert!(same_value("1246.8", "1246.80"));
        assert!(same_value("$1,246.80", "1246.8"));
        assert!(same_value("and I", "and i"));
        assert!(!same_value("", "0"));
        assert!(!same_value("12", "13"));
    }
    #[test]
    fn steps_are_parsed_strictly_and_bounded() {
        assert!(steps(json!([
            {"press":["All Clear","4"]},{"press":"Equals"},{"drag":[[1,2],[3,4]]},
            {"drag":["notes.txt","Archive"]},{"move":{"item":"A","above":"B"}},
            {"drag_to":{"from":[1,2],"app":"TextEdit","to":[3,4]}},
            {"type_ring":{"center":[10,10],"radius":5,"items":["12","1"]}},
            {"fill":{"Name":"A","Note":""}},{"hover":"Actions"},{"hover":[1,2]},
            {"key":"cmd+z"},{"scroll":[1,1,3]},{"wait_ms":10},{"type":"two\n\tlines"},
            {"menu":["File","Save"]},{"click":[1,2]},{"double_click":"notes.txt"}
        ]))
        .is_ok());
        for bad in [
            json!([]),
            json!([{"shell":"ls"}]),
            json!([{"type":"\u{1b}"}]),
            json!([{"menu":[]}]),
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
    fn fields_are_filled_in_the_order_they_were_sent() {
        let sent = steps(json!([{"fill":{"Status":"Closed","Reason":"old","Note":"x"}}])).unwrap();
        let Step::Fill(Fields(fields)) = &sent[0] else {
            panic!("not a fill step");
        };
        let names: Vec<_> = fields.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Status", "Reason", "Note"]);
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
