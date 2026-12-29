//! The steps of one call: press, draw, type and wait in one application.
use crate::{
    ax::{self, Control, Focus, Press, Rect, Window},
    chrome::{
        sites,
        window::{self, is_chrome, Aim, Asks, Filled, Input, Pressed, Spot, View, Web},
    },
    consent,
    cover::Cover,
    direct::{self, Active, Target},
    image, keys,
    mouse::{self, With},
    owners::{self, Owner},
    policy, show, stop,
};
use enigo::{Axis, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use objc2_app_kit::NSRunningApplication;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

pub const MAX_STEPS: usize = 60;
const READ_LIMIT: Duration = Duration::from_millis(1500);

/// Whether a page may be used, by its address. `None` is one that does not tell it.
/// Only Chrome has such pages, see `chrome::window`.
pub type Pages<'a> = &'a dyn Fn(Option<&str>) -> bool;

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
pub struct Fields(pub(crate) Vec<(String, String)>);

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
    /// Opens the menu of what is there.
    RightClick(Place),
    /// Chooses everything up to there in a list.
    ShiftClick(Place),
    /// Chooses it in addition.
    CmdClick(Place),
    /// A path in the menu bar.
    Menu(Vec<String>),
    Drag(Vec<Place>),
    Move(Move),
    DragTo(Handover),
    TypeRing(Ring),
    Type(String),
    Key(String),
    /// A Return that opens what the address bar holds. No client can send it: the question
    /// before the steps has left it out, so it is asked for when it comes, see
    /// `window::allow`.
    #[serde(skip)]
    Open,
    Scroll([f64; 3]),
    WaitText(String),
    WaitMs(u64),
    /// Another page. Only in a tab of Chrome.
    Go(String),
    /// Paths, for a page that has asked for files. Only in a tab of Chrome.
    Files(Vec<String>),
    /// The last step in a tab that the agent has opened itself.
    CloseTab(bool),
}
const MENU_OPEN: &str =
    "A menu is open, so no key was sent. Press its item by name, or close it with escape.";
pub const GO_NEEDS_TAB: &str =
    "\"go\", \"files\" and \"close_tab\" work only together with \"tab\".";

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
            let breaks = match allowed {
                [] => "without line breaks. Use a key step for Return.",
                ['\n'] => "with \\n as the only control character.",
                _ => "with \\n and \\t as the only control characters. \\n presses Return.",
            };
            Err(format!("Text must be 1 to {max} characters {breaks}"))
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
    for (i, step) in steps.iter().enumerate() {
        match step {
            Step::Files(paths) if paths.is_empty() || paths.len() > 10 => {
                return Err("Give 1 to 10 files per step.".into())
            }
            Step::Files(paths) => paths.iter().try_for_each(|path| {
                match path.starts_with('/') || path.starts_with("~/") {
                    true => plain(path, 1000),
                    false => {
                        Err("A file needs its whole path, such as /Users/ada/letter.pdf.".into())
                    }
                }
            })?,
            Step::CloseTab(true) if i + 1 == steps.len() => {}
            Step::CloseTab(_) => {
                return Err("{\"close_tab\":true} can only be the last step.".into())
            }
            Step::Press(Names::Many(n)) if n.is_empty() || n.len() > 60 => {
                return Err("Press 1 to 60 controls per step.".into())
            }
            Step::Press(_) | Step::WaitText(_) => {}
            Step::Hover(place)
            | Step::Click(place)
            | Step::DoubleClick(place)
            | Step::RightClick(place)
            | Step::ShiftClick(place)
            | Step::CmdClick(place) => {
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
                    .try_for_each(|t| text(t, 2000, &['\n']))?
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
            Step::Open => {}
            Step::WaitMs(n) if *n > 5000 => return Err("Wait at most 5000 ms.".into()),
            Step::WaitMs(_) => {}
            Step::Go(url) => sites::web(url).map(|_| ())?,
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

pub fn look(
    pid: i32,
    positions: bool,
    started: Instant,
    ticket: u64,
    pages: Option<Pages>,
) -> Result<Value, String> {
    let window = read(pid, pages, &Patience::new(ticket))?;
    let mut result = report(pid, &window, positions, started, pages.is_some());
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
    let found = match is_chrome(&bundle(pid)) {
        // Each is the title of a page.
        true => {
            return choose_at(
                pid,
                &windows,
                window::window_index(&titles, name)?,
                name,
                restore,
            )
        }
        false => pick_index(&names, name),
    };
    let index = found.map_err(|e| {
        if is_missing(&e) {
            format!(
                "No window is named \"{name}\". Open windows: {}. One on another desktop is not listed. To reach it, send do with \"front\": true, for which the user is asked.",
                json!(titles)
            )
        } else {
            e.replace("controls", "windows")
        }
    })?;
    choose_at(pid, &windows, index, name, restore)
}
fn choose_at(
    pid: i32,
    windows: &[(String, bool)],
    index: usize,
    name: &str,
    restore: bool,
) -> Result<ax::Chosen, String> {
    if windows[index].1 && !restore {
        return Err(format!(
            "The window \"{name}\" is minimized. Any call of do brings it back."
        ));
    }
    ax::choose(pid, index).ok_or_else(|| format!("The window \"{name}\" has just closed."))
}

/// The window as clients see it, and which others there are. `web`: it is one of
/// Chrome, and the titles of the others are those of pages.
fn report(pid: i32, window: &Window, positions: bool, started: Instant, web: bool) -> Value {
    let mut result = describe(pid, window, positions || window.seen, started);
    let windows = ax::windows(pid);
    if windows.len() > 1 {
        let mut titles = titles(&windows);
        if web {
            titles = window::titles(&titles, own_index(pid));
        }
        let list = titles.into_iter().zip(&windows);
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
    if window.unfinished {
        let is_hidden = ax::is_out_of_sight(pid) || ax::is_covered(pid);
        result["note"] = json!(match is_hidden {
            true => "This page has not described all of itself, as a PDF does not while other windows cover it or it is hidden. Ask the user to let a part of the window show, then look again.",
            false => "This page has not described all of itself yet, as a PDF does while it loads. Look again in a moment. If nothing more comes, this is all there is.",
        });
    }
    if is_silent(window, is_browser(&bundle(pid))) && is_chromium(pid) && ax::is_covered(pid) {
        result["note"] = json!("Other windows have covered this one completely since its page was loaded, and such a page describes nothing. Send do with the step {\"wait_ms\":300}, which moves it so that a bit of it shows meanwhile. If that does not help, ask the user to let a part of it show.");
    }
    result
}

/// The place of the current window among those of its application.
fn own_index(pid: i32) -> Option<usize> {
    let own = ax::window_number(pid)?;
    ax::window_numbers(pid).iter().position(|(n, _)| *n == own)
}

/// The title of a window that has opened meanwhile and may be the user's.
pub fn unclear(pid: i32) -> Option<String> {
    let title = ax::unclear(pid)?;
    if !is_chrome(&bundle(pid)) {
        return Some(title);
    }
    let mut list = ax::window_numbers(pid).into_iter();
    let index = list.position(|(n, _)| owners::unclear(pid) == Some(n));
    // It can be sent as it stands.
    Some(index.map_or(window::HIDDEN.into(), |i| {
        format!("{}#{}", window::HIDDEN, i + 1)
    }))
}

/// How look shows a control, without its state.
fn label(c: &Control) -> String {
    let name = shorten(&c.name);
    if c.role == "Button" && !name.is_empty() {
        return name;
    }
    format!("{name} [{}]", c.role).trim().to_string()
}

fn describe(pid: i32, window: &Window, positions: bool, started: Instant) -> Value {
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
        .zip(numbers(&kinds(&window.controls)))
        // The toolbars of a spreadsheet would hide the sheet.
        .filter(|(c, _)| window.cells.is_empty() || !c.tool)
        .filter(|(c, _)| {
            positions || !c.name.is_empty() || c.value.as_ref().is_some_and(|v| !v.is_empty())
        })
        .map(|(c, number)| {
            let mut label = label(c);
            if let Some(number) = number {
                label.push_str(&format!("#{number}"));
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
    if let Some((total, _)) = window
        .pdf
        .filter(|(_, is_part)| *is_part || texts.len() < window.texts.len())
    {
        result["pages_left_out"] = json!(format!("This PDF has {total} pages, and only a part of them is told here, from the one in view on. To read on, fill the field for the page number in its bar and press Return. Chrome describes the pages of a PDF one after the other, so for a far one look again after a while."));
    }
    if window.rows_left_out > 0 {
        result["rows_left_out"] = json!(window.rows_left_out);
    }
    if window.cut {
        result["cut"] = json!("This window holds more than could be read in time, so something is missing here. Search or scroll in it, or make it show less.");
    }
    if let Some(url) = &window.url {
        result["url"] = json!(clean(url, 2000));
    }
    if !window.cells.is_empty() {
        let sheets = sheet_names(window);
        if sheets.len() > 1 {
            result["sheets"] = json!(sheets);
            if !workbook_read(pid, window, false) {
                result["sheets_note"] = json!("Only the sheet in view is read here. The next call of do in this workbook also returns the other sheets, which often hold its rules.");
            }
        }
        result["cells"] = json!(rows(window));
    }
    if !window.frames.is_empty() {
        let mut sites = window.frames.clone();
        sites.sort();
        sites.dedup();
        result["frames_not_read"] = json!(sites);
    }
    if window.asks {
        result["question"] = json!(format!(
            "{} It is not read. Steps other than wait_ms and wait_text are refused until then.",
            window::QUESTION
        ));
    }
    if window.new_tab {
        result["new_tab"] = json!(window::NEW_TAB);
    }
    if window.seen {
        result["note"] = json!("This application describes nothing, so the texts were recognized in a picture: [text, x, y]. Press, click and double_click take these texts as names, and fill takes the caption in front of a field.");
    }
    result
}

/// Windows that steps opened: (step, number, title, step that closed it).
#[derive(Default)]
struct Flashes(Vec<(usize, u32, String, Option<usize>)>);
impl Flashes {
    fn after(&mut self, step: usize, at_start: &[u32], now: &[(u32, String)]) {
        for (number, title) in now {
            if !at_start.contains(number) && self.0.iter().all(|f| f.1 != *number) {
                self.0.push((step, *number, title.clone(), None));
            }
        }
        for flash in self.0.iter_mut().filter(|f| f.3.is_none()) {
            if now.iter().all(|(n, _)| *n != flash.1) {
                flash.3 = Some(step);
            }
        }
    }

    fn closed_again(&self) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|(opened, _, title, closed)| {
                let title = match title.trim() {
                    "" => UNTITLED.to_string(),
                    title => shorten(title),
                };
                closed.map(|closed| {
                    let went = match closed - opened {
                        0 => "It closed in the same step.".to_string(),
                        1 => format!("Step {} went to it and it closed.", closed + 1),
                        _ => format!("Steps {} to {} went to it and it closed.", opened + 2, closed + 1),
                    };
                    format!("Step {} opened the window \"{title}\". {went} Send the step that opens it alone to see it.", opened + 1)
                })
            })
            .collect()
    }
}

/// The sheets of a LibreOffice workbook, in order.
fn sheet_names(window: &Window) -> Vec<&str> {
    // The only radio buttons outside the toolbars are the sheets.
    let sheets = window.controls.iter().filter(|c| c.role == "RadioButton");
    sheets.filter(|c| !c.tool).map(|c| &*c.name).collect()
}

/// Which of `count` sheets is in view, from the status bar ("Sheet 1 of 2" in
/// any language). The tabs do not tell it.
fn sheet_in_view<'a>(texts: impl Iterator<Item = &'a str>, count: usize) -> Option<usize> {
    texts
        .filter_map(|text| {
            let numbers: Vec<usize> = text
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            match numbers[..] {
                [n, of] if of == count && (1..=count).contains(&n) => Some(n - 1),
                _ => None,
            }
        })
        .next()
}

fn in_view(window: &Window, i: usize, count: usize) -> bool {
    sheet_in_view(window.texts.iter().map(|(t, _)| t.as_str()), count) == Some(i)
}

/// Whether the other sheets of this workbook have been read since it was
/// opened. `mark`: they are being read now.
fn workbook_read(pid: i32, window: &Window, mark: bool) -> bool {
    static READ: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    let read = read.get_or_insert_with(HashSet::new);
    // The same file in a new start of the application is new to the client.
    let name = format!("{pid} {}", window.title.trim_start_matches('*').trim());
    match mark {
        true => !read.insert(name),
        false => read.contains(&name),
    }
}

/// More filled rows than this, and a sheet is only named.
const SMALL_SHEET: usize = 40;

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
pub(crate) fn hide_secrets(text: &str) -> String {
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
pub(crate) fn shorten(text: &str) -> String {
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

/// A text of a page as part of a question. It cannot end the quotation marks
/// around it, begin a line, turn the direction of the writing or cover others.
pub(crate) fn quoted(text: &str, max: usize) -> String {
    let mut marks = 0;
    let plain = text.chars().filter_map(|c| {
        marks = if is_mark(c) { marks + 1 } else { 0 };
        match c {
            c if is_invisible(c) || marks > 2 => None,
            '"' | '«' | '»' | '\u{201c}'..='\u{201f}' | '\u{2033}' | '\u{ff02}' => Some('\''),
            '\u{275d}' | '\u{275e}' | '\u{301d}'..='\u{301f}' => Some('\''),
            'ʺ' | '˝' | '״' | '〃' | '❠' | 'ˮ' => Some('\''),
            c if c.is_control() || c.is_whitespace() => Some(' '),
            c => Some(c),
        }
    });
    let plain: String = plain.collect();
    clean(plain.trim(), max)
}
/// Letters and signs of which nothing is to be seen. Control characters are
/// not among them.
pub(crate) fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}
/// Accents and the like, which are written over or under the letter before.
pub(crate) fn is_accent(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}
/// The same in Hebrew, Arabic and Thai, where they pile up as well.
fn is_mark(c: char) -> bool {
    is_accent(c)
        || matches!(c,
            '\u{591}'..='\u{5bd}' | '\u{5bf}'..='\u{5c7}' | '\u{610}'..='\u{61a}'
            | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{e31}' | '\u{e34}'..='\u{e3a}'
            | '\u{e47}'..='\u{e4e}')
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
    is_browser(&bundle(pid)) || has_framework(pid, "Electron Framework.framework")
}

/// Whether the application brings this framework with it.
fn has_framework(pid: i32, name: &str) -> bool {
    let find = || {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        let path = app.bundleURL()?.path()?.to_string();
        let frameworks = std::path::Path::new(&path).join("Contents/Frameworks");
        Some(frameworks.join(name).exists())
    };
    find() == Some(true)
}

/// The page in the window has not described itself.
fn is_silent(window: &Window, browser: bool) -> bool {
    match browser {
        true => window.url.is_none() && !window.new_tab,
        false => window.controls.iter().all(|c| c.name.is_empty()),
    }
}

/// The pages of a window of Chrome, before the user is asked about them. So a window
/// that is not to be seen stays like that.
pub fn view(pid: i32) -> Result<View, String> {
    let is_silent =
        |v: &View| !v.asks && (v.pages.is_empty() || v.pages.iter().any(Option::is_none));
    let mut view = ax::page_view(pid);
    if !is_silent(&view) {
        return Ok(view);
    }
    ax::ask_for_page(pid, true);
    let is_away = ax::is_out_of_sight(pid);
    let glimpse = (!is_away && ax::is_covered(pid)).then(|| ax::glimpse(pid, false));
    let until = Instant::now() + ms(2500);
    while is_silent(&view) && Instant::now() < until {
        sleep(ms(60));
        view = ax::page_view(pid);
    }
    drop(glimpse);
    match is_away && is_silent(&view) {
        true => Err(window::OUT_OF_SIGHT.into()),
        false => Ok(view),
    }
}

/// A picture of the window. In Chrome it shows nothing but the pages, see
/// `window::picture`.
pub fn picture(
    pid: i32,
    ticket: u64,
    pages: Option<Pages>,
    want: image::Want,
) -> Result<image::Picture, String> {
    let Some(pages) = pages else {
        return image::take(pid, ticket, None, want);
    };
    ax::wait_for_rest(pid);
    let number = ax::window_number(pid);
    let sight = || {
        check(ticket)?;
        // The user may have gone to another window, and `at` only knows this one.
        if ax::window_number(pid) != number {
            return Err(window::CHANGED.to_string());
        }
        let window = ax::window_rect(pid).ok_or_else(|| ax::no_window(pid))?;
        let areas = ax::page_areas(pid, pages, true)?;
        let view = ax::page_view(pid);
        let is_fine = |a: Option<&str>| pages(a) || window::is_new_tab(a);
        if view.pages.iter().any(|a| !is_fine(a.as_deref())) {
            return Err(window::CHANGED.to_string());
        }
        window::Sight::of(&areas, view.asks, window)
    };
    let at = |(x, y)| ax::element_at(pid, number, x, y);
    let take = |shown: &[Rect]| image::take(pid, ticket, Some(shown), want);
    window::picture(pages, &at, sight, take)
}

/// Reads the window. Web content describes itself only some time after the
/// first question, so the first reading of an application may take longer.
fn read(pid: i32, pages: Option<Pages>, patience: &Patience) -> Result<Window, String> {
    if pages.is_some() {
        ax::wait_for_rest(pid);
    }
    let mut window = ax::read_window(pid, READ_LIMIT, pages)?;
    if pages.is_some() {
        // `view` has already made it describe itself, but a PDF comes in parts.
        window = finished(pid, pages, window, patience)?;
        if refresh(pid, &window) {
            window = ax::read_window(pid, READ_LIMIT, pages)?;
        }
        return Ok(window);
    }
    let first = first_visit(pid);
    let browser = is_browser(&bundle(pid));
    let silent = |w: &Window| is_silent(w, browser);
    if silent(&window) && is_chromium(pid) && ax::is_covered(pid) {
        ax::ask_for_page(pid, browser);
        let until = Instant::now() + ms(2500);
        let glimpse = ax::glimpse(pid, false);
        while glimpse.is_some() && silent(&window) && Instant::now() < until {
            sleep(ms(60));
            window = ax::read_window(pid, READ_LIMIT, None)?;
        }
        drop(glimpse);
    } else if first && silent(&window) {
        ax::ask_for_page(pid, browser);
        for _ in 0..8 {
            sleep(ms(250));
            window = ax::read_window(pid, READ_LIMIT, None)?;
            if !silent(&window) {
                break;
            }
        }
    }
    if refresh(pid, &window) {
        window = ax::read_window(pid, READ_LIMIT, None)?;
    }
    recognize(pid, &mut window, false);
    Ok(window)
}

/// How much longer one call waits for PDFs. One that wants a password never shows a sheet,
/// so this is for the whole call.
struct Patience {
    ticket: u64,
    left: Cell<Duration>,
}
impl Patience {
    /// Measured: a small PDF takes 0.2 s.
    const MOST: Duration = Duration::from_millis(1500);
    fn new(ticket: u64) -> Self {
        Patience {
            ticket,
            left: Cell::new(Self::MOST),
        }
    }
    /// Runs a round again and again until it is done, the time is used up or the user has
    /// stopped.
    fn wait(&self, mut round: impl FnMut() -> Result<bool, String>) -> Result<(), String> {
        let (started, left) = (Instant::now(), self.left.get());
        let result = loop {
            if let Err(why) = check(self.ticket) {
                break Err(why);
            }
            if started.elapsed() >= left {
                break Ok(());
            }
            match round() {
                Ok(false) => {}
                Ok(true) => break Ok(()),
                Err(why) => break Err(why),
            }
        };
        self.left.set(left.saturating_sub(started.elapsed()));
        result
    }
}

/// Waits for the rest of a PDF. While other windows cover it nothing more would come, so
/// then a bit of it shows meanwhile.
fn finished(
    pid: i32,
    pages: Option<Pages>,
    mut window: Window,
    patience: &Patience,
) -> Result<Window, String> {
    if !window.unfinished || patience.left.get().is_zero() || ax::is_out_of_sight(pid) {
        return Ok(window);
    }
    check(patience.ticket)?;
    let glimpse = ax::is_covered(pid).then(|| ax::glimpse(pid, false));
    if !matches!(glimpse, Some(None)) {
        patience.wait(|| {
            sleep(ms(60));
            window = ax::read_window(pid, READ_LIMIT, pages)?;
            Ok(!window.unfinished)
        })?;
    }
    if glimpse.is_none() {
        return Ok(window);
    }
    drop(glimpse);
    // The places in it are those of where it stood meanwhile. It was also moved when no
    // place was found.
    ax::wait_for_rest(pid);
    ax::read_window(pid, READ_LIMIT, pages)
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
fn settled(pid: i32, pages: Option<Pages>, patience: &Patience) -> Result<Window, String> {
    let same = |a: &Window, b: &Window| {
        a.title == b.title
            && a.texts == b.texts
            && a.controls.len() == b.controls.len()
            && a.controls
                .iter()
                .zip(&b.controls)
                .all(|(a, b)| a.name == b.name && a.value == b.value && a.enabled == b.enabled)
    };
    let mut started = Instant::now();
    let mut last = ax::read_window(pid, READ_LIMIT, pages)?;
    if last.unfinished {
        last = finished(pid, pages, last, patience)?;
        started = Instant::now();
    }
    // Nothing is recognized in Chrome, as a picture does not tell whose text it is.
    if is_blank(&last) && pages.is_none() {
        sleep(ms(100));
        last = ax::read_window(pid, READ_LIMIT, pages)?;
        recognize(pid, &mut last, true);
        return Ok(last);
    }
    if started.elapsed() > QUICK {
        return Ok(last);
    }
    sleep(ms(120));
    refresh(pid, &last);
    while started.elapsed() < ms(800) {
        let next = ax::read_window(pid, READ_LIMIT, pages)?;
        let done = same(&last, &next);
        last = next;
        if done {
            break;
        }
        sleep(ms(60));
    }
    // It may have been opened by these steps and come only now.
    finished(pid, pages, last, patience)
}

/// True once per process.
fn first_visit(pid: i32) -> bool {
    static SEEN: Mutex<Option<HashSet<i32>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.get_or_insert_with(HashSet::new).insert(pid)
}

/// The numbers that `look` puts behind controls without a name, by name and role. Where
/// there is only one with a role it needs none.
fn numbers(kinds: &[(&str, &str)]) -> Vec<Option<usize>> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut all = vec![None; kinds.len()];
    for (i, (_, role)) in kinds.iter().enumerate().filter(|(_, k)| k.0.is_empty()) {
        let n = seen.entry(role).or_default();
        *n += 1;
        all[i] = Some(*n);
    }
    for (number, (_, role)) in all.iter_mut().zip(kinds) {
        number.take_if(|_| seen.get(role) == Some(&1));
    }
    all
}

/// The control without a name that is meant with `[TextField]` or `[TextField]#2`, also
/// with the state behind it that `look` shows. `None` if the query is no such thing.
fn unnamed(kinds: &[(&str, &str)], query: &str) -> Option<Result<usize, String>> {
    let query = query.split(" = \"").next().unwrap_or(query).trim();
    let query = query.trim_end_matches(" (disabled)");
    let (role, rest) = query.strip_prefix('[')?.split_once(']')?;
    let is_role = !role.is_empty() && role.chars().all(char::is_alphanumeric);
    if !is_role || !(rest.is_empty() || rest.starts_with('#')) {
        return None;
    }
    let labels = kinds.iter().map(|(name, role)| match name.is_empty() {
        true => format!("[{role}]"),
        false => String::new(),
    });
    let labels: Vec<String> = labels.collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    Some(pick_index(&labels, query))
}
fn kinds(controls: &[Control]) -> Vec<(&str, &str)> {
    let kinds = controls.iter().map(|c| (c.name.as_str(), c.role));
    kinds.collect()
}

/// Whether pressing a control by its role would get around the question that a text in it
/// calls for. A pop-up button only opens, and what a field holds is no command.
fn hides_risk(role: &str, name: &str, texts: impl FnOnce() -> Vec<String>) -> bool {
    const HARMLESS: [&str; 5] = [
        "PopUpButton",
        "MenuButton",
        "ComboBox",
        "TextField",
        "TextArea",
    ];
    let has_none = name.is_empty() && !HARMLESS.contains(&role);
    has_none && texts().iter().any(|t| policy::is_risky_name(t))
}
/// Before a control is pressed or clicked. The text is not told, as it may be private.
fn no_hidden_risk(window: &Window, name: &str) -> Result<(), String> {
    let Ok(control) = pick(&window.controls, name) else {
        return Ok(());
    };
    if hides_risk(control.role, &control.name, || control.texts_inside()) && !consent::allow_all() {
        return Err(format!("\"{name}\" has no name, but a text in it that needs the approval of the user, so it was not pressed. Press it by that text, which asks them."));
    }
    Ok(())
}

/// Exact name, ignoring case. `Name#2` picks the second of several.
fn pick<'a>(controls: &'a [Control], query: &str) -> Result<&'a Control, String> {
    let names: Vec<&str> = controls.iter().map(|c| c.name.as_str()).collect();
    let error = match pick_index(&names, query) {
        Ok(i) => return Ok(&controls[i]),
        Err(e) => e,
    };
    if let Some(found) = unnamed(&kinds(controls), query).filter(|_| is_missing(&error)) {
        return found.map(|i| &controls[i]);
    }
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
pub(crate) fn is_missing(error: &str) -> bool {
    error.starts_with("No control")
}

/// What a name stands for in a window.
enum Named<'a> {
    Control(&'a Control),
    /// By its place in the list.
    Text(usize),
    Area(usize),
}

/// Which is meant, counted through the files of a list and then the texts. `None` if no
/// file has this name. The path of a chosen file ends with its name, which is no other
/// thing, but a folder may also be at the side.
fn file_or_text(
    files: &[&str],
    texts: &[&str],
    in_path: impl Fn(usize) -> bool,
    name: &str,
) -> Option<Result<Result<usize, usize>, String>> {
    let (wanted, plain) = (name.trim().to_lowercase(), |t: &str| {
        t.trim().to_lowercase()
    });
    let is_meant = |t: &str| {
        let rest = wanted.strip_prefix(&plain(t));
        let is_number = |r: &str| {
            r.strip_prefix('#')
                .is_some_and(|n| n.parse::<u32>().is_ok())
        };
        !t.trim().is_empty() && rest.is_some_and(|r| r.is_empty() || is_number(r))
    };
    if !files.iter().any(|f| is_meant(f)) {
        return None;
    }
    let others = (0..texts.len()).filter(|i| is_meant(texts[*i]) && !in_path(*i));
    let all: Vec<_> = (0..files.len()).map(Ok).chain(others.map(Err)).collect();
    let names: Vec<&str> = all
        .iter()
        .map(|i| i.map_or_else(|t| texts[t], |f| files[f]))
        .collect();
    let found = pick_index(&names, name).map(|i| all[i]);
    Some(found.map_err(|e| match is_missing(&e) {
        true => e,
        false => format!("{e} Those in the list of files come first."),
    }))
}

/// What has this name: a control, a file in a list, a displayed text, an area, or an
/// unnamed control that shows the name.
fn find<'a>(window: &'a Window, name: &str) -> Result<Named<'a>, String> {
    let meant = window.meant.as_deref().filter(|m| m.name == name);
    if let Some(meant) = meant.filter(|m| m.is_still()) {
        return Ok(Named::Control(&meant.control));
    }
    let error = match pick(&window.controls, name) {
        Ok(control) => return Ok(Named::Control(control)),
        Err(e) if !is_missing(&e) => return Err(e),
        Err(e) => e,
    };
    let unnamed = window.controls.iter().filter(|c| c.name.is_empty());
    let (files, unnamed): (Vec<&Control>, Vec<&Control>) = unnamed.partition(|c| c.is_file);
    fn shown<'b>(list: &[&'b Control]) -> Vec<&'b str> {
        let values = list.iter().map(|c| c.value.as_deref().unwrap_or_default());
        values.collect()
    }
    fn names(list: &[(String, Option<Rect>)]) -> Vec<&str> {
        list.iter().map(|(n, _)| n.as_str()).collect()
    }
    let texts = names(&window.texts);
    if let Some(found) = file_or_text(&shown(&files), &texts, |i| window.is_in_path(i), name) {
        return found.map(|i| i.map_or_else(Named::Text, |f| Named::Control(files[f])));
    }
    let found = pick_index(&texts, name).map(Named::Text);
    let or = |found: Result<_, String>, next: &dyn Fn() -> Result<_, String>| match found {
        Err(e) if is_missing(&e) => next(),
        other => other,
    };
    let area = || pick_index(&names(&window.areas), name).map(Named::Area);
    let value = || pick_index(&shown(&unnamed), name).map(|i| Named::Control(unnamed[i]));
    or(or(found, &area), &value).map_err(|other| match is_missing(&other) {
        true => error,
        false => other,
    })
}

/// Where something with this name is.
fn locate(window: &Window, name: &str) -> Result<Rect, String> {
    if window.seen {
        return locate_seen(window, name);
    }
    if let Some(cell) = window.cells.iter().find(|c| c.name() == name) {
        return cell.rect().ok_or(format!("\"{name}\" has no position."));
    }
    let found = match find(window, name)? {
        Named::Control(control) => control.rect(),
        Named::Text(i) => window.texts[i].1,
        Named::Area(i) => window.areas[i].1,
    };
    let rect = found.ok_or_else(|| format!("\"{name}\" has no position."))?;
    let ((x, y), w) = (rect.center(), window.rect);
    if x < w.x || y < w.y || x >= w.x + w.w || y >= w.y + w.h {
        return Err(format!("\"{name}\" is scrolled out of view."));
    }
    Ok(rect)
}

fn center_of(control: &Control, name: &str) -> Result<(f64, f64), String> {
    let rect = control.rect();
    let rect = rect.ok_or_else(|| format!("\"{name}\" has no position."))?;
    Ok(rect.center())
}

/// Whether it is there, but scrolled out of view.
fn is_out_of_view(error: &str) -> bool {
    error.ends_with("has no position.") || error.ends_with("is scrolled out of view.")
}

/// Asks the application to scroll to a control or a text.
fn reveal(window: &Window, name: &str) -> bool {
    match find(window, name) {
        Ok(Named::Control(control)) => control.reveal(),
        Ok(Named::Text(i)) => window.reveal_text(i),
        _ => false,
    }
}

fn is_clipped(window: &Window, name: &str) -> bool {
    match find(window, name) {
        Ok(Named::Control(control)) => control.is_clipped(),
        Ok(Named::Text(i)) => window.is_text_clipped(i),
        _ => false,
    }
}

/// A text that is waited for. A link is told only by its name, which is a displayed text.
/// Any other control counts once it has come, as a button Done may have been there all along.
pub(crate) struct Awaited {
    wanted: String,
    /// Those that were there before the step that may bring it.
    earlier: HashSet<String>,
    /// The control that has it in its name, but was there before.
    other: Option<String>,
}
/// Controls by role and name, to know them again.
pub(crate) fn labels<'a>(controls: impl Iterator<Item = (&'a str, &'a str)>) -> HashSet<String> {
    controls.map(label_of).collect()
}
fn label_of((role, name): (&str, &str)) -> String {
    format!("{name} [{role}]")
}
impl Awaited {
    pub fn new(text: &str, earlier: HashSet<String>) -> Self {
        Awaited {
            wanted: text.to_lowercase(),
            earlier,
            other: None,
        }
    }
    /// `controls`: role and name.
    pub fn is_in<'a>(
        &mut self,
        mut texts: impl Iterator<Item = &'a str>,
        controls: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> bool {
        let has_it = |text: &str| text.to_lowercase().contains(&self.wanted);
        if texts.any(has_it) {
            return true;
        }
        let with_it: Vec<_> = controls.filter(|(_, name)| has_it(name)).collect();
        let is_new = |c: &(&str, &str)| c.0 == "Link" || !self.earlier.contains(&label_of(*c));
        let found = with_it.iter().any(is_new);
        self.other = with_it.first().map(|c| label_of(*c));
        found
    }
    pub fn missed(&self, text: &str) -> String {
        let other = self.other.as_ref().map(|c| {
            format!(
                " A control that was there before has it in its name: {}.",
                shorten(c)
            )
        });
        format!(
            "\"{text}\" did not appear within 5 seconds.{}",
            other.unwrap_or_default()
        )
    }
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

pub(crate) fn pick_index(names: &[&str], query: &str) -> Result<usize, String> {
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

/// The name of a field to fill in. Buttons beside it often have the same one, as Replace
/// in the bar for finding, and only the field can be meant then.
pub(crate) fn field_named(controls: &[(&str, &str)], query: &str) -> String {
    const FILLED: [&str; 4] = ["TextField", "TextArea", "ComboBox", "PopUpButton"];
    let wanted = query.trim().to_lowercase();
    let same = controls
        .iter()
        .filter(|(_, name)| !wanted.is_empty() && name.trim().to_lowercase() == wanted);
    let mut fields = same
        .enumerate()
        .filter(|(_, (role, _))| FILLED.contains(role));
    match (fields.next(), fields.next()) {
        (Some((i, _)), None) => format!("{query}#{}", i + 1),
        _ => query.to_string(),
    }
}
pub(crate) fn one_line(name: &str) -> String {
    format!("\"{name}\" takes one line, so nothing was filled in. Send the text without \\n.")
}

/// Whether a cell shows what was typed. 1246.80 becomes 1246.8.
fn same_value(shown: &str, typed: &str) -> bool {
    let (shown, typed) = (shown.trim(), typed.trim());
    let number = |t: &str| t.replace(['$', '€', '₺', ','], "").parse::<f64>().ok();
    // LibreOffice corrects some capital letters.
    shown.to_lowercase() == typed.to_lowercase()
        || number(shown).is_some_and(|n| number(typed) == Some(n))
}

/// The point of a click that names none.
fn point_of(step: &Step) -> Option<[f64; 2]> {
    match step {
        Step::Click(Place::Point(p))
        | Step::DoubleClick(Place::Point(p))
        | Step::RightClick(Place::Point(p))
        | Step::ShiftClick(Place::Point(p))
        | Step::CmdClick(Place::Point(p)) => Some(*p),
        _ => None,
    }
}

/// Whether the texts on the line of a point are no longer where the picture
/// showed them. Rows that move after an entry would take the click elsewhere.
/// Text that has only been added does not count, nor the text under the point
/// itself, which an earlier click there may have changed.
fn has_moved(pid: i32, pictured: &[(String, Option<Rect>)], at: (f64, f64)) -> bool {
    let near = |r: &Rect| {
        let (x, y) = r.center();
        let under = (r.x - 2.0..=r.x + r.w + 2.0).contains(&at.0)
            && (r.y - 2.0..=r.y + r.h + 2.0).contains(&at.1);
        (y - at.1).abs() <= 9.0 && (x - at.0).abs() <= 200.0 && !under
    };
    let plain = |t: &str| -> String {
        t.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let before: Vec<(String, Rect)> = pictured
        .iter()
        .filter_map(|(t, r)| r.filter(near).map(|r| (plain(t), r)))
        .filter(|(t, _)| !t.is_empty())
        .collect();
    if before.is_empty() {
        return false;
    }
    let Ok(now) = image::read(pid, true) else {
        return false;
    };
    let kept = before
        .iter()
        .filter(|(t, r)| {
            now.iter().any(|(n, q)| {
                let n = plain(n);
                let same = n == *t
                    || (n.len().min(t.len()) >= 3
                        && (n.starts_with(t.as_str()) || t.starts_with(n.as_str())));
                let (a, b) = (r.center(), q.center());
                same && (a.0 - b.0).abs() <= 8.0 && (a.1 - b.1).abs() <= 6.0
            })
        })
        .count();
    // Recognition may read one word differently each time.
    (kept as f64) < before.len() as f64 * 0.67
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

type Texts = Vec<(String, Option<Rect>)>;
struct Hands<'a> {
    pid: i32,
    /// Only for Chrome: what the user has allowed there.
    web: Option<Rc<Web<'a>>>,
    /// Where the window of `number` is, from which points are measured.
    rect: Rect,
    number: Option<u32>,
    /// The texts of the picture that the client has seen, and where the window was then.
    pictured: Option<(Rect, Texts)>,
    /// What a name in this step was found to stand for in a long list.
    meant: RefCell<Option<Rc<ax::Meant>>>,
    /// The controls before the last step that may have changed them, see `Awaited`.
    earlier: HashSet<String>,
    /// The stop counter this call started with.
    ticket: u64,
    patience: &'a Patience,
    /// The window is in front and the screen reserved, so the real pointer and
    /// keyboard are used. Otherwise all input goes right to the window, wherever
    /// it is, and nothing of the user moves.
    real: &'a Cell<bool>,
    /// Asks for that when a step needs it.
    front: Front<'a>,
    /// Real input of the current step has been sent.
    sent: bool,
    /// Approved applications that something may be dropped on.
    receivers: HashMap<String, i32>,
    enigo: Option<Enigo>,
    /// LibreOffice: every cell can be reached with keys.
    office: bool,
    /// The window describes nothing. Such applications often use GTK.
    blind: bool,
    /// Held to the end, so that the answer shows what the steps have changed.
    glimpse: Option<ax::Glimpse>,
    /// It has ended early, as the user came to look.
    was_home: bool,
}

/// The keyboard of a window behind others, for as long as this lives.
struct Held {
    _active: Option<Active>,
    _cover: Option<Cover>,
}
/// That a step may be done now. None can be done without it.
struct Begun(());

/// Whether a click that is sent to the window arrives where it should. Some
/// applications, LibreOffice among them, ignore the place it names and take the
/// one where the real pointer is. A click would then hit whatever is there, so
/// only those count that are known to do it right.
fn takes_direct(pid: i32) -> bool {
    const TRIED: &[&str] = &["com.ximian.pinta", "com.microsoft.word"];
    let app = bundle(pid);
    app.starts_with("com.apple.")
        || TRIED.contains(&app.as_str())
        || is_chromium(pid)
        || has_framework(pid, "QtCore.framework")
}

/// Why a step does not work behind other windows. The question to the user names it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Need {
    Hover,
    Drag,
    /// A menu opens only in front, and takes the keyboard.
    Menu,
    /// It is not known whether the application takes a click or scrolling at the right
    /// place, or another of its windows lies above that point.
    Point,
    /// Keys do not reach a window for files.
    Keys,
    /// The client has sent `front` itself.
    Sent,
}
/// Asks the user for the whole screen and reserves it.
pub type Front<'a> = &'a dyn Fn(Need) -> Result<(), String>;

/// No code gets the real pointer or keyboard before the user has agreed.
const NO_YES: &str =
    "This step needs the window in front, which was not asked for. Nothing was sent.";
const HALFWAY: &str = "The user went to another window of this application, which took the keyboard, so this step stopped halfway. What came before that was already entered, and a field or cell may still be open. Look again and send only the rest, once the user has left that application.";
const SHARED: &str = "The user is working in another window of this application, which would lose the keyboard, so nothing was sent. Press controls by name, or ask the user to leave that application.";

/// Only the press of a risky item asks the user.
fn needs_no_question(name: &str, item: &str) -> Result<(), String> {
    match policy::is_risky_name(item) && !consent::allow_all() {
        true => Err(format!("\"{item}\" needs the approval of the user, so it was not chosen. Send {{\"press\":[\"{name}\",\"{item}\"]}}, which asks them.")),
        false => Ok(()),
    }
}

pub fn is_unclear(title: &str) -> String {
    let title = match title.trim() {
        "" => UNTITLED.to_string(),
        title => shorten(title),
    };
    format!("The window \"{title}\" has opened while you were at work, but the user did something at the same moment that may have opened it, in this application or in another one. Nothing more was sent, as it may be theirs. If it comes from your own step, send its title as \"window\". Otherwise send the title of your window.")
}

/// What the line holds once it has followed to the new cell.
fn held_by(line: &ax::InputLine) -> String {
    let mut text = line.text();
    for _ in 0..10 {
        sleep(ms(10));
        let now = line.text();
        if now == text {
            break;
        }
        text = now;
    }
    text
}

const BACKSPACE: u16 = 51;
/// Another application has come to the front at just that moment.
const LEFT: &str =
    "Another application has taken the keyboard meanwhile. The rest of this step was not sent.";

/// Whether the call with this number may go on.
/// Comes before the reason why the second press of a double click was not sent.
const HALF: &str = "The first click was sent, the second one was not. ";

/// What an error becomes when another page has come, of which nothing is told.
fn instead(error: &str, why: &str) -> String {
    let half = if error.starts_with(HALF) { HALF } else { "" };
    format!("{half}{why}")
}

fn check(ticket: u64) -> Result<(), String> {
    stop::keep_awake();
    if stop::count() != ticket {
        return Err("Stopped by the user.".into());
    }
    Ok(())
}

impl<'a> Hands<'a> {
    fn pages(&self) -> Option<Pages<'a>> {
        self.web.as_ref().map(|web| web.pages)
    }
    fn read_window(&self) -> Result<Window, String> {
        let mut window = ax::read_window(self.pid, READ_LIMIT, self.pages())?;
        window.meant = self.meant.borrow().clone();
        Ok(window)
    }
    fn settled(&self) -> Result<Window, String> {
        settled(self.pid, self.pages(), self.patience)
    }

    // The next ones do nothing in other applications. They may wait for a page that loads,
    // and nothing goes out if the user has stopped meanwhile.

    /// The page is still one the user has allowed, and asks nothing itself.
    fn page_free(&self) -> Result<(), String> {
        let Some(web) = &self.web else {
            return Ok(());
        };
        web.free()?;
        self.check()
    }
    /// A reading may have failed only as another page is still loading.
    fn page_loads(&self) -> bool {
        let web = self.web.as_ref();
        web.is_some_and(|web| web.loads()) && ax::window_number(self.pid).is_some()
    }
    /// Whether a point may be used.
    fn page_point(&self, at: (f64, f64)) -> Result<Spot, String> {
        let Some(web) = &self.web else {
            return Ok(Spot::elsewhere(at));
        };
        let spot = web.point(at)?;
        self.check()?;
        Ok(spot)
    }
    /// Whether a point may be clicked. In a panel for files the user may have to be asked.
    fn page_click(&mut self, at: (f64, f64), count: i64) -> Result<Option<Aim>, String> {
        let Some(web) = self.web.clone() else {
            return Ok(None);
        };
        let twice = web.is_twice(count);
        let aim = web.aim(at, twice)?;
        self.check()?;
        let Some(wish) = &aim.wish else {
            return Ok(Some(aim));
        };
        (web.asks)(wish)?;
        // The question has taken the front.
        self.enigo = None;
        if self.real.get() {
            self.front()?;
        }
        self.check()?;
        web.is_still(&aim, 1)?;
        Ok(Some(aim))
    }
    /// Right before press `n` of a click.
    fn page_press(&self, aim: &Option<Aim>, n: i64) -> Result<(), String> {
        if let (Some(web), Some(aim)) = (&self.web, aim) {
            web.is_still(aim, n)?;
            self.check()?;
        }
        Ok(())
    }
    /// The same for all points of a stroke.
    fn page_path(&self, path: &[(f64, f64)], receiver: i32) -> Result<Vec<Spot>, String> {
        let Some(web) = &self.web else {
            return Ok(path.iter().copied().map(Spot::elsewhere).collect());
        };
        let spots = web.path(path, receiver == self.pid)?;
        self.check()?;
        Ok(spots)
    }
    /// Whether this text may go on into the field that has the keyboard.
    fn page_writes(&self, text: &str) -> Result<(), String> {
        let Some(web) = &self.web else {
            return Ok(());
        };
        web.writes(text)?;
        self.check()
    }
    /// Whether the next letter may go on. It was decided about the text before.
    fn page_letters(&self) -> impl Fn() -> Result<(), String> + 'a {
        let (web, ticket) = (self.web.clone(), self.ticket);
        move || match &web {
            Some(web) => {
                sleep(window::LETTER);
                web.goes_on()?;
                check(ticket)
            }
            None => Ok(()),
        }
    }
    /// How much of a text is sent at once.
    fn cut(&self, text: &str) -> usize {
        match self.web {
            Some(_) => window::cut(text),
            None => text.char_indices().nth(20).map_or(text.len(), |(i, _)| i),
        }
    }
    /// Decides about a key for what has the keyboard. If the user has to be asked, they
    /// get everything back for that: `free` lets go of it. Then the answer is what the
    /// key was for, and the keyboard has to be taken once more.
    fn page_key(
        &self,
        key: Pressed,
        free: impl FnOnce(),
    ) -> Result<Option<window::Element>, String> {
        let Some(web) = &self.web else {
            return Ok(None);
        };
        let (element, wish) = web.judge(key)?;
        self.check()?;
        let Some(wish) = wish else {
            return Ok(None);
        };
        free();
        (web.asks)(&wish)?;
        Ok(Some(element))
    }
    /// Before a control is pressed by name. The files of a panel may go to a page with it.
    /// True when the user was asked.
    fn page_button(&mut self, control: &Control) -> Result<bool, String> {
        let Some(web) = self.web.clone() else {
            return Ok(false);
        };
        let wish = || web.press(&control.element());
        let agreed = wish()?;
        if let Some(asked) = &agreed {
            (web.asks)(asked)?;
            // The question has taken the front.
            self.enigo = None;
            self.page_free()?;
            web.same(&agreed, &wish()?)?;
        }
        self.check()?;
        Ok(agreed.is_some())
    }
    fn page_still(&self, element: &window::Element) -> Result<(), String> {
        let Some(web) = &self.web else {
            return Ok(());
        };
        web.still(element)?;
        self.check()
    }
    /// After `keyboard`: whether this key may be sent there.
    fn take_for(&mut self, key: Pressed) -> Result<(), String> {
        if let Some(element) = self.page_key(key, || {})? {
            // The question has taken the front.
            self.enigo = None;
            self.keyboard()?;
            self.page_still(&element)?;
        }
        Ok(())
    }
    /// The same for a window behind others, after `hold`.
    fn hold_for(
        &self,
        target: &Target,
        held: &mut Option<Held>,
        key: Pressed,
    ) -> Result<(), String> {
        if let Some(element) = self.page_key(key, || drop(held.take()))? {
            *held = Some(self.hold(target)?);
            self.page_still(&element)?;
        }
        Ok(())
    }
    fn hold(&self, target: &Target) -> Result<Held, String> {
        let _cover = Cover::over(self.pid);
        let _active = self.hold_keys(target)?;
        Ok(Held { _active, _cover })
    }

    fn check(&self) -> Result<(), String> {
        check(self.ticket)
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

    /// The real keyboard, with the window in front. If another one comes forward,
    /// the next input is refused instead of landing there.
    fn front(&mut self) -> Result<&mut Enigo, String> {
        self.check()?;
        if !self.real.get() {
            return Err(NO_YES.into());
        }
        if self.enigo.is_none() {
            if !ax::bring_to_front(self.pid) {
                return Err("The application could not be brought to the front.".into());
            }
            if !ax::raise_chosen(self.pid) {
                return Err(ax::what_blocks(self.pid, self.web.is_none()));
            }
            self.enigo = Some(Enigo::new(&Settings::default()).map_err(|e| e.to_string())?);
        }
        if !ax::has_focus(self.pid) || !(ax::has_keys(self.pid) || ax::floats(self.pid)) {
            return Err(LEFT.into());
        }
        self.enigo.as_mut().ok_or_else(|| "No input device.".into())
    }

    /// The user is asked, and this step and all that follow use the real pointer and
    /// keyboard. Nothing may be held meanwhile, as they have to reach the question. It
    /// can stand open for long, so what the step is about has to be found again.
    fn take_front(&mut self, need: Need) -> Result<(), String> {
        (self.front)(need)?;
        self.check()?;
        // It goes back to its place.
        self.glimpse = None;
        self.was_home = false;
        ax::claim_chosen(self.pid);
        self.real.set(true);
        if let Some(web) = &self.web {
            web.behind.set(false);
        }
        self.enigo = None;
        ax::come_forward(self.pid);
        if !ax::has_focus(self.pid) {
            // Electron applications tell it only after their window was read.
            let _ = self.read_window();
        }
        // The user may have moved it, or it was moved for a glimpse.
        let place = self.number.and_then(|number| ax::place_of(number, 0));
        if let Some(place) = place {
            self.rect = place.rect;
        }
        self.front().map(drop)
    }
    /// The window as it is now, read in the same way.
    fn reread(&self, window: &Window) -> Result<Window, String> {
        match window.seen {
            true => self.settled(),
            false => self.read_window(),
        }
    }
    /// Whether a point is still on what the picture has shown there.
    fn is_still_there(&self, point: [f64; 2]) -> bool {
        self.pictured.as_ref().is_none_or(|(rect, texts)| {
            let at = (rect.x + point[0], rect.y + point[1]);
            !has_moved(self.pid, texts, at)
        })
    }
    /// The same for a step that works only there. What it is about has been found.
    fn needs_front(&mut self, window: &mut Window, need: Need) -> Result<(), String> {
        if !self.real.get() {
            self.take_front(need)?;
            *window = self.reread(window)?;
        }
        Ok(())
    }

    /// The same for keys, which would go to another window of the application
    /// when the chosen one does not take them.
    fn keyboard(&mut self) -> Result<&mut Enigo, String> {
        self.front()?;
        if !ax::has_keys(self.pid) {
            return Err("The chosen window does not have the keyboard. No key was sent. Press or click one of its controls instead.".into());
        }
        self.front()
    }

    /// The window, when input goes right to it. `None` with the real pointer.
    fn behind(&self) -> Result<Option<Target>, String> {
        self.check()?;
        match self.real.get() {
            true => Ok(None),
            false => {
                let target = self.target()?;
                self.sure()?;
                Ok(Some(target))
            }
        }
    }

    /// Nothing is sent once a window has opened that may be the user's or the
    /// agent's. Going on in the old one could be as wrong as in the new one.
    fn sure(&self) -> Result<(), String> {
        if self.real.get() {
            return Ok(());
        }
        unclear(self.pid).map_or(Ok(()), |title| Err(is_unclear(&title)))
    }

    /// The keyboard of the application is still in a window of the agent. This
    /// asks for the window only, as the focus moves within it.
    fn stays(&self) -> Result<(), String> {
        self.check()?;
        self.not_shared()?;
        let owner = ax::focused_owner(self.pid);
        self.sure()?;
        match owner {
            None | Some(Owner::Agent) => Ok(()),
            _ => Err("Another window of this application has taken the keyboard, so this step stopped halfway. Look again and send only the rest.".into()),
        }
    }

    /// An application has one keyboard for all its windows.
    fn not_shared(&self) -> Result<(), String> {
        match direct::in_front(self.pid) && !ax::has_keys(self.pid) {
            true if self.sent => Err(HALFWAY.into()),
            true => Err(SHARED.into()),
            false => Ok(()),
        }
    }

    /// Gives the window the keyboard inside its application, for as long as the
    /// returned value lives.
    fn hold_keys(&self, target: &Target) -> Result<Option<Active>, String> {
        self.not_shared()?;
        let active = target.activate(true)?;
        if self.wait_for(|| ax::has_keys(self.pid))? {
            return Ok(active);
        }
        Err(match ax::focused_title(self.pid).filter(|_| self.web.is_none()) {
            Some(title) => format!("The window {title:?} of this application has the keyboard and does not give it away. Nothing was typed. Finish or close that one first, then send these steps again."),
            None => "The chosen window did not take the keyboard. Nothing was typed. Use fill or press.".into(),
        })
    }

    /// Whether text may be sent on. The user may have gone to another window, a
    /// Return may have closed this one, and a Tab may lead to a password.
    fn may_type(&self) -> Result<(), String> {
        self.check()?;
        self.not_shared()?;
        if !self.wait_for(|| ax::has_keys(self.pid))? {
            return Err("The window does not have the keyboard any more. The rest was not typed. Look again before going on.".into());
        }
        self.sure()?;
        if ax::focus_in(self.pid) == Focus::Secret {
            return Err("A password field has focus. The user types passwords.".into());
        }
        Ok(())
    }

    /// Input at a point reaches whatever window of the application is on top, such
    /// as a popover. The answer is that window. `None` when it is another one that has
    /// nothing to do with the chosen one.
    fn clear(&self, target: &Target, at: (f64, f64)) -> Result<Option<Target>, String> {
        // No input goes to a panel for files, see `ax::act_in_panel`.
        if self.web.is_some() && ax::panel_number(self.pid).is_some() {
            return Ok(Some(Target { ..*target }));
        }
        let reached = || ax::reached_at(self.pid, at.0, at.1);
        // It may be raised among them. The window of the user goes back on top at
        // once, and the keyboard never leaves it.
        if reached().is_none() && !direct::in_front(self.pid) {
            let user = direct::front_pid();
            ax::lift_chosen(self.pid);
            if let Some(user) = user {
                ax::raise_top(user);
            }
            self.wait_for(|| reached().is_some())?;
        }
        Ok(reached().map(|(window, origin)| Target {
            window,
            origin,
            ..*target
        }))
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

    fn go(&mut self, spot: &Spot) -> Result<(), String> {
        self.front()?;
        mouse::borrow(spot.at(), false)
    }

    /// `find` tells where. It is asked again, with `true`, once the window has come to the
    /// front for the click.
    fn click(
        &mut self,
        count: i64,
        checked: bool,
        find: impl FnMut(&Self, bool) -> Result<(f64, f64), String>,
    ) -> Result<(), String> {
        self.click_with(With::Nothing, count, checked, find)
    }
    fn click_with(
        &mut self,
        with: With,
        count: i64,
        checked: bool,
        mut find: impl FnMut(&Self, bool) -> Result<(f64, f64), String>,
    ) -> Result<(), String> {
        let mut at = find(self, false)?;
        if let Some(target) = self.behind()? {
            let Some(need) = self.click_behind(&target, at, count, with, checked)? else {
                return Ok(());
            };
            self.take_front(need)?;
            at = find(self, true)?;
        }
        self.front()?;
        let aim = self.page_click(at, count)?;
        let spot = aim.as_ref().map_or(Spot::elsewhere(at), |aim| aim.spot);
        self.uncovered(at, !checked && !spot.is_private())?;
        show::point(self.pid, at, true);
        self.go(&spot)?;
        sleep(ms(12));
        let send = |is_down, n| match is_down {
            true => mouse::press_with(spot.at(), n, with),
            false => mouse::release_with(spot.at(), n, with),
        };
        direct::presses(
            count,
            |n| self.may_press(self.page_press(&aim, n), n),
            send,
            |_| 30,
        )
    }
    /// Right before the button of the real pointer goes down. A page may have opened a
    /// frame there since it was looked at.
    fn may_press(&mut self, looked: Result<(), String>, n: i64) -> Result<(), String> {
        let looked = looked.and_then(|_| self.front().map(drop));
        looked.map_err(|e| self.refused(n, e))?;
        self.sent = true;
        Ok(())
    }
    /// The errors of a page say that nothing was sent. Before the second press of a
    /// double click that is no longer true.
    fn refused(&self, n: i64, error: String) -> String {
        match n > 1 && self.web.is_some() {
            true => HALF.to_string() + &error.replace("othing was sent", "othing more was sent"),
            false => error,
        }
    }

    /// A click that goes right to the window, whatever lies above it. If the answer is a
    /// need, nothing was sent.
    fn click_behind(
        &mut self,
        target: &Target,
        at: (f64, f64),
        count: i64,
        with: With,
        checked: bool,
    ) -> Result<Option<Need>, String> {
        if with == With::Right {
            return Ok(Some(Need::Menu));
        }
        let Some(target) = self.clear(target, at)? else {
            return Ok(Some(Need::Point));
        };
        self.not_shared()?;
        let aim = self.page_click(at, count)?;
        let spot = aim.as_ref().map_or(Spot::elsewhere(at), |aim| aim.spot);
        let checked = checked || spot.is_private();
        let mut found = ax::inside(self.pid, Some(target.window), at.0, at.1);
        let mut known = found.is_some() || self.blind;
        // A popover or the like has a window of its own, and the controls of the
        // chosen one say nothing about it.
        let is_chosen = ax::window_number(self.pid) == Some(target.window);
        if !known && is_chosen {
            // Part of the window may stand outside the screen, where no application
            // answers for a point. The list of its controls knows them too.
            let window = self.read_window()?;
            known = window.complete && !is_blank(&window);
            // A text or an area can be what takes the click too.
            let named = window.texts.iter().chain(&window.areas);
            let named = named.filter(|(_, r)| r.is_some_and(|r| r.contains(at)));
            for (name, _) in named.filter(|_| !checked) {
                allowed(name)?;
            }
            // An icon without a name may lie in a control that has one.
            let around = |c: &&Control| c.rect().is_some_and(|r| r.contains(at));
            for control in window.controls.iter().filter(around).filter(|_| !checked) {
                allowed(&control.name)?;
            }
            let size = |c: &Control| c.rect().filter(|r| r.contains(at)).map(|r| r.w * r.h);
            let around = window.controls.into_iter();
            let around = around.filter_map(|c| Some((size(&c)?, c)));
            found = around.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, c)| c);
        }
        let is_named = found.as_ref().is_some_and(|c| !c.name.is_empty());
        // A panel for files never has a page, and describes itself also when covered.
        let is_panel = aim.as_ref().is_some_and(Aim::is_in_panel);
        if !checked && !is_named && !is_panel && is_chromium(self.pid) && ax::is_covered(self.pid) {
            // A page that describes nothing yet would hide what is there.
            let window = self.read_window()?;
            known = known && !is_silent(&window, is_browser(&bundle(self.pid)));
        }
        if !checked {
            match &found {
                // An unnamed click must not get around the approval that a risky
                // control needs.
                Some(control) if known => allowed(&control.name)?,
                None if known => {}
                _ => return Err("What is at that point could not be checked, so it was not clicked. Press it by name.".into()),
            }
        }
        if let Some(control) = &found {
            if matches!(control.role, "PopUpButton" | "MenuButton") {
                return Ok(Some(Need::Menu));
            }
        }
        if is_panel {
            self.page_press(&aim, 1)?;
            show::point(self.pid, at, true);
            let named = aim.as_ref().map_or(window::Picked::Unknown, Aim::named);
            ax::act_in_panel(self.pid, at, count, &named)?;
            self.sent = true;
            return Ok(None);
        }
        let _cover = Cover::over(self.pid);
        if takes_direct(self.pid) {
            show::point(self.pid, at, true);
            self.sent = true;
            // A frame may have opened there meanwhile, or the user has stopped. No test
            // notices when this look is missing, as it takes a window of another
            // application. Then a click reaches a frame that opens within 150 ms.
            let go_on = |n| {
                let looked = self.page_press(&aim, n);
                looked.map_err(|e| self.refused(n, e))
            };
            let sent = target.click(spot.at(), count, with, self.blind, go_on);
            return sent.map(|()| None);
        }
        // LibreOffice confirms a press and ignores it.
        let button = found.filter(|c| {
            let role = matches!(c.role, "Button" | "CheckBox" | "RadioButton" | "Link");
            role && count == 1 && with == With::Nothing && !self.office
        });
        let Some(button) = button else {
            return Ok(Some(Need::Point));
        };
        show::point(self.pid, at, true);
        let before = std::mem::replace(&mut self.sent, true);
        match button.press() {
            Press::Unsupported(_) => {
                self.sent = before;
                Ok(Some(Need::Point))
            }
            Press::Done => Ok(None),
            Press::Unclear(code) => Err(format!("\"{}\" was pressed but the application did not confirm it ({code}). Look before repeating.", button.name)),
        }
    }

    fn scroll(&mut self, point: [f64; 2], lines: i32) -> Result<(), String> {
        let mut at = self.point(point)?;
        if let Some(target) = self.behind()? {
            if self.scroll_behind(&target, at, lines)? {
                return Ok(());
            }
            self.take_front(Need::Point)?;
            at = self.point(point)?;
        }
        self.front()?;
        let spot = self.page_point(at)?;
        self.uncovered(at, false)?;
        show::point(self.pid, at, false);
        self.go(&spot)?;
        self.sent = true;
        self.front()?
            .scroll(lines, Axis::Vertical)
            .map_err(|e| e.to_string())
    }

    /// False when it needs the front and nothing was sent.
    fn scroll_behind(
        &mut self,
        target: &Target,
        at: (f64, f64),
        lines: i32,
    ) -> Result<bool, String> {
        let Some(target) = self.clear(target, at)? else {
            return Ok(false);
        };
        let spot = self.page_point(at)?;
        if self.web.is_some() {
            if let Some(done) = ax::scroll_in_panel(self.pid, spot.at(), lines) {
                show::point(self.pid, at, false);
                return done.map(|()| true);
            }
        }
        if !takes_direct(self.pid) {
            return Ok(false);
        }
        show::point(self.pid, at, false);
        self.sent = true;
        target.scroll(spot.at(), lines).map(|()| true)
    }

    /// A page of Chromium that other windows cover completely does not draw, so
    /// nobody learns what a step has changed in it, and it takes no keys. While
    /// this is held, a bit of its window shows in a free place.
    fn glimpse(&self) -> Result<Option<ax::Glimpse>, String> {
        if self.real.get() || !is_chromium(self.pid) || !ax::is_covered(self.pid) {
            return Ok(None);
        }
        // No test notices when this is `false`, as it takes a covered window of Chrome. Then
        // points and keys are refused where the only free place is low on the screen.
        let glimpse = ax::glimpse(self.pid, self.web.is_some());
        if glimpse.is_some() {
            self.pause(ms(250))?;
        }
        Ok(glimpse)
    }

    /// Between steps or while nothing is sent: a window that was moved for the
    /// glimpse goes back when the user has come to look at it, and may be moved
    /// again when they have left.
    fn place_window(&mut self, window: &mut Window) -> Result<(), String> {
        if self.glimpse.is_none() && !self.was_home {
            return Ok(());
        }
        // They may also be in another window of the same application.
        let is_here =
            direct::in_front(self.pid) && ax::focused_owner(self.pid) == Some(Owner::Agent);
        if self.glimpse.is_some() && is_here {
            self.glimpse = None;
            self.was_home = true;
        } else if self.was_home && !is_here && ax::is_covered(self.pid) {
            // Only one try, as looking for a place moves the window about.
            self.was_home = false;
            self.glimpse = self.glimpse()?;
        } else {
            return Ok(());
        }
        *window = self.read_window()?;
        self.rect = window.rect;
        Ok(())
    }

    /// Applications notice a pointer that travels, not one that jumps.
    fn hover(&mut self, at: (f64, f64)) -> Result<(), String> {
        self.front()?;
        let at = self.page_point(at)?.at();
        self.uncovered(at, false)?;
        show::point(self.pid, at, false);
        let (w, h) = (self.rect.x + self.rect.w, self.rect.y + self.rect.h);
        for d in [6.0, 4.0, 2.0, 0.0] {
            let near = (
                (at.0 - d).clamp(self.rect.x, w),
                (at.1 - d).clamp(self.rect.y, h),
            );
            self.front()?;
            mouse::borrow(near, d == 6.0)?;
            sleep(ms(15));
        }
        self.pause(ms(250))
    }

    fn drag_to(&mut self, window: &mut Window, step: &Handover) -> Result<(), String> {
        let receiver = *self.receivers.get(&step.app).ok_or("Unknown receiver.")?;
        self.point(step.from)?;
        let rect =
            ax::window_rect(receiver).ok_or_else(|| format!("{} has no open window.", step.app))?;
        let [x, y] = step.to;
        if x < 0.0 || y < 0.0 || x >= rect.w || y >= rect.h {
            return Err(format!(
                "Point {:?} is outside the window of {}.",
                step.to, step.app
            ));
        }
        self.needs_front(window, Need::Drag)?;
        let from = self.point(step.from)?;
        self.drag(&[from, (rect.x + x, rect.y + y)], receiver)
    }

    fn drag(&mut self, path: &[(f64, f64)], receiver: i32) -> Result<(), String> {
        self.front()?;
        let last = path.len() - 1;
        for (i, at) in path.iter().enumerate() {
            let owner = if i == last { receiver } else { self.pid };
            self.owned(*at, owner)?;
        }
        let spots = self.page_path(path, receiver)?;
        show::path(path);
        self.go(&spots[0])?;
        sleep(ms(15));
        self.may_press(self.page_point(spots[0].at()).map(drop), 1)?;
        mouse::press(spots[0].at(), 1)?;
        sleep(ms(15));
        let mut last = spots[0].at();
        let moved = spots.windows(2).try_for_each(|pair| {
            let ((ax, ay), (bx, by)) = (pair[0].at(), pair[1].at());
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

    /// Chooses an item of the menu bar. No menu opens.
    fn menu(&mut self, path: &[String]) -> Result<(), String> {
        let behind = self.behind()?;
        match &behind {
            None => self.front().map(|_| ())?,
            // The menu bar belongs to the window the user is in.
            Some(_) => self.not_shared()?,
        }
        let _cover = behind.as_ref().map(|_| Cover::over(self.pid));
        let find = || ax::menu_item(self.pid, path, self.web.is_some());
        let mut _active = None;
        let mut item = match (find(), &behind) {
            (Err(e), Some(target)) if ax::is_menu_told(&e) => {
                let (item, active) = self.menu_behind(target, e, find)?;
                _active = active;
                item
            }
            (found, _) => found?,
        };
        if let Some(target) = behind {
            // An item acts on the window with the keyboard, and many are only
            // available while the application is active. Measured: for about a second
            // after the last step one is still called available that does nothing.
            if _active.is_none() {
                _active = self.hold_keys(&target)?;
            }
            item = ax::menu_item(self.pid, path, self.web.is_some())?;
            // Many applications update their menus only a second after that.
            let until = Instant::now() + ms(1500);
            while !item.enabled && Instant::now() < until {
                self.pause(ms(40))?;
                item = ax::menu_item(self.pid, path, self.web.is_some())?;
            }
        }
        if !item.enabled {
            return Err(format!("\"{}\" is disabled.", path.join(" > ")));
        }
        self.page_free()?;
        match item.press() {
            Press::Unsupported(_) => Err(format!("\"{}\" cannot be chosen.", path.join(" > "))),
            // An item that opens a dialog often answers only once it is closed.
            Press::Done | Press::Unclear(_) => Ok(()),
        }
    }

    /// The same for a window behind, when what the menu holds would be told. Until that
    /// window has the keyboard the menu may still be about another one: measured in the
    /// Finder, it named the file chosen there and called everything disabled.
    fn menu_behind(
        &self,
        target: &Target,
        told: String,
        find: impl Fn() -> Result<Control, String>,
    ) -> Result<(Control, Option<Active>), String> {
        if ax::has_keys(self.pid) && direct::in_front(self.pid) {
            return Err(told);
        }
        let Ok(active) = self.hold_keys(target) else {
            self.check()?;
            return Err(told);
        };
        // One in which all can be used is hardly about a window that is not active.
        let longest = if told.contains("(disabled)") {
            1200
        } else {
            300
        };
        let until = Instant::now() + ms(longest);
        let mut last = told.clone();
        loop {
            self.pause(ms(60))?;
            let now = match find() {
                Ok(item) => return Ok((item, active)),
                Err(e) => e,
            };
            if now == last && now != told || Instant::now() > until {
                return Err(now);
            }
            last = now;
        }
    }

    /// Goes to a cell of the sheet, or to one of another sheet.
    fn go_to(&mut self, address: &str) -> Result<(), String> {
        self.cells(&[(address.to_string(), None)], |_| None)
            .map(|_| ())
    }

    /// The filled cells of the other sheets of a workbook, once per workbook.
    /// The cell in view is selected again afterwards. Returns the sheets and
    /// what went wrong on the way back.
    fn other_sheets(&mut self, window: &Window) -> Option<(Value, Option<String>)> {
        let names = sheet_names(window);
        if window.cells.is_empty() || names.len() < 2 || workbook_read(self.pid, window, false) {
            return None;
        }
        let texts = window.texts.iter().map(|(t, _)| t.as_str());
        let current = sheet_in_view(texts, names.len())?;
        let cell = ax::focused_cell(self.pid)?;
        workbook_read(self.pid, window, true);
        let quote = |name: &str| name.replace('\'', "''");
        let mut sheets = serde_json::Map::new();
        for (i, name) in names.iter().enumerate().filter(|(i, _)| *i != current) {
            let arrived = self.go_to(&format!("$'{}'.A1", quote(name))).is_ok()
                && self.sheet_shown(i, names.len());
            let read = arrived.then(|| self.settled().ok()).flatten();
            let read = read.filter(|w| in_view(w, i, names.len()));
            let value = match read.map(|w| rows(&w)) {
                Some(rows) if rows.len() <= SMALL_SHEET => json!(rows),
                Some(_) => json!("Too large to show here. Press its name to go there."),
                None => json!("Could not be read. Press its name to go there."),
            };
            sheets.insert(name.to_string(), value);
        }
        let back = format!("$'{}'.{cell}", quote(names[current]));
        let back = match self.go_to(&back) {
            Ok(()) if self.sheet_shown(current, names.len()) => None,
            Ok(()) => Some(format!(
                "Sheet \"{}\" may not be in view again.",
                names[current]
            )),
            Err(e) => Some(format!("Not back on sheet \"{}\": {e}", names[current])),
        };
        Some((Value::Object(sheets), back))
    }

    /// Waits for the status bar to tell that sheet `i` is in view, as it does
    /// a moment after the cells.
    fn sheet_shown(&self, i: usize, count: usize) -> bool {
        let shown = || self.read_window().is_ok_and(|w| in_view(&w, i, count));
        self.wait_for(shown).unwrap_or(false)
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
    /// Returns the cells it has left alone, as they hold a formula.
    fn cells(
        &mut self,
        cells: &[(String, Option<String>)],
        place: impl Fn(&str) -> Option<Rect>,
    ) -> Result<Vec<(String, String)>, String> {
        let shortcut = |combo: &str| keys::to_code(&keys::parse(combo)?);
        let (to_box, flags) = shortcut("cmd+shift+t")?;
        let (select_all, command) = shortcut("cmd+a")?;
        const RETURN: u16 = 36;
        const DELETE: u16 = 117;
        const ESCAPE: u16 = 53;
        // Every key is checked, as one in the wrong cell replaces what it holds.
        let behind = self.behind()?;
        let _cover = behind.as_ref().map(|_| Cover::over(self.pid));
        let (target, _active) = match behind {
            Some(target) => (target, self.hold_keys(&target)?),
            None => {
                self.keyboard()?;
                (self.target()?, None)
            }
        };
        let writes = cells.iter().any(|(_, text)| text.is_some());
        let line = writes.then(|| ax::InputLine::find(self.pid)).flatten();
        let mut formulas = Vec::new();
        let mut done: Option<&str> = None;
        for (address, text) in cells {
            match self.real.get() {
                true => self.keyboard().map(|_| ())?,
                false => self.not_shared()?,
            }
            let told = |e: String| match done {
                Some(done) if e == HALFWAY => format!("{e} The last finished cell is {done}."),
                _ => e,
            };
            self.sent = true;
            // The user can go to another workbook at any moment.
            let go_on = || {
                self.check()?;
                match self.real.get() {
                    true => Ok(()),
                    false => self.not_shared().map_err(told),
                }
            };
            // A key that ends an entry replaces what a cell holds, so it is also
            // checked that no other workbook has opened.
            let stays = || match self.real.get() {
                true => go_on(),
                false => self.stays().map_err(told),
            };
            let tap = |code, flags| stays().and_then(|()| target.tap(code, flags));
            if let Some(rect) = show::active().then(|| place(address)).flatten() {
                show::point(self.pid, rect.center(), false);
            }
            let there = || ax::focused_cell(self.pid);
            let in_box = || ax::focused_text(self.pid);
            tap(to_box, flags)?;
            if !self.wait_for(|| in_box().is_some())? {
                return Err(format!(
                    "The box for the address of {address} did not open. Nothing was typed."
                ));
            }
            // It does not always select the old address itself.
            tap(select_all, command)?;
            target.characters(address, go_on)?;
            // It may have completed the address to the name of a range.
            tap(DELETE, 0)?;
            if !self.wait_for(|| in_box().as_deref() == Some(address))? {
                tap(ESCAPE, 0)?;
                return Err(format!(
                    "{address} could not be entered. Nothing was typed there."
                ));
            }
            tap(RETURN, 0)?;
            let cell = address.rsplit('.').next().unwrap_or(address);
            if !self.wait_for(|| there().as_deref() == Some(cell))? {
                return Err(format!(
                    "{address} could not be reached. Nothing was typed there."
                ));
            }
            if let Some(text) = text {
                let held = line.as_ref().map(held_by).unwrap_or_default();
                // The client has seen only its result, and typing would lose it.
                if held.starts_with('=') && !text.starts_with('=') {
                    formulas.push((address.clone(), held));
                    continue;
                }
                if !text.is_empty() {
                    target.characters(text, go_on)?;
                }
                // Removes what LibreOffice has added from the cells above, or
                // the content of a cell that is to be empty.
                tap(DELETE, 0)?;
                tap(RETURN, 0)?;
            }
            done = Some(address);
        }
        Ok(formulas)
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
        let formulas = self.cells(&cells, |address| {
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
            *window = self.read_window()?;
            wrong = cells
                .iter()
                .filter(|(name, _)| formulas.iter().all(|(n, _)| n != name))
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
            if wrong.is_empty() && formulas.is_empty() {
                return Ok(());
            }
            if wrong.is_empty() {
                let list = formulas.iter();
                let list: Vec<_> = list
                    .map(|(n, f)| format!("{n} holds {}", shorten(f)))
                    .collect();
                return Err(format!(
                    "Formulas were left as they are: {}. All other cells of this step are filled. To replace a formula on purpose, press the address of the cell and type.",
                    list.join(", ")
                ));
            }
            self.pause(ms(80))?;
        }
        Err(format!("Some cells were not filled: {}.", wrong.join(", ")))
    }

    /// Fills the field behind a recognized caption.
    fn fill_seen(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        self.expect(window, name)?;
        let caption = locate_seen(window, name)?;
        let value = beside(window, caption);
        self.click(1, false, |hands, again| {
            if again {
                *window = hands.reread(window)?;
            }
            let caption = locate_seen(window, name)?;
            let (x, y) = caption.center();
            Ok(match beside(window, caption) {
                Some((_, rect)) => rect.center(),
                None => (x + caption.w / 2.0 + 40.0, y),
            })
        })?;
        self.key("cmd+a")?;
        if text.is_empty() {
            self.key("backspace")?;
        } else {
            self.write(text)?;
        }
        *window = self.settled()?;
        // Recognition may misread a letter, so only an old value is a failure.
        let before = value.map(|(t, _)| t).unwrap_or_default();
        let now = beside(window, caption).map(|(t, _)| t).unwrap_or_default();
        if now == before && !same_value(&now, text) {
            return Err(format!("\"{name}\" still shows \"{}\".", shorten(&now)));
        }
        Ok(())
    }

    /// Replaces what a field holds, then reads it back.
    fn fill(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        let behind = self.behind()?;
        if behind.is_none() {
            self.front()?;
        }
        let has_breaks = text.contains('\n');
        if window.seen {
            return match has_breaks {
                true => Err(one_line(name)),
                false => self.fill_seen(window, name, text),
            };
        }
        self.expect(window, name)?;
        // The caption of a field may be drawn before the field.
        let until = Instant::now() + ms(700);
        while matches!(pick(&window.controls, name), Err(e) if is_missing(&e))
            && Instant::now() < until
        {
            self.pause(ms(40))?;
            *window = self.read_window()?;
        }
        let named: Vec<(&str, &str)> = window
            .controls
            .iter()
            .map(|c| (c.role, c.name.as_str()))
            .collect();
        // In Chrome it was asked about the name as it was sent.
        let name = &match self.web {
            None if pick(&window.controls, name).is_err() => field_named(&named, name),
            _ => name.to_string(),
        };
        let field = pick(&window.controls, name)?;
        if has_breaks && field.role != "TextArea" {
            return Err(one_line(name));
        }
        if field.role == "PopUpButton" {
            return self.choose(window, name, text);
        }
        if !matches!(field.role, "TextField" | "TextArea" | "ComboBox") {
            return Err(format!("\"{name}\" is a {}, not a text field.", field.role));
        }
        if self.web.is_some() && field.element().is_address_bar() {
            self.show(field, false);
            return self.fill_bar(behind, field, name, text);
        }
        let holds = || field.read_value().unwrap_or_default();
        if field.rect().is_none() && field.reveal() {
            self.wait_for(|| field.rect().is_some())?;
        }
        self.show(field, false);
        // No key, as Return sends the text in some applications.
        if has_breaks {
            self.sent = true;
            return match self.put(field, text)? {
                true => Ok(()),
                false => Err(format!("\"{name}\" now holds \"{}\". It does not take several lines at once. Press it and use type, where \\n presses Return.", shorten(&holds()))),
            };
        }
        if let Some(target) = behind {
            return self.fill_behind(&target, field, name, text);
        }
        field.request_focus();
        if !self.wait_for(|| field.is_focused(self.pid))? {
            self.click(1, true, |_, _| center_of(field, name))?;
            if !self.wait_for(|| field.is_focused(self.pid))? {
                return Err(format!(
                    "\"{name}\" did not take the focus. Nothing was typed."
                ));
            }
        }
        self.key("cmd+a")?;
        if text.is_empty() {
            self.key("backspace")?;
        } else {
            self.write(text)?;
        }
        if self.wait_for(|| holds().trim() == text.trim())? {
            return Ok(());
        }
        Err(format!("\"{name}\" now holds \"{}\".", shorten(&holds())))
    }

    /// Fills the address bar of Chrome. It is not told what it holds then, and nothing
    /// is put there without a key, as a keyword would stay before it.
    fn fill_bar(
        &mut self,
        behind: Option<Target>,
        field: &Control,
        name: &str,
        text: &str,
    ) -> Result<(), String> {
        let web = self.web.clone().ok_or("Only Chrome has an address bar.")?;
        let hold = |hands: &Self| behind.as_ref().map(|t| hands.hold(t)).transpose();
        let mut held = hold(self)?;
        field.request_focus();
        if !self.wait_for(|| field.is_focused(self.pid))? {
            drop(held.take());
            self.click(1, true, |_, _| center_of(field, name))?;
            held = hold(self)?;
            if !self.wait_for(|| field.is_focused(self.pid))? {
                return Err(format!(
                    "\"{name}\" did not take the focus. Nothing was typed."
                ));
            }
        }
        let filled = web.fill_bar(text, |input| {
            self.page_free()?;
            match (&behind, input) {
                (None, Input::Key(combo)) => self.strike(keys::parse(combo)?, None),
                (None, Input::Text(text)) => self.write(text),
                (Some(target), Input::Key(combo)) => {
                    self.may_type()?;
                    self.sent = true;
                    let (code, flags) = keys::to_code(&keys::parse(combo)?)?;
                    target.stroke(code, flags)
                }
                (Some(target), Input::Text(text)) => {
                    self.sent = true;
                    self.characters(target, text)
                }
            }
        });
        drop(held);
        filled
    }
    /// Types a text into the field that has the keyboard, behind other windows.
    fn characters(&self, target: &Target, text: &str) -> Result<(), String> {
        let mut rest = text;
        while !rest.is_empty() {
            let (part, after) = rest.split_at(self.cut(rest));
            self.stays()?;
            self.page_writes(part)?;
            let goes_on = self.page_letters();
            target.characters(part, || {
                self.check()?;
                self.not_shared()?;
                goes_on()
            })?;
            rest = after;
        }
        Ok(())
    }

    /// Puts a text into a field without a key. It is asked for again and again,
    /// as a page that nobody can see reports its changes late.
    fn put(&self, field: &Control, text: &str) -> Result<bool, String> {
        let is_filled = || field.read_value().unwrap_or_default().trim() == text.trim();
        self.page_free()?;
        field.set_value(text);
        for _ in 0..4 {
            field.reveal();
            if self.wait_for(is_filled)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The same for a window behind others.
    fn fill_behind(
        &mut self,
        target: &Target,
        field: &Control,
        name: &str,
        text: &str,
    ) -> Result<(), String> {
        let holds = || field.read_value().unwrap_or_default();
        let is_filled = || holds().trim() == text.trim();
        // Then the keyboard of this application is with the user.
        if let Err(why) = self.not_shared() {
            self.sent = true;
            return match self.put(field, text)? {
                true => Ok(()),
                false => Err(why),
            };
        }
        // Held until the field is done, as some pages take the focus from a field
        // when their window stops being active.
        let mut _active = self.hold_keys(target)?;
        field.request_focus();
        if !self.wait_for(|| field.is_focused(self.pid))? {
            if takes_direct(self.pid) {
                drop(_active.take());
                self.click(1, true, |_, _| center_of(field, name))?;
                _active = self.hold_keys(target)?;
            }
            if !self.wait_for(|| field.is_focused(self.pid))? {
                self.sent = true;
                return match self.put(field, text)? {
                    true => Ok(()),
                    false => Err(format!(
                        "\"{name}\" did not take the focus. Nothing was typed."
                    )),
                };
            }
        }
        self.may_type()?;
        // A space would press a button that has taken the keyboard meanwhile.
        self.page_writes(text)?;
        self.sent = true;
        let (code, flags) = keys::to_code(&keys::parse("cmd+a")?)?;
        target.stroke(code, flags)?;
        if text.is_empty() {
            target.stroke(BACKSPACE, 0)?;
        } else {
            self.characters(target, text)?;
        }
        if self.wait_for(is_filled)? || self.put(field, text)? {
            return Ok(());
        }
        Err(format!("\"{name}\" now holds \"{}\".", shorten(&holds())))
    }

    /// Picks an item of a pop-up button without opening its menu, which would
    /// take the keyboard from the user. Typing the name of an item into the
    /// closed button picks it too. False when that has not worked and the button shows
    /// what it did before, so that the menu has to be opened in front.
    fn choose_behind(
        &mut self,
        target: &Target,
        button: &Control,
        name: &str,
        text: &str,
    ) -> Result<bool, String> {
        let wanted = text.trim().to_lowercase();
        let value = || button.read_value().unwrap_or_default();
        let is_chosen = || value().trim().to_lowercase() == wanted;
        let before = value();
        if is_chosen() {
            return Ok(true);
        }
        // One that shows nothing is a menu of commands. A web page would take the
        // letters for its shortcuts.
        if before.trim().is_empty() {
            return Err(format!("\"{name}\" shows no choice, so it may be a menu of commands and was not filled. Nothing was sent. If that is what you want, send {{\"press\":[\"{name}\",\"{text}\"]}}."));
        }
        needs_no_question(name, text)?;
        // Each letter may pick another item on the way, such as "Always Allow" for
        // "Always". Nobody could be asked about it, as the items are not known.
        if !consent::allow_all() {
            return Ok(false);
        }
        let web = is_chromium(self.pid);
        self.show(button, true);
        let _cover = Cover::over(self.pid);
        let _active = self.hold_keys(target)?;
        button.request_focus();
        if !self.wait_for(|| button.is_focused(self.pid))? {
            return Ok(false);
        }
        self.page_free()?;
        self.sent = true;
        let choose = |item: &str| {
            // A space would open the menu, but not in the middle of a name that is
            // typed into a page.
            let word = match web {
                true => item.trim(),
                false => item.split_whitespace().next().unwrap_or_default(),
            };
            target.characters(word, || self.check().and_then(|()| self.not_shared()))
        };
        choose(text)?;
        // macOS applies it once the typing has paused for a second.
        for _ in 0..6 {
            if self.wait_for(is_chosen)? {
                return Ok(true);
            }
        }
        let now = value();
        if now == before {
            return Ok(false);
        }
        // Another item begins with the same word.
        choose(&before)?;
        for _ in 0..6 {
            if self.wait_for(|| value() == before)? {
                return Ok(false);
            }
        }
        Err(format!(
            "\"{name}\" now shows \"{}\" instead of \"{}\". Fill it again with \"front\": true, for which the user is asked.",
            shorten(&value()),
            shorten(&before)
        ))
    }

    /// Picks an item of a pop-up button.
    fn choose(&mut self, window: &mut Window, name: &str, text: &str) -> Result<(), String> {
        if let Some(target) = self.behind()? {
            let button = pick(&window.controls, name)?;
            if self.choose_behind(&target, button, name, text)? {
                return Ok(());
            }
            self.needs_front(window, Need::Menu)?;
        }
        needs_no_question(name, text)?;
        let wanted = text.trim().to_lowercase();
        let shows =
            |c: &Control| c.read_value().unwrap_or_default().trim().to_lowercase() == wanted;
        self.press(window, &[name.to_string()])?;
        // An item pressed before its menu is ready is ignored without an error.
        let until = Instant::now() + ms(1000);
        loop {
            self.pause(ms(60))?;
            *window = self.read_window()?;
            let open = pick(&window.controls, text).is_ok_and(|c| c.role == "MenuItem");
            if open || Instant::now() > until {
                break;
            }
        }
        if let Err(e) = self.press(window, &[text.to_string()]) {
            let _ = self.key("escape");
            return Err(e);
        }
        // Pages show the new value a moment after the menu closes.
        let until = Instant::now() + ms(1500);
        loop {
            *window = self.read_window()?;
            if pick(&window.controls, name).is_ok_and(shows) {
                return Ok(());
            }
            if Instant::now() > until {
                return Err(format!("\"{name}\" does not show \"{text}\"."));
            }
            self.pause(ms(60))?;
        }
    }

    /// Waits up to 1.5 seconds for the menu of a pressed item to close.
    fn menu_gone(&self, window: &mut Window, name: &str) -> Result<(), String> {
        let until = Instant::now() + ms(1500);
        while Instant::now() < until {
            self.pause(ms(40))?;
            *window = self.read_window()?;
            if !pick(&window.controls, name).is_ok_and(|c| c.role == "MenuItem") {
                break;
            }
        }
        Ok(())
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
            *window = self.settled()?;
            while locate(window, name).is_err() && Instant::now() < until {
                self.pause(ms(150))?;
                *window = self.settled()?;
            }
            return Ok(());
        }
        /// So long another step may still be bringing it up, before a long list is
        /// looked through.
        const SOON: Duration = Duration::from_millis(150);
        let started = Instant::now();
        let mut until = started + ms(700);
        let (mut is_fresh, mut looked) = (false, false);
        loop {
            let is_missing = matches!(locate(window, name), Err(e) if is_missing(&e));
            let is_unsure = |hands: &Self| !looked && hands.may_be_out_of_view(window, name);
            if !is_missing && !is_unsure(self) {
                return Ok(());
            }
            self.check()?;
            let may_look = !is_missing || is_fresh && started.elapsed() > SOON;
            // Nothing in a list can be meant while a menu is open.
            if window.rows_left_out > 0 && !looked && may_look && !ax::has_popup(self.pid) {
                looked = true;
                if self.look_through(window, name)? {
                    return Ok(());
                }
                until = Instant::now() + ms(200);
            } else if !is_missing || Instant::now() > until {
                return Ok(());
            }
            sleep(ms(40));
            *window = self.read_window()?;
            is_fresh = true;
        }
    }

    /// Whether a file in a long list may be meant that is not in view, although something
    /// in view has this name: the path of the chosen file, a folder at the side, or a
    /// namesake in another folder.
    fn may_be_out_of_view(&self, window: &Window, name: &str) -> bool {
        // In a panel of Chrome the files themselves are texts.
        if window.rows_left_out == 0 || self.web.is_some() {
            return false;
        }
        match find(window, name) {
            Ok(Named::Control(c)) if window.meant.as_ref().is_some_and(|m| m.name == name) => {
                c.rect().is_none()
            }
            Ok(Named::Control(c)) => c.is_file && window.may_repeat(),
            Ok(Named::Text(_) | Named::Area(_)) => true,
            Err(e) if is_missing(&e) => false,
            // Several things have it. The numbers have to count the files too.
            Err(_) => {
                let files = window.controls.iter().filter(|c| c.is_file);
                let files: Vec<&str> = files.filter_map(|c| c.value.as_deref()).collect();
                file_or_text(&files, &[], |_| false, name).is_none() || window.may_repeat()
            }
        }
    }

    /// Looks for a file among all rows, scrolls to it and notes that it is meant. False if
    /// none has this name.
    fn look_through(&self, window: &mut Window, name: &str) -> Result<bool, String> {
        // Then the first one is the only one.
        let is_unique = self.web.is_none() && !window.may_repeat();
        let wanted = name.trim().to_lowercase();
        let (mut files, is_all) = ax::files(self.pid, |file| {
            self.check()?;
            Ok(is_unique && file.trim().to_lowercase() == wanted)
        })?;
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        let texts: Vec<&str> = match self.web {
            Some(_) => vec![],
            None => window.texts.iter().map(|(t, _)| t.as_str()).collect(),
        };
        let found = file_or_text(&names, &texts, |i| window.is_in_path(i), name);
        // What is not a file is in view and can be used all the same.
        let is_other = || matches!(find(window, name), Ok(Named::Text(_) | Named::Area(_)));
        if !is_all && (!is_unique || found.is_none()) && !is_other() {
            return Err(format!("This list is too long to look through all of it for \"{name}\". Search for it in the window, or scroll until it is in view and use the point where it is."));
        }
        let meant = match found {
            None => return Ok(false),
            Some(Err(e)) if is_missing(&e) => return Ok(false),
            Some(Err(e)) => return Err(e),
            Some(Ok(Err(text))) => window.text_control(text).map(|control| ax::Meant {
                name: name.into(),
                file: None,
                control,
            }),
            Some(Ok(Ok(file))) => {
                let file = files.swap_remove(file);
                if !file.is_in_view() {
                    file.show();
                    self.wait_for(|| file.is_in_view())?;
                }
                Some(file.meant(name))
            }
        };
        *self.meant.borrow_mut() = meant.map(Rc::new);
        *window = self.read_window()?;
        Ok(true)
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
            *window = self.read_window()?;
            found = locate(window, name);
            if found.as_ref().is_ok_and(|r| Some(r.center()) != before) {
                break;
            }
        }
        found
    }

    /// The same after a question to the user, which may have stood open for long.
    fn found_again(&self, window: &mut Window, name: &str) -> Result<(f64, f64), String> {
        *window = self.reread(window)?;
        self.expect(window, name)?;
        Ok(self.visible(window, name)?.center())
    }

    /// A click at a point or on something with a name.
    fn click_place(
        &mut self,
        window: &mut Window,
        place: &Place,
        count: i64,
        with: With,
    ) -> Result<(), String> {
        if with != With::Nothing && self.web.is_some() {
            return Err("In a window of Chrome there are only click and double_click. Use a tab of it, with \"tab\".".into());
        }
        // A menu that opens does nothing yet, and what is pressed in it is asked for.
        let is_menu = with == With::Right;
        self.click_with(with, count, is_menu, |hands, again| match place {
            Place::Point(p) if again && !hands.is_still_there(*p) => Err("What was at that point in the picture has moved or changed while the user was asked, so nothing was sent. Look again and give the point anew.".into()),
            Place::Name(name) if again => hands.found_again(window, name),
            _ => {
                let at = hands.place(window, place)?;
                if let (Place::Name(name), false) = (place, is_menu) {
                    no_hidden_risk(window, name)?;
                }
                Ok(at)
            }
        })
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

    /// The points of a drag. Scrolling to one name may take another one away.
    fn path(&self, window: &mut Window, places: &[Place]) -> Result<Vec<(f64, f64)>, String> {
        for _ in 0..2 {
            let mut points = Vec::new();
            let mut named: Vec<(usize, Control)> = Vec::new();
            for (i, place) in places.iter().enumerate() {
                points.push(self.place(window, place)?);
                let Place::Name(name) = place else { continue };
                if window.seen {
                    continue;
                }
                let element = match find(window, name) {
                    Ok(Named::Control(c)) => Some(c.again()),
                    Ok(Named::Text(t)) => window.text_control(t),
                    _ => None,
                };
                named.extend(element.map(|e| (i, e)));
            }
            let is_there = |(i, control): &(usize, Control)| {
                let (x, y): (f64, f64) = points[*i];
                let now = control.rect().map(|r| r.center());
                now.is_some_and(|(a, b)| (a - x).abs() < 2.0 && (b - y).abs() < 2.0)
            };
            if named.iter().all(is_there) {
                return Ok(points);
            }
            // The places may also be older than the last step.
            *window = self.reread(window)?;
        }
        Err("These are too far apart in a list that scrolls: with one in view the other is not. Nothing was dragged. Make both visible at once, for example with a search, a larger window or another window.".into())
    }

    /// Drags a list item to just above or below another one.
    fn reorder(&mut self, window: &mut Window, step: &Move) -> Result<(), String> {
        // After an earlier move the items are still sliding to their places.
        *window = self.settled()?;
        let (next_to, share) = match (&step.above, &step.below) {
            (Some(name), _) => (name, 0.15),
            (None, Some(name)) => (name, 0.85),
            (None, None) => return Err("A move needs a place.".into()),
        };
        if !self.real.get() {
            for name in [&step.item, next_to] {
                locate(window, name)?;
            }
            self.needs_front(window, Need::Drag)?;
        }
        let (x, from) = locate(window, &step.item)?.center();
        let target = locate(window, next_to)?;
        let (cx, cy) = target.center();
        let row = ax::row_rect(self.pid, cx, cy).unwrap_or(target);
        self.drag(&[(x, from), (x, row.y + row.h * share)], self.pid)
    }

    /// Keys choose in an open menu without its name, so nobody could be asked about it.
    fn no_menu(&self) -> Result<(), String> {
        let is_open = ax::has_popup(self.pid)
            && self
                .read_window()?
                .controls
                .iter()
                .any(|c| c.role == "MenuItem");
        match is_open {
            true => Err(MENU_OPEN.into()),
            false => Ok(()),
        }
    }

    /// In parts, so that little is lost if another window takes the keyboard.
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.no_menu()?;
        self.panel_keys()?;
        if !self.real.get() {
            return self.write_part(text);
        }
        let mut rest = text;
        while !rest.is_empty() {
            let end = self.cut(rest);
            self.write_part(&rest[..end])?;
            rest = &rest[end..];
        }
        sleep(ms(25));
        Ok(())
    }

    /// Measured: keys do not reach a panel for files behind other windows, and nothing
    /// tells that they are lost.
    fn panel_keys(&mut self) -> Result<(), String> {
        let panel = |web: &Rc<Web>| (web.view)().panel;
        if !self.real.get() && self.web.as_ref().is_some_and(panel) && !direct::in_front(self.pid) {
            self.take_front(Need::Keys)?;
        }
        Ok(())
    }
    fn write_part(&mut self, text: &str) -> Result<(), String> {
        if let Some(target) = self.behind()? {
            let mut held = Some(self.hold(&target)?);
            let first = target.window;
            let lines: Vec<&str> = match self.web {
                Some(_) => window::pieces(text),
                None => text.split_inclusive(['\n', '\t']).collect(),
            };
            for line in lines {
                let mut rest = line;
                while !rest.is_empty() {
                    let (part, after) = rest.split_at(self.cut(rest));
                    self.hold_for(&target, &mut held, Pressed::of_text(part))?;
                    self.may_type()?;
                    // The one before may have closed a dialog.
                    let target = self.target()?;
                    if target.window != first && ax::was_open(self.pid, target.window) {
                        return Err("The window closed while this was typed. The rest was not typed, as it would have gone to another window that was already open. Look again before going on.".into());
                    }
                    self.sent = true;
                    let goes_on = self.page_letters();
                    target.characters(part, || {
                        self.check()?;
                        self.not_shared()?;
                        goes_on()
                    })?;
                    rest = after;
                }
            }
            return Ok(());
        }
        self.keyboard()?;
        if ax::focus_in(self.pid) == Focus::Secret {
            return Err("A password field has focus. The user types passwords.".into());
        }
        self.keyboard()?;
        self.sent = true;
        for part in text.split_inclusive(['\n', '\t']) {
            let plain = part.trim_end_matches(['\n', '\t']);
            if !plain.is_empty() {
                self.take_for(Pressed::of_text(plain))?;
            }
            let goes_on = self.page_letters();
            let mut rest = plain;
            while !rest.is_empty() {
                // A page gets one letter at a time, see `Web::goes_on`.
                let end = match self.web {
                    Some(_) => rest.chars().next().map_or(0, char::len_utf8),
                    None => rest.len(),
                };
                goes_on()?;
                let sent = self.keyboard()?.text(&rest[..end]);
                sent.map_err(|e| e.to_string())?;
                rest = &rest[end..];
            }
            // As characters these two are ignored by most applications.
            let key = match part.chars().last() {
                Some('\n') => Key::Return,
                Some('\t') => Key::Tab,
                _ => continue,
            };
            sleep(ms(15));
            self.take_for(Pressed::of_text(&part[plain.len()..]))?;
            let result = self.keyboard()?.key(key, Direction::Click);
            result.map_err(|e| e.to_string())?;
            sleep(ms(15));
        }
        Ok(())
    }

    fn key(&mut self, combo: &str) -> Result<(), String> {
        let keys = keys::parse(combo)?;
        let closes = keys.contains(&keys::Named::Escape);
        if !closes {
            self.no_menu()?;
        }
        // Read before, as a menu takes a moment to fade away.
        let has_popup = closes && ax::has_popup(self.pid);
        let pressed = Pressed::of_keys(&keys);
        self.panel_keys()?;
        if let Some(target) = self.behind()? {
            let (code, flags) = keys::to_code(&keys)?;
            let mut held = Some(self.hold(&target)?);
            self.hold_for(&target, &mut held, pressed)?;
            self.sent = true;
            target.stroke(code, flags)?;
        } else {
            self.strike(keys, Some(pressed))?;
        }
        if has_popup {
            self.wait_for(|| !ax::has_popup(self.pid))?;
            // Measured: the Finder describes a menu for half a second after that.
            let until = Instant::now() + ms(800);
            let has_items = |w: Window| w.controls.iter().any(|c| c.role == "MenuItem");
            while !is_chromium(self.pid)
                && Instant::now() < until
                && self.read_window().is_ok_and(has_items)
            {
                self.pause(ms(40))?;
            }
        }
        Ok(())
    }
    /// A key on the real keyboard. `pressed`: it has to be decided about.
    fn strike(&mut self, keys: Vec<keys::Named>, pressed: Option<Pressed>) -> Result<(), String> {
        if keys.contains(&keys::Named::Escape) {
            stop::sent_escape();
        }
        let keys = keys
            .into_iter()
            .map(keys::to_enigo)
            .collect::<Result<Vec<_>, _>>()?;
        self.keyboard()?;
        if let Some(pressed) = pressed {
            self.take_for(pressed)?;
        }
        self.sent = true;
        let enigo = self.keyboard()?;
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

    /// Whether a press still needs a click. The error is what the application answered.
    fn needs_click(
        pressed: Press,
        gives: bool,
        mut is_gone: impl FnMut() -> bool,
    ) -> Result<bool, i32> {
        match pressed {
            Press::Done => Ok(false),
            // The panel for files is gone before it can answer, and what lies behind it
            // is not to be clicked.
            Press::Unsupported(code) | Press::Unclear(code) if gives => {
                let is_gone = (0..10).any(|_| {
                    let is_gone = is_gone();
                    sleep(ms(if is_gone { 0 } else { 40 }));
                    is_gone
                });
                is_gone.then_some(false).ok_or(code)
            }
            Press::Unsupported(_) => Ok(true),
            Press::Unclear(code) => Err(code),
        }
    }
    fn press(&mut self, window: &mut Window, names: &[String]) -> Result<(), String> {
        for (i, name) in names.iter().enumerate() {
            self.check()?;
            self.sure()?;
            self.sent |= i > 0;
            if self.office && ax::cell_address(name).is_some() && !window.cells.is_empty() {
                self.go_to(name)?;
                continue;
            }
            self.expect(window, name)?;
            let done = format!("{i} of {} pressed.", names.len());
            // The last step may have made the page build its list anew.
            if pick(&window.controls, name).is_ok_and(|c| !c.exists()) {
                *window = self.read_window()?;
                self.expect(window, name)?;
            }
            let opens = |c: &Control| c.enabled && matches!(c.role, "PopUpButton" | "MenuButton");
            if !self.real.get() && pick(&window.controls, name).is_ok_and(opens) {
                self.needs_front(window, Need::Menu)
                    .map_err(|e| format!("{e} {done}"))?;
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
                    // A row can be selected without a click.
                    if !self.real.get() {
                        let at = self.page_point(at)?.at();
                        if ax::select_row(self.pid, at.0, at.1) {
                            show::point(self.pid, at, true);
                            self.sent = true;
                            continue;
                        }
                    }
                    self.click(1, false, |hands, again| match again {
                        true => hands.found_again(window, name),
                        false => Ok(at),
                    })
                    .map_err(|e| format!("{e} {done}"))?;
                    continue;
                }
                Err(e) => return Err(format!("{e} {done}")),
            };
            if !control.enabled {
                return Err(format!("\"{name}\" is disabled. {done}"));
            }
            // The sheets of LibreOffice confirm a press and ignore it.
            let sheet = self.office && control.role == "RadioButton" && !window.cells.is_empty();
            if sheet {
                let sheet = control.name.replace('\'', "''");
                self.go_to(&format!("$'{sheet}'.A1"))?;
                *window = self.settled()?;
                continue;
            }
            no_hidden_risk(window, name).map_err(|e| format!("{e} {done}"))?;
            self.show(control, true);
            let item = control.role == "MenuItem";
            self.page_free().map_err(|e| format!("{e} {done}"))?;
            let gives = self
                .page_button(control)
                .map_err(|e| format!("{e} {done}"))?;
            let cover = (!self.real.get()).then(|| Cover::over(self.pid));
            let pressed = control.press();
            drop(cover);
            match Self::needs_click(pressed, gives, || !control.exists()) {
                Ok(false) => {}
                Ok(true) => {
                    let at = self
                        .visible(window, name)
                        .map_err(|e| format!("{e} {done}"))?
                        .center();
                    self.click(1, true, |hands, again| match again {
                        true => hands.found_again(window, name),
                        false => Ok(at),
                    })
                    .map_err(|e| format!("{e} {done}"))?;
                }
                Err(code) => {
                    return Err(format!("\"{name}\" was pressed but the application did not confirm it ({code}). Look before repeating. {done}"))
                }
            }
            if item {
                // A step sent while the menu is still open takes the choice back.
                self.menu_gone(window, name)?;
            }
            sleep(ms(8));
        }
        Ok(())
    }

    fn wait_text(&mut self, window: &mut Window, text: &str) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut awaited = Awaited::new(text, self.earlier.clone());
        loop {
            self.check()?;
            let read = self.place_window(window);
            *window = match read.and_then(|()| self.read_window()) {
                // Another page is still loading.
                Err(_) if Instant::now() < until && self.page_loads() => {
                    sleep(ms(60));
                    continue;
                }
                read => read?,
            };
            if self.web.is_none() {
                recognize(self.pid, window, false);
            }
            let files = window.controls.iter().filter(|c| c.is_file);
            let files = files.filter_map(|c| c.value.as_deref());
            let texts = window.texts.iter().map(|(t, _)| t.as_str());
            let controls = window.controls.iter().map(|c| (c.role, c.name.as_str()));
            if awaited.is_in(texts.chain(files), controls) {
                return Ok(());
            }
            if Instant::now() > until {
                return Err(awaited.missed(text));
            }
            sleep(ms(60));
        }
    }

    /// Comes before every step.
    fn begin(&self, step: &Step) -> Result<Begun, String> {
        let web = self.web.as_ref();
        web.map_or(Ok(()), |web| web.before(step))?;
        Ok(Begun(()))
    }

    fn step(&mut self, window: &mut Window, step: &Step, _: &Begun) -> Result<(), String> {
        match step {
            Step::Press(Names::One(n)) => self.press(window, std::slice::from_ref(n)),
            Step::Press(Names::Many(names)) => self.press(window, names),
            Step::Fill(Fields(fields))
                if !window.cells.is_empty()
                    && fields.iter().all(|(n, _)| ax::cell_address(n).is_some()) =>
            {
                match fields.iter().find(|(_, text)| text.contains('\n')) {
                    Some((name, _)) => Err(one_line(name)),
                    None => self.fill_cells(window, fields),
                }
            }
            Step::Fill(Fields(fields)) => fields
                .iter()
                .try_for_each(|(name, text)| self.fill(window, name, text)),
            Step::Hover(place) => {
                let mut at = self.place(window, place)?;
                if !self.real.get() {
                    self.needs_front(window, Need::Hover)?;
                    at = self.place(window, place)?;
                }
                self.hover(at)
            }
            Step::Click(place) => self.click_place(window, place, 1, With::Nothing),
            Step::DoubleClick(place) => self.click_place(window, place, 2, With::Nothing),
            Step::RightClick(place) => self.click_place(window, place, 1, With::Right),
            Step::ShiftClick(place) => self.click_place(window, place, 1, With::Shift),
            Step::CmdClick(place) => self.click_place(window, place, 1, With::Command),
            Step::Menu(path) => self.menu(path),
            Step::Drag(points) => {
                let mut found = self.path(window, points)?;
                if !self.real.get() {
                    self.needs_front(window, Need::Drag)?;
                    found = self.path(window, points)?;
                }
                self.drag(&found, self.pid)
            }
            Step::Move(step) => self.reorder(window, step),
            Step::DragTo(step) => self.drag_to(window, step),
            Step::TypeRing(ring) => ring.items.iter().enumerate().try_for_each(|(n, item)| {
                let angle = std::f64::consts::TAU * n as f64 / ring.items.len() as f64;
                let point = [
                    ring.center[0] + ring.radius * angle.sin(),
                    ring.center[1] - ring.radius * angle.cos(),
                ];
                self.click(1, false, |hands, _| hands.point(point))?;
                self.write(item)
            }),
            Step::Type(text) => self.write(text),
            Step::Key(combo) => self.key(combo),
            Step::Open => self.key("return"),
            Step::Scroll([x, y, lines]) => self.scroll([*x, *y], lines.round() as i32),
            Step::WaitText(text) => self.wait_text(window, text),
            Step::Go(_) | Step::Files(_) | Step::CloseTab(_) => Err(GO_NEEDS_TAB.into()),
            Step::WaitMs(n) => {
                let until = Instant::now() + ms(*n);
                loop {
                    let left = until.saturating_duration_since(Instant::now());
                    self.pause(left.min(ms(200)))?;
                    if left <= ms(200) {
                        return Ok(());
                    }
                    self.place_window(window)?;
                }
            }
        }
    }
}

pub fn run(
    pid: i32,
    steps: &[Step],
    positions: bool,
    // Whether the steps run in front with the real pointer from the first one on, and what
    // asks for that when a step needs it. The rest of them run there too.
    (in_front, front): (bool, Front),
    receivers: HashMap<String, i32>,
    ticket: u64,
    // Only for Chrome: which pages may be used, how to ask for more, and whether a text had
    // the focus when the user was asked about the steps.
    web: Option<(Pages, Asks, bool)>,
) -> Result<Value, String> {
    let started = Instant::now();
    let pages = web.map(|(pages, ..)| pages);
    let real = &Cell::new(in_front);
    let (view, focus) = (|| ax::page_view(pid), || ax::focused_element(pid));
    let at = |(x, y)| {
        // What lies above a panel for files does not matter behind other windows.
        let panel = (!real.get()).then(|| ax::panel_number(pid)).flatten();
        let number = panel.or_else(|| Some(ax::reached_at(pid, x, y)?.0))?;
        ax::element_at(pid, Some(number), x, y)
    };
    let areas = || ax::page_areas(pid, pages.ok_or("Not in Chrome.")?, false);
    let chosen = || ax::chosen_files(pid);
    let web = web.map(|(pages, asks, text_focused)| {
        Rc::new(Web {
            pages,
            asks,
            view: &view,
            focus: &focus,
            at: &at,
            areas: &areas,
            chosen: &chosen,
            choice: RefCell::default(),
            clicked: Cell::default(),
            behind: Cell::new(!in_front),
            typed: Cell::new(text_focused),
            unasked: Cell::new(false),
            filled: Filled::default(),
            moves: Cell::new(true),
            begun: RefCell::default(),
        })
    });
    let report = |window: &Window| report(pid, window, positions, started, pages.is_some());
    let patience = &Patience::new(ticket);
    let mut window = read(pid, pages, patience)?;
    // The first reading may have had to wait for a page, so time another one.
    let again = Instant::now();
    let mut quick = false;
    if !window.seen {
        if let Ok(fresh) = ax::read_window(pid, READ_LIMIT, pages) {
            window = fresh;
        }
        quick = again.elapsed() < QUICK;
    }
    let mut hands = Hands {
        pid,
        web,
        rect: window.rect,
        number: ax::window_number(pid),
        // Points are taken from the picture the client has seen.
        pictured: window.seen.then(|| (window.rect, window.texts.clone())),
        meant: RefCell::default(),
        earlier: HashSet::new(),
        ticket,
        patience,
        real,
        front,
        sent: false,
        receivers,
        enigo: None,
        office: bundle(pid).starts_with("org.libreoffice"),
        blind: window.seen,
        glimpse: None,
        was_home: false,
    };
    if in_front && !steps.is_empty() {
        hands.front()?;
    }
    hands.glimpse = hands.glimpse()?;
    if hands.glimpse.is_some() {
        window = ax::read_window(pid, READ_LIMIT, pages)?;
        hands.rect = window.rect;
    }
    let before = (window.title.clone(), contents(&window));
    // A window may open and close again within these steps, such as a question
    // that a later key answers. The client would not know it was there.
    let numbers = || {
        let mut list = ax::window_numbers(pid);
        if pages.is_some() {
            list.iter_mut()
                .for_each(|(_, title)| *title = window::HIDDEN.into());
        }
        list
    };
    let at_start: Vec<u32> = numbers().into_iter().map(|(n, _)| n).collect();
    let mut flashes = Flashes::default();
    let mut work = None;
    let mut acted = false;
    let mut was_real = in_front;
    for (i, step) in steps.iter().enumerate() {
        ax::renew_chosen(pid);
        if !real.get() {
            ax::remember_windows(pid);
        }
        let begun = hands.begin(step);
        let may_go = begun.is_ok();
        let begun = begun.and_then(|b| hands.place_window(&mut window).map(|()| b));
        if let (true, Some(p)) = (acted, point_of(step)) {
            if !hands.is_still_there(p) {
                let e = format!(
                    "Step {} of {} was not sent: what was at {p:?} in the picture has moved or changed since an earlier step, so the point may now be on something else. Look again and give the point anew.",
                    i + 1,
                    steps.len()
                );
                let now = settled(pid, pages, patience).map(|w| report(&w));
                return Err(now.map_or(e.clone(), |now| format!("{e}\nThe window now: {now}")));
            }
        }
        // The step before may have replaced controls that keep their names.
        let passive = |s: &Step| matches!(s, Step::WaitMs(_) | Step::WaitText(_));
        let has_come = real.get() && !was_real;
        was_real = real.get();
        let fresh = if has_come && may_go {
            hands.reread(&window).map(|w| window = w)
        } else if i > 0 && !passive(step) && quick && may_go {
            ax::read_window(pid, READ_LIMIT, pages).map(|w| window = w)
        } else {
            Ok(())
        };
        hands.sent = false;
        hands.meant.take();
        window.meant = None;
        if i == 0 || !passive(step) {
            hands.earlier = labels(window.controls.iter().map(|c| (c.role, &*c.name)));
        }
        // What opens from now on may be the work of this step.
        if !real.get() && !passive(step) {
            owners::step(pid);
            work.get_or_insert_with(owners::Work::start);
        }
        let result = begun.and_then(|begun| {
            fresh?;
            let result = hands.step(&mut window, step, &begun);
            if hands.sent || !result.as_ref().is_err_and(|e| e == LEFT) {
                return result;
            }
            // Nothing has happened yet, so the window may come back once.
            hands.enigo = None;
            hands.step(&mut window, step, &begun)
        });
        acted |= hands.sent || !passive(step);
        flashes.after(i, &at_start, &numbers());
        // What hovering has brought up stays only as long as the pointer does.
        if !passive(step) && !matches!(step, Step::Hover(_)) {
            mouse::give_back();
        }
        if let Err(mut e) = result {
            // A wait does not find what is in such a window.
            if let Some(title) = unclear(pid).filter(|_| !real.get() && passive(step)) {
                e = format!("{e} {}", is_unclear(&title));
            }
            let error = e;
            let e = format!("Step {} of {} failed: {error}", i + 1, steps.len());
            if stop::count() != ticket {
                return Err(e);
            }
            // Often a dialog is in the way. Seeing it saves the client a call.
            ax::forget_closed(pid);
            if let Some(Err(why)) = hands.web.as_ref().map(|web| web.page()) {
                // Nothing is told of a page that has come instead.
                let why = instead(&error, &why);
                return Err(format!("Step {} of {} failed: {why}", i + 1, steps.len()));
            }
            let now = settled(pid, pages, patience).map(|w| report(&w));
            return Err(now.map_or(e.clone(), |now| format!("{e}\nThe window now: {now}")));
        }
    }
    ax::forget_closed(pid);
    if let Some(Err(why)) = hands.web.as_ref().map(|web| web.page()) {
        // Without a window it is no failure, see below.
        if ax::window_number(pid).is_some() {
            return Err(match steps.is_empty() {
                true => why,
                false => format!("All steps ran. {why}"),
            });
        }
    }
    // The rules of a workbook are often on another sheet, which the client
    // would not see unless it went there.
    let others = match hands.office {
        true => settled(pid, pages, patience)
            .ok()
            .and_then(|w| hands.other_sheets(&w)),
        false => None,
    };
    match settled(pid, pages, patience) {
        Ok(window) => {
            let mut result = report(&window);
            if let Some((sheets, back)) = others {
                result["other_sheets"] = sheets;
                if let Some(back) = back {
                    result["other_sheets_note"] = json!(back);
                }
            }
            // Clients tend to repeat what had no effect in another way.
            let acts = |s: &Step| {
                !matches!(
                    s,
                    Step::WaitMs(_) | Step::WaitText(_) | Step::Scroll(_) | Step::Hover(_)
                )
            };
            let flashed = flashes.closed_again();
            let unclear = unclear(pid).filter(|_| !real.get());
            if let Some(title) = &unclear {
                result["new_window"] = json!(is_unclear(title));
            }
            if !flashed.is_empty() {
                result["windows_closed_again"] = json!(flashed);
            } else if unclear.is_none()
                // What the address bar holds is not told.
                && !hands.web.as_ref().is_some_and(|web| web.has_filled())
                && steps.iter().any(acts)
                && before == (window.title.clone(), contents(&window))
            {
                result["unchanged"] = json!("The window shows the same as before these steps. If they were meant to change something here, it needs another way, for example a command in one of the menus. Something may still have been copied, drawn or sent in the background, so check that before you repeat them.");
            }
            if !real.get() && is_chromium(pid) && ax::is_covered(pid) {
                result["note"] = json!("Other windows cover this one completely, so its page may show old content here although the steps have reached it. Ask the user to let a part of the window show before you repeat a step.");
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
    use super::*;
    #[test]
    fn a_file_in_a_list_comes_before_the_path_that_ends_with_it() {
        let (files, texts) = (["a.txt", "Music"], ["Music", "Home", "a.txt"]);
        let which = |name| file_or_text(&files, &texts, |i| i == 2, name);
        assert_eq!(which("A.txt"), Some(Ok(Ok(0))));
        assert_eq!(which("Home"), None);
        // A folder may also be at the side.
        let error = which("Music").unwrap().unwrap_err();
        assert!(error.contains("Use \"Music#1\" to \"Music#2\". Those in the list"));
        assert_eq!(which("Music#1"), Some(Ok(Ok(1))));
        assert_eq!(which("music#2"), Some(Ok(Err(0))));
        assert!(is_missing(&which("Music#3").unwrap().unwrap_err()));
        // Such a number may also belong to a name.
        let of_name = file_or_text(&["Take #2"], &["Take"], |_| false, "Take #2");
        assert_eq!(of_name, Some(Ok(Ok(0))));
    }
    #[test]
    fn a_control_is_waited_for_unless_it_was_there_all_along() {
        let none = || std::iter::empty::<&str>();
        let button = [("Button", "Done")];
        let mut awaited = Awaited::new("done", labels(button.into_iter()));
        assert!(!awaited.is_in(none(), button.into_iter()));
        assert!(awaited
            .missed("done")
            .ends_with("in its name: Done [Button]."));
        assert!(awaited.is_in(["All done"].into_iter(), button.into_iter()));
        // The step before has brought it.
        let mut awaited = Awaited::new("done", labels([("Button", "Export")].into_iter()));
        assert!(!awaited.is_in(none(), std::iter::empty()));
        assert!(awaited.missed("done").ends_with("within 5 seconds."));
        assert!(awaited.is_in(none(), button.into_iter()));
        // A link is a text.
        let link = [("Link", "Clip 1.mp4")];
        assert!(Awaited::new("clip", labels(link.into_iter())).is_in(none(), link.into_iter()));
    }
    fn steps(v: Value) -> Result<Vec<Step>, String> {
        let s: Vec<Step> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        validate(&s, false).map(|_| s)
    }

    #[test]
    fn one_call_waits_only_once_for_what_never_comes() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let patience = Patience::new(stop::count());
        patience.left.set(ms(40));
        let rounds = Cell::new(0);
        let round = |is_done| {
            rounds.set(rounds.get() + 1);
            sleep(ms(15));
            Ok(is_done)
        };
        patience.wait(|| round(true)).unwrap();
        assert!(rounds.take() == 1 && !patience.left.get().is_zero());
        patience.wait(|| round(false)).unwrap();
        assert!(rounds.take() > 0 && patience.left.get().is_zero());
        patience.wait(|| round(false)).unwrap();
        assert_eq!(rounds.take(), 0);
        // Nor after a stop.
        let stopped = Patience::new(stop::count().wrapping_add(1));
        assert!(stopped
            .wait(|| round(false))
            .unwrap_err()
            .contains("Stopped"));
        assert_eq!(rounds.take(), 0);
    }
    #[test]
    fn a_press_that_gave_a_file_is_never_followed_by_a_click() {
        for code in [-25204, -25205, -25206] {
            let mut looks = 0;
            let gone = Hands::needs_click(Press::of(code), true, || {
                looks += 1;
                looks > 3
            });
            assert_eq!(gone, Ok(false), "{code}");
            assert_eq!(
                Hands::needs_click(Press::of(code), true, || false),
                Err(code)
            );
        }
        assert_eq!(
            Hands::needs_click(Press::of(-25205), false, || false),
            Ok(true)
        );
        assert_eq!(
            Hands::needs_click(Press::of(-25204), false, || true),
            Err(-25204)
        );
        assert_eq!(Hands::needs_click(Press::of(0), true, || false), Ok(false));
    }

    #[test]
    fn a_window_that_opens_and_closes_within_the_steps_is_told() {
        let mut flashes = Flashes::default();
        let start = [1];
        flashes.after(0, &start, &[(1, "Book".into()), (7, "".into())]);
        flashes.after(1, &start, &[(1, "Book".into()), (7, "".into())]);
        flashes.after(2, &start, &[(1, "Book".into())]);
        let told = flashes.closed_again();
        assert_eq!(told.len(), 1);
        assert!(told[0].starts_with("Step 1 opened the window \"(no title)\""));
        assert!(told[0].contains("Steps 2 to 3 went to it"));
        // One that stays open is in the list of windows, not here.
        let mut stays = Flashes::default();
        stays.after(0, &start, &[(1, "Book".into()), (8, "Save".into())]);
        assert!(stays.closed_again().is_empty());
    }

    #[test]
    fn the_sheet_in_view_is_read_from_the_status_bar() {
        let texts = ["Default", "Sheet 2 of 3", "100%"];
        assert_eq!(sheet_in_view(texts.into_iter(), 3), Some(1));
        let texts = ["Sayfa 1 / 2"];
        assert_eq!(sheet_in_view(texts.into_iter(), 2), Some(0));
        // Another count, or a number out of range, is something else.
        assert_eq!(sheet_in_view(["Sheet 1 of 4"].into_iter(), 2), None);
        assert_eq!(sheet_in_view(["Sheet 3 of 2"].into_iter(), 2), None);
        assert_eq!(
            sheet_in_view(["100%", "Average: ; Sum: 0"].into_iter(), 2),
            None
        );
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
            {"menu":["File","Save"]},{"click":[1,2]},{"double_click":"notes.txt"},
            {"right_click":"notes.txt"},{"shift_click":[1,2]},{"cmd_click":"notes.txt"}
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
            json!([{"fill":{"Name":"two\ttabs"}}]),
            json!([{"fill":{"Name":"a\r\nb"}}]),
            json!([{"click":[1e9,2]}]),
            json!([{"press":"A","type":"B"}]),
        ] {
            assert!(steps(bad.clone()).is_err(), "{bad}");
        }
        assert!(steps(json!([{"fill":{"Note":"two\nlines"}}])).is_ok());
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
        let bar = [
            ("Button", "Replace"),
            ("TextField", "replace"),
            ("CheckBox", "Replace"),
            ("TextField", "Find"),
            ("TextField", "Find"),
        ];
        assert_eq!(field_named(&bar, "Replace"), "Replace#2");
        for unclear in ["Find", "Done", "Find#2", ""] {
            assert_eq!(field_named(&bar, unclear), unclear);
        }
        assert_eq!(pick_index(&names, "C#"), Ok(3));
        for bad in ["Save#3", "Save#0", "Gone", ""] {
            assert!(pick_index(&names, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn controls_without_a_name_are_reached_as_look_shows_them() {
        let kinds = [
            ("Bold", "Button"),
            ("", "PopUpButton"),
            ("", "TextField"),
            ("Paper", "PopUpButton"),
            ("", "PopUpButton"),
        ];
        let shown = [None, Some(1), None, None, Some(2)];
        assert_eq!(numbers(&kinds), shown, "only where there are several");
        for (query, index) in [
            ("[PopUpButton]#1", 1),
            ("[PopUpButton]#2", 4),
            ("[popupbutton]#2 (disabled)", 4),
            ("[PopUpButton]#2 = \"A4\"", 4),
            ("[PopUpButton]#2 = \"a] = \"#1\"", 4),
            (" [TextField] ", 2),
            ("[TextField]#1", 2),
            ("[TextField] (disabled) = \"x\"", 2),
        ] {
            assert_eq!(unnamed(&kinds, query), Some(Ok(index)), "{query}");
        }
        let error = unnamed(&kinds, "[PopUpButton] = \"A4\"")
            .unwrap()
            .unwrap_err();
        assert!(error.contains("Use \"[PopUpButton]#1\" to \"[PopUpButton]#2\""));
        for query in ["[PopUpButton]#3", "[TextField]#0", "[Button]", "[Link]#1"] {
            let error = unnamed(&kinds, query).unwrap().unwrap_err();
            assert!(is_missing(&error), "{query}: {error}");
        }
        // Another way to look for them comes first or last.
        for query in ["Paper [PopUpButton]", "Bold", "", "[", "[]", "[a b] c"] {
            assert_eq!(unnamed(&kinds, query), None, "{query}");
        }
    }

    #[test]
    fn a_control_without_a_name_does_not_get_around_the_question() {
        let risky =
            |role, name, text: &str| hides_risk(role, name, || vec!["1".into(), text.into()]);
        assert!(risky("Button", "", "Delete all"));
        assert!(!risky("Button", "", "Bold"));
        // Its name has been asked about, and these only open or take a text.
        assert!(!risky("Button", "Delete", "Delete"));
        for role in ["PopUpButton", "ComboBox", "TextField", "TextArea"] {
            assert!(!risky(role, "", "Delete"));
        }
    }

    fn shop() -> View {
        View {
            pages: vec![Some("https://shop.example/".into())],
            ..View::default()
        }
    }
    /// Hands in Chrome that reach nothing, as this process is never read.
    fn with_hands(view: View, asks: Asks, run: impl FnOnce(&mut Hands)) {
        let delete = control("AXButton", "Delete", None);
        with_focus(view, asks, &|| Some(delete.clone()), run);
    }
    fn control(role: &str, name: &str, text: Option<&str>) -> window::Element {
        window::Element {
            role: role.into(),
            name: name.into(),
            text: text.map(String::from),
            around: vec![Some("https://shop.example/".into())],
            is_whole: true,
            ..Default::default()
        }
    }
    /// The same with this in the focus and at every point.
    fn with_focus(
        view: View,
        asks: Asks,
        focus: &dyn Fn() -> Option<window::Element>,
        run: impl FnOnce(&mut Hands),
    ) {
        with_front(view, asks, focus, &|_| panic!("asked for the screen"), run);
    }
    /// The same with this answer when a step needs the front.
    fn with_front(
        view: View,
        asks: Asks,
        focus: &dyn Fn() -> Option<window::Element>,
        front: Front,
        run: impl FnOnce(&mut Hands),
    ) {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let shop = "https://shop.example/";
        let areas = window::Areas {
            frames: vec![Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
            }],
            is_all: true,
            ..Default::default()
        };
        let web = Web {
            pages: &|address| address == Some(shop),
            asks,
            view: &|| view.clone(),
            focus,
            at: &|_| focus(),
            areas: &|| Ok(areas.clone()),
            chosen: &|| window::Picked::Unknown,
            choice: RefCell::default(),
            clicked: Cell::default(),
            behind: Cell::new(true),
            typed: Cell::new(false),
            unasked: Cell::new(false),
            filled: Filled::default(),
            moves: Cell::new(true),
            begun: RefCell::default(),
        };
        run(&mut Hands {
            pid: std::process::id() as i32,
            web: Some(Rc::new(web)),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            number: None,
            pictured: None,
            meant: RefCell::default(),
            earlier: HashSet::new(),
            ticket: stop::count(),
            patience: &Patience::new(stop::count()),
            real: &Cell::new(false),
            front,
            sent: false,
            receivers: HashMap::new(),
            enigo: None,
            office: false,
            blind: false,
            glimpse: None,
            was_home: false,
        });
    }
    #[test]
    fn no_step_and_no_point_in_chrome_goes_without_the_check() {
        let shop = shop();
        let asking = View {
            asks: true,
            ..shop.clone()
        };
        let press: Step = serde_json::from_value(json!({"press": "OK"})).unwrap();
        // Steps take a `Begun` and points a `Spot`, which only the checks give.
        with_hands(asking, &|_| panic!("asked"), |hands| {
            assert_eq!(hands.begin(&press).err().as_deref(), Some(window::QUESTION));
            assert!(hands.page_point((50.0, 50.0)).is_err());
        });
        with_hands(shop, &|_| panic!("asked"), |hands| {
            assert!(hands.begin(&press).is_ok());
            assert_eq!(hands.page_point((50.0, 50.0)).unwrap().at(), (50.0, 50.0));
            assert_eq!(hands.page_point((5.0, 5.0)).unwrap_err(), window::FRAME);
            let own = hands.pid;
            for receiver in [own, 1] {
                let path = hands.page_path(&[(5.0, 5.0), (50.0, 50.0)], receiver);
                assert!(path.is_err());
            }
            hands.web = None;
            assert!(hands.page_point((5.0, 5.0)).is_ok());
        });
    }

    #[test]
    fn the_front_is_never_taken_without_a_yes() {
        let one = |v: Value| serde_json::from_value::<Step>(v).unwrap();
        let panel = View {
            panel: true,
            ..shop()
        };
        let drag = one(json!({"drag": [[50, 50], [60, 60]]}));
        for (view, step, need) in [
            (shop(), one(json!({"hover": [50, 50]})), Need::Hover),
            (shop(), drag, Need::Drag),
            (panel.clone(), one(json!({"key": "a"})), Need::Keys),
            (panel, one(json!({"type": "ab"})), Need::Keys),
        ] {
            let asked = RefCell::new(Vec::new());
            let says = Cell::new(false);
            let front = |need: Need| {
                asked.borrow_mut().push(need);
                match says.get() {
                    true => Ok(()),
                    false => Err("No.".to_string()),
                }
            };
            let focus = || Some(control("AXTextField", "Name", None));
            with_front(view, &|_| panic!("asked"), &focus, &front, |hands| {
                let run = |hands: &mut Hands| {
                    let begun = hands.begin(&step)?;
                    hands.step(&mut Window::default(), &step, &begun)
                };
                assert_eq!(hands.front().err().as_deref(), Some(NO_YES));
                assert_eq!(run(hands).unwrap_err(), "No.", "{step:?}");
                let is_behind = |hands: &Hands| hands.web.as_ref().unwrap().behind.get();
                assert!(!hands.real.get() && !hands.sent && is_behind(hands));
                assert_eq!(*asked.borrow(), [need]);
                // This process never comes to the front, so nothing is sent here.
                says.set(true);
                let error = run(hands).unwrap_err();
                assert!(error != "No." && error != NO_YES, "{error}");
                assert!(hands.real.get() && !hands.sent && !is_behind(hands));
                // The rest of the steps are not asked about again.
                run(hands).unwrap_err();
                assert_eq!(*asked.borrow(), [need, need]);
            });
        }
    }

    #[test]
    fn a_stop_while_the_front_is_asked_for_ends_the_step() {
        let front = |_: Need| {
            stop::stop();
            Ok(())
        };
        with_front(shop(), &|_| panic!("asked"), &|| None, &front, |hands| {
            let error = hands.take_front(Need::Drag).unwrap_err();
            assert_eq!(error, "Stopped by the user.");
            assert!(!hands.real.get());
        });
    }

    #[test]
    fn a_new_tab_is_told_and_does_not_count_as_silent() {
        let window = |new_tab| {
            let mut window = Window::default();
            window.new_tab = new_tab;
            window
        };
        assert!(is_silent(&window(false), true) && !is_silent(&window(true), true));
        let told = |new_tab| describe(0, &window(new_tab), false, Instant::now());
        assert_eq!(told(true)["new_tab"], json!(window::NEW_TAB));
        assert_eq!(told(false).get("new_tab"), None);
    }

    #[test]
    fn a_question_opens_only_when_the_keyboard_is_free() {
        let shop = shop();
        let is_free = Cell::new(false);
        let asks = |_: &window::Wish| match is_free.get() {
            true => Ok(()),
            false => Err("The keyboard was still held.".to_string()),
        };
        with_hands(shop, &asks, |hands| {
            let key = Pressed::of_keys(&keys::parse("return").unwrap());
            let element = hands.page_key(key, || is_free.set(true)).unwrap();
            assert_eq!(element.unwrap().name, "Delete");
            // Without a question it stays.
            is_free.set(false);
            let key = Pressed::of_keys(&keys::parse("a").unwrap());
            let element = hands.page_key(key, || is_free.set(true)).unwrap();
            assert!(element.is_none() && !is_free.get());
        });
    }

    #[test]
    fn a_point_is_looked_at_once_more_right_before_the_real_button() {
        let has_frame = Cell::new(false);
        let at = || {
            let mut there = control("AXGroup", "", None);
            if has_frame.get() {
                there.around.insert(0, Some("https://bank.example/".into()));
            }
            Some(there)
        };
        with_focus(shop(), &|_| panic!("asked"), &at, |hands| {
            hands.page_point((50.0, 50.0)).unwrap();
            // This process never comes to the front, so nothing is sent here.
            let looked = hands.page_point((50.0, 50.0)).map(drop);
            let error = hands.may_press(looked, 1).unwrap_err();
            assert!(error != window::FRAME && !hands.sent);
            has_frame.set(true);
            let looked = hands.page_point((50.0, 50.0)).map(drop);
            let error = hands.may_press(looked, 1).unwrap_err();
            assert_eq!(error, window::FRAME);
        });
    }

    #[test]
    fn a_refusal_before_the_second_press_tells_that_the_first_was_sent() {
        let frame = || {
            let mut there = control("AXGroup", "", None);
            there.around.insert(0, Some("https://bank.example/".into()));
            Some(there)
        };
        with_focus(shop(), &|_| panic!("asked"), &frame, |hands| {
            let looked = hands.page_point((50.0, 50.0)).map(drop);
            let error = hands.may_press(looked, 2).unwrap_err();
            assert!(error.starts_with(HALF), "{error}");
            assert!(error.contains("so nothing more was sent."), "{error}");
            // Outside of the web the text stays as it is.
            hands.web.take();
            assert_eq!(
                hands.refused(2, "Nothing was sent.".into()),
                "Nothing was sent."
            );
        });
        assert_eq!(
            instead(HALF, "Another site."),
            format!("{HALF}Another site.")
        );
        assert_eq!(instead("It broke.", "Another site."), "Another site.");
    }

    #[test]
    fn nothing_is_sent_after_a_stop_while_the_page_was_looked_at() {
        let shown = |address: &str| vec![Some(address.to_string())];
        // The bars wait for a page that loads, and the user stops meanwhile.
        let looks = Cell::new(0);
        let bars = |role: &str, text| {
            let look = looks.replace(looks.get() + 1);
            if look == 1 {
                stop::stop();
            }
            let is_old = look < 3;
            Some(window::Element {
                around: vec![],
                outside: shown(["https://shop.example/", "https://bank.example/"][is_old as usize]),
                ..control(role, "", text)
            })
        };
        let bar = || bars("AXTextField", Some("x"));
        let stopped = |focus: &dyn Fn() -> _, sends: &dyn Fn(&Hands) -> Result<(), String>| {
            looks.set(0);
            with_focus(shop(), &|_| panic!("asked"), focus, |hands| {
                assert_eq!(sends(hands).unwrap_err(), "Stopped by the user.");
            });
        };
        let escape = || Pressed::of_keys(&keys::parse("escape").unwrap());
        stopped(&bar, &|hands| hands.page_key(escape(), || {}).map(drop));
        let button = || bars("AXButton", None);
        stopped(&button, &|hands| hands.page_point((50.0, 50.0)).map(drop));
        // Behind the yes to a question it is looked at once more.
        let expected = control("AXTextField", "", Some("x"));
        let expected = window::Element {
            around: vec![],
            ..expected
        };
        stopped(&bar, &|hands| hands.page_still(&expected));
        stopped(&bar, &|hands| hands.page_writes("x"));
        // Between two letters there is only a short look.
        let field = || control("AXTextField", "Name", Some("Ada"));
        let left = || {
            stop::stop();
            Some(field())
        };
        stopped(&left, &|hands| {
            let web = hands.web.as_ref().unwrap();
            web.begun.replace(Some(field()));
            hands.page_letters()()
        });
        // A drag only goes from page to page, which does not wait.
        let page = || {
            stop::stop();
            Some(window::Element {
                page: Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 100.0,
                }),
                ..control("AXButton", "", None)
            })
        };
        stopped(&page, &|hands| {
            let path = hands.page_path(&[(20.0, 20.0), (50.0, 50.0)], hands.pid);
            path.map(drop)
        });
        stopped(&|| None, &|hands| {
            stop::stop();
            hands.page_free()
        });
    }

    #[test]
    fn a_return_the_user_was_not_asked_about_is_asked_for_when_it_comes() {
        let asked = RefCell::new(Vec::new());
        let asks = |wish: &window::Wish| {
            asked.borrow_mut().push(wish.clone());
            Ok(())
        };
        // It was taken for one in the address bar, but the page has the keyboard.
        let field = control("AXTextField", "Message", Some("I quit"));
        let enter: Step = serde_json::from_value(json!({"key": "return"})).unwrap();
        with_focus(shop(), &asks, &|| Some(field.clone()), |hands| {
            hands.web.as_ref().unwrap().typed.set(true);
            for (step, questions) in [(&enter, 0), (&Step::Open, 1), (&enter, 1)] {
                hands.begin(step).unwrap();
                let key = Pressed::of_keys(&keys::parse("return").unwrap());
                hands.page_key(key, || {}).unwrap();
                assert_eq!(asked.borrow().len(), questions, "{step:?}");
            }
        });
        assert_eq!(asked.into_inner(), [window::Wish::Return("Message".into())]);
    }

    #[test]
    fn every_letter_looks_where_the_keyboard_is() {
        let field = || control("AXTextField", "Name", Some("Ada"));
        let foreign = || window::Element {
            around: ["https://bank.example/", "https://shop.example/"]
                .map(|a| Some(a.into()))
                .into(),
            ..field()
        };
        let now = RefCell::new(field());
        let focus = || Some(now.borrow().clone());
        with_focus(shop(), &|_| panic!("asked"), &focus, |hands| {
            let goes_on = hands.page_letters();
            assert!(goes_on().is_err(), "nothing was decided");
            hands.page_writes("ab").unwrap();
            goes_on().unwrap();
            goes_on().unwrap();
            now.replace(foreign());
            assert!(goes_on().is_err());
            // Also the first letter of a later part of the text.
            now.replace(field());
            hands.page_writes("cd").unwrap();
            let goes_on = hands.page_letters();
            now.replace(foreign());
            assert!(goes_on().is_err());
            // Space would press the button that has the keyboard since the decision.
            now.replace(field());
            let text = Pressed::of_text("e f");
            assert!(hands.page_key(text, || {}).unwrap().is_none());
            let goes_on = hands.page_letters();
            now.replace(control("AXButton", "Delete", None));
            assert!(goes_on().is_err());
            // Letters for a control that is no field: it was the last one decided about.
            let letters = Pressed::of_text("ab");
            assert!(hands.page_key(letters, || {}).unwrap().is_none());
            hands.page_letters()().unwrap();
            hands.web = None;
            hands.page_letters()().unwrap();
        });
    }

    #[test]
    fn a_letter_waits_for_what_the_page_does_with_the_one_before() {
        // The page is told to have moved the keyboard some time after a letter.
        let sent = Cell::new(Instant::now());
        let focus = || {
            let has_moved = sent.get().elapsed() >= window::LETTER / 2;
            let text = (!has_moved).then_some("Ada");
            Some(control("AXTextField", "Name", text))
        };
        with_focus(shop(), &|_| panic!("asked"), &focus, |hands| {
            let web = hands.web.clone().unwrap();
            web.begun
                .replace(Some(control("AXTextField", "Name", Some("Ad"))));
            sent.set(Instant::now());
            assert!(hands.page_letters()().is_err());
        });
    }

    #[test]
    fn a_quoted_text_stays_in_its_place() {
        let marks = "a\u{301}\u{302}\u{303}\u{304}b\u{301}";
        assert_eq!(quoted(marks, 80), "a\u{301}\u{302}b\u{301}");
        assert_eq!(quoted("aʺb˝c״d〃e❠fˮg”h", 80), "a'b'c'd'e'f'g'h");
        assert_eq!(quoted("a\u{2800}\u{34f}\u{fe0f}b", 80), "ab");
        // Ordinary texts stay as they are.
        for text in [
            "Şu an “iyi”".replace(['“', '”'], "'"),
            "नमस्ते हिन्दी".into(),
            "שָׁלוֹם".into(),
        ] {
            assert_eq!(quoted(&text, 80), text);
        }
    }
}
