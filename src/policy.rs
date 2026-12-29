//! What the tools may never touch, and what needs the user's yes each time.
use crate::{
    chrome::sites::{site_shown, web, Site},
    hands::{is_accent, is_invisible, quoted, Names, Place, Step},
    keys::{self, Named},
};
use objc2::rc::autoreleasepool;
use objc2_foundation::NSString;
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};
use url::{form_urlencoded, Url};

/// Bundle identifiers, matched as lower-case prefixes: anything that can run
/// commands, holds secrets, changes permissions, or could approve itself.
const BLOCKED: &[&str] = &[
    "io.github.emehmet.cursorious",
    "com.anthropic",
    "com.openai",
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp",
    "com.github.wez",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "co.zeit.hyper",
    "com.todesktop",
    "com.microsoft.vscode",
    "com.vscodium",
    "com.exafunction.windsurf",
    "com.google.antigravity",
    "com.google.android.studio",
    "com.jetbrains",
    "com.sublimetext",
    "dev.zed",
    "com.apple.dt",
    "com.apple.scripteditor",
    "com.apple.automator",
    "com.apple.shortcuts",
    "com.apple.systempreferences",
    "com.apple.systemsettings",
    "com.apple.keychainaccess",
    "com.apple.passwords",
    "com.apple.securityagent",
    "com.apple.activitymonitor",
    "com.raycast",
    "com.runningwithcrayons.alfred",
    "com.1password",
    "com.agilebits",
    "com.bitwarden",
    "org.keepassxc",
    "com.lastpass",
    "com.dashlane",
];

pub fn is_blocked(bundle: &str) -> bool {
    let bundle = bundle.to_lowercase();
    // Without an identifier an application cannot be checked.
    bundle.is_empty() || BLOCKED.iter().any(|b| bundle.starts_with(b))
}

/// English and Turkish words on controls that send, spend, publish or destroy.
/// Partly from OpenDive's list.
const RISKY_WORDS: &[&str] = &[
    "send",
    "delete",
    "remove",
    "pay",
    "purchase",
    "buy",
    "checkout",
    "submit",
    "erase",
    "wipe",
    "destroy",
    "uninstall",
    "transfer",
    "publish",
    "post",
    "share",
    "shutdown",
    "restart",
    "reset",
    "overwrite",
    "replace",
    "unlock",
    "allow",
    "authorize",
    "approve",
    "trust",
    "install",
    "gönder",
    "sil",
    "kaldır",
    "öde",
    "ödeme",
    "havale",
    "yayınla",
    "paylaş",
    "sıfırla",
    "onayla",
    "izin",
    "yükle",
    "boşalt",
];
const RISKY_PHRASES: &[&str] = &[
    "satın al",
    "place order",
    "confirm order",
    "empty trash",
    "to trash",
    "to bin",
    "çöpe ",
    // As Finder writes it, and without the apostrophe.
    "çöp sepeti'ne",
    "çöp sepeti'ni",
    "çöp sepetine",
    "çöp kutusu'na",
    "çöp kutusuna",
    "sign out",
    "log out",
    "çıkış yap",
    "don't save",
    "kaydetme",
    // Chrome's viewer for a PDF uploads it with this.
    "save to google drive",
    "save to drive",
    "drive'a kaydet",
];

pub fn is_risky_name(name: &str) -> bool {
    let name = name
        .replace('İ', "i")
        .replace('’', "'")
        .to_lowercase()
        .replace('\u{307}', "");
    // Refusing a request is never the risky answer.
    if ["don't allow", "izin verme"].contains(&name.trim()) {
        return false;
    }
    name.split(|c: char| !c.is_alphanumeric())
        .any(|w| RISKY_WORDS.contains(&w))
        || RISKY_PHRASES.iter().any(|p| name.contains(p))
}

/// Shortcuts that quit, send, delete or leave the approved application.
fn is_risky_key(combo: &str, text_focused: bool, typed_before: bool) -> bool {
    let Ok(keys) = keys::parse(combo) else {
        return true;
    };
    let command = keys.contains(&Named::Command);
    match keys.last() {
        Some(Named::Return) => keys.len() > 1 || text_focused || typed_before,
        Some(Named::Backspace | Named::Delete) => command,
        Some(Named::Char('q')) => command,
        Some(Named::Space | Named::Tab) => command || keys.contains(&Named::Control),
        _ => false,
    }
}

/// The steps that need a yes, worded for the user. Empty means routine.
pub fn risky_steps(steps: &[Step], text_focused: bool) -> Vec<String> {
    let mut typed = false;
    let mut found = Vec::new();
    for step in steps {
        match step {
            Step::Press(names) => {
                let names: &[String] = match names {
                    Names::One(n) => std::slice::from_ref(n),
                    Names::Many(n) => n,
                };
                found.extend(
                    names
                        .iter()
                        .filter(|n| is_risky_name(n))
                        .map(|n| format!("press “{n}”")),
                );
            }
            Step::Type(text) => {
                // A line break is typed as Return, which may send a message.
                if text.contains('\n') {
                    found.push("press return".into());
                }
                typed = true;
            }
            Step::TypeRing(_) | Step::Fill(_) => typed = true,
            Step::Click(Place::Name(n))
            | Step::DoubleClick(Place::Name(n))
            | Step::ShiftClick(Place::Name(n))
            | Step::CmdClick(Place::Name(n))
                if is_risky_name(n) =>
            {
                found.push(format!("click “{n}”"));
            }
            Step::Menu(path) => {
                let item = path.last().map(String::as_str).unwrap_or_default();
                let leaves = ["quit", "çık"];
                if is_risky_name(item) || leaves.iter().any(|w| item.to_lowercase().contains(w)) {
                    found.push(format!("choose “{}”", path.join(" > ")));
                }
            }
            Step::Key(k) if is_risky_key(k, text_focused, typed) => {
                found.push(format!("press {k}"));
            }
            _ => {}
        }
    }
    found
}

// ------------------------------------------------------ elements of a page

/// What a step in a tab of Chrome reaches, as the extension reports it. All but
/// `site` comes from the page, which may want to hide what a step does.
/// A field that is missing gets the value of `default`.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Element {
    pub role: String,
    pub name: String,
    /// What is written in it. Never what somebody has typed, so it is empty for
    /// fields, contenteditable among them.
    pub text: String,
    /// The beginning of what is written in the row of a list or a table around it.
    pub row: Option<String>,
    /// Buttons, links and labels around it: role and name.
    pub around: Vec<(String, String)>,
    pub site: String,
    /// It is a button that sends a form.
    pub submits: bool,
    /// It belongs to a search form that is sent with GET.
    pub search: bool,
    pub secret: bool,
    /// There is a secret field in the same form.
    pub secret_form: bool,
    /// An input that takes text, a textarea or contenteditable, by the DOM. Never
    /// by its role alone, which a page can give to anything.
    pub editable: bool,
    pub canvas: bool,
    /// The whole address, as Chrome would open it.
    pub href: Option<String>,
    pub download: bool,
    /// Where a press or Return sends the form, if that is another address.
    pub action: Option<String>,
}

/// Stands for a text that did not come.
const UNREAD: &str = "\u{fffd}";

impl Default for Element {
    /// Whatever makes `judge` more careful. Nobody can press such an element.
    fn default() -> Self {
        Self {
            role: String::new(),
            name: UNREAD.into(),
            text: UNREAD.into(),
            row: None,
            around: vec![(String::new(), UNREAD.into())],
            site: String::new(),
            submits: true,
            search: false,
            secret: true,
            secret_form: true,
            editable: false,
            canvas: true,
            href: Some(String::new()),
            download: true,
            action: Some(String::new()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Act<'a> {
    Press,
    PressTwice,
    Key(&'a str),
    Type(&'a str),
    /// An option of a list.
    Choose(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Go,
    /// Needs a yes, worded for the user.
    Ask(String),
    /// The same, but one yes is enough for a call.
    AskOncePerCall(String),
    /// Is not done at all, worded for the agent.
    Refuse(String),
}

const NOTHING: &str = "Nothing that can be used was found there. Look again.";
const UNKNOWN: &str =
    "What is there cannot be read, so it is not used. Look again, or leave it to the user.";
const SECRET: &str = "Passwords, codes and cards are left to the user. Ask them to fill this in.";
const NO_FIELD: &str = "The keyboard is not in a text field, and the page could take this as a shortcut. Press a text field first, or use fill.";
const NO_LIST: &str = "This is no list with options. Press it instead.";
const CONTROL: &str = "Text cannot contain tabs or other control characters. Use a key step for tab, and type the rest after it.";
const CLIPBOARD: &str = "The clipboard belongs to the user. Use type or fill for text.";
const NO_SHORTCUT: &str = "This key is not available in a tab. With cmd only a, z, shift+z, b, i, u and the arrows are. Use go for another page.";
const RETURN_ALONE: &str = "Press return without other keys here.";
const NO_ADDRESS: &str =
    "The address of this link cannot be read, so it is not opened. Leave it to the user.";
const NO_WEB: &str = "This link does not open a page of the web. Leave it to the user.";

/// Whether a step may reach this element of a page.
pub fn judge(element: Option<&Element>, act: &Act) -> Verdict {
    weigh(element, act).unwrap_or_else(Verdict::Refuse)
}

/// The question for something whose name could tell a secret.
pub fn unnamed(element: &Element, act: &Act) -> String {
    let what = match act {
        Act::Press => "press".into(),
        Act::PressTwice => "press twice".into(),
        Act::Key(combo) => format!("press {combo} on"),
        Act::Type(_) => "type into".into(),
        Act::Choose(option) => format!("choose “{}” in", shown(option)),
    };
    let site = Site::of(&element.site).map_or("this page".into(), |site| site_shown(&site));
    format!("{what} something with a name that cannot be shown on {site} (it may hold a secret)")
}

/// For `go` and `new`, and for pop-ups, on allowed sites too.
pub fn judge_address(url: &Url) -> Verdict {
    match (web(url.as_str()), address_word(url)) {
        (Err(why), _) => Verdict::Refuse(why),
        (Ok(_), None) => Verdict::Go,
        (Ok(url), Some(word)) => {
            let site = site_shown(&Site::from(&url));
            Verdict::Ask(format!("open an address with “{word}” on {site}"))
        }
    }
}

/// The error is the reason for a refusal.
fn weigh(element: Option<&Element>, act: &Act) -> Result<Verdict, String> {
    let stroke = match act {
        Act::Key(combo) => stroke(combo)?,
        Act::Type(text) if text.chars().any(|c| c.is_control() && !is_break(c)) => {
            return Err(CONTROL.into());
        }
        // Return is typed for a line break.
        Act::Type(text) if text.contains(is_break) => Stroke::Return {
            alone: false,
            typed: text.chars().filter(|&c| is_break(c)).count(),
        },
        Act::Type(_) => Stroke::Edit,
        Act::Press | Act::PressTwice | Act::Choose(_) => Stroke::None,
    };
    if stroke == Stroke::Pass {
        return Ok(Verdict::Go);
    }
    let element = element.ok_or(NOTHING)?;
    if !element.is_known() {
        return Err(UNKNOWN.into());
    }
    let site = Site::of(&element.site).map_err(|_| UNKNOWN)?;
    let site = site_shown(&site);
    let fills = matches!(act, Act::Type(_) | Act::Choose(_));
    if element.secret && (fills || matches!(stroke, Stroke::Edit | Stroke::Space)) {
        return Err(SECRET.into());
    }
    let is_open = element.takes_text() || element.canvas;
    let is_focused = element.editable || element.canvas;
    match stroke {
        Stroke::Edit if !is_open => Err(NO_FIELD.into()),
        Stroke::Edit if element.canvas => Ok(drawing(&site)),
        Stroke::Pass | Stroke::Edit => Ok(Verdict::Go),
        Stroke::Return { .. } if matches!(act, Act::Type(_)) && !is_open => Err(NO_FIELD.into()),
        Stroke::Return { alone, typed } if is_focused => element.takes_return(alone, typed, &site),
        Stroke::Return { alone: false, .. } => Err(RETURN_ALONE.into()),
        Stroke::Return { typed, .. } => element.reached(By::Return { typed }, &site),
        Stroke::Space if element.is_plain_field() => Ok(Verdict::Go),
        Stroke::Space => element.reached(By::Space, &site),
        Stroke::None => match act {
            Act::Choose(option) => element.chosen(option, &site),
            Act::PressTwice => element.reached(By::Twice, &site),
            _ => element.reached(By::Press, &site),
        },
    }
}

pub fn is_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}
fn drawing(site: &str) -> Verdict {
    Verdict::AskOncePerCall(format!(
        "work in a drawing area on {site}, where nobody can check what a step does"
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum Stroke {
    /// No key at all.
    None,
    /// Does nothing by itself, wherever the keyboard is.
    Pass,
    /// `typed`: how often it stands in a text, or 0 for the key alone.
    Return {
        alone: bool,
        typed: usize,
    },
    Space,
    /// Changes a text or what is selected in it.
    Edit,
}
fn stroke(combo: &str) -> Result<Stroke, String> {
    use Named::*;
    let keys = keys::parse(combo)?;
    let (last, held) = keys.split_last().ok_or(NO_SHORTCUT)?;
    let has = |key| held.contains(&key);
    if has(Command) || has(Control) {
        return match last {
            Char('c' | 'x' | 'v') => Err(CLIPBOARD.into()),
            _ if has(Option) || (has(Command) && has(Control)) => Err(NO_SHORTCUT.into()),
            Char('a' | 'b' | 'i' | 'u') if !has(Shift) => Ok(Stroke::Edit),
            Char('z') | Up | Down | Left | Right => Ok(Stroke::Edit),
            _ => Err(NO_SHORTCUT.into()),
        };
    }
    match last {
        Return => Ok(Stroke::Return {
            alone: held.is_empty(),
            typed: 0,
        }),
        Tab if !has(Option) => Ok(Stroke::Pass),
        Escape if held.is_empty() => Ok(Stroke::Pass),
        // With shift it presses just the same.
        Space if !has(Option) => Ok(Stroke::Space),
        Backspace | Delete => Ok(Stroke::Edit),
        Up | Down | Left | Right | PageUp | PageDown | Home | End => match held.is_empty() {
            true => Ok(Stroke::Pass),
            false => Ok(Stroke::Edit),
        },
        Char(_) if !has(Option) => Ok(Stroke::Edit),
        _ => Err(NO_SHORTCUT.into()),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum By {
    Press,
    Twice,
    Return { typed: usize },
    Space,
}
impl By {
    fn is_press(self) -> bool {
        matches!(self, By::Press | By::Twice)
    }
    fn is_return(self) -> bool {
        matches!(self, By::Return { .. })
    }
    /// What the user is asked, before and after what it is done to.
    fn words(self, is_field: bool) -> (&'static str, String) {
        match self {
            By::Return { typed: 0 } if is_field => ("press return in", String::new()),
            By::Return { typed: 0 } | By::Press | By::Space => ("press", String::new()),
            By::Twice => ("press", " twice".into()),
            By::Return { typed: 1 } => ("type into", " and press return".into()),
            By::Return { typed } => ("type into", format!(" and press return {typed} times")),
        }
    }
}

impl Element {
    fn is_known(&self) -> bool {
        let mut texts = self.around.iter().map(|(_, name)| name);
        !self.role.is_empty()
            && ![&self.name, &self.text].iter().any(|text| *text == UNREAD)
            && !texts.any(|text| text == UNREAD)
    }
    fn is_field(&self) -> bool {
        ["TextField", "TextArea", "ComboBox"].contains(&self.role.as_str())
    }
    /// The keyboard writes there. With a highlighted item it still is in a field,
    /// but in a check box or a button letters are shortcuts of the page.
    fn takes_text(&self) -> bool {
        let is_item = ["option", "menuitem", "treeitem"]
            .iter()
            .any(|role| self.role.eq_ignore_ascii_case(role));
        self.editable && (self.is_field() || is_item)
    }
    /// A press or a space reaches nothing but the field.
    fn is_plain_field(&self) -> bool {
        let presses = ["button", "link", "menuitem", "option"];
        let is_inside = self.around.iter().any(|(role, _)| {
            let mut roles = presses.iter();
            roles.any(|one| role.eq_ignore_ascii_case(one))
        });
        self.editable && self.is_field() && !self.canvas && !is_inside
    }
    /// What it is called and what is seen of it, unless `main` says so already.
    fn also(&self, main: &str) -> Vec<String> {
        let texts = [("its name is", &self.name), ("it shows", &self.text)];
        let others = texts.into_iter().filter(|(_, text)| {
            let text = shown(text);
            !text.is_empty() && !main.contains(&text)
        });
        others
            .map(|(what, text)| format!("{what} “{}”", brief(text)))
            .collect()
    }
    fn names(&self) -> impl Iterator<Item = &str> {
        self.around.iter().map(|(_, name)| name.as_str())
    }

    /// Return and Space press what has the keyboard.
    fn reached(&self, by: By, site: &str) -> Result<Verdict, String> {
        let mut notes = Vec::new();
        if let Some(href) = &self.href {
            notes.extend(leads(href, self.download)?);
        }
        let sends = self.submits || (by.is_return() && self.editable);
        if let (Some(action), true) = (&self.action, sends) {
            notes.extend(leads(action, false)?);
        }

        // A press there only moves the keyboard, so what it is for does not matter.
        let only_focus = by.is_press()
            && self.is_plain_field()
            && self.href.is_none()
            && !(self.submits || self.download);
        let parts: Vec<&str> = match only_focus {
            true => {
                let others = self.around.iter().filter(|(role, _)| role != "Label");
                let others = others.map(|(_, name)| name.as_str());
                std::iter::once(self.text.as_str()).chain(others).collect()
            }
            false => [self.name.as_str(), &self.text]
                .into_iter()
                .chain(self.names())
                .collect(),
        };
        let returns = by.is_return() && self.is_field();
        let (verb, tail) = by.words(returns);
        // Only a press is asked about once. For more the question has to stay the same.
        let row = self.row.as_deref().filter(|_| by.is_press()).map(brief);
        let row = row.filter(|row| !row.is_empty());
        let ask = |what: &str, notes: &[String]| {
            let row = row.iter().map(|row| format!("in the row “{row}”"));
            let notes: Vec<String> = row.chain(notes.iter().cloned()).collect();
            let notes = match notes.is_empty() {
                true => String::new(),
                false => format!(" ({})", notes.join(", ")),
            };
            Ok(Verdict::Ask(format!(
                "{verb} {what} on {site}{tail}{notes}"
            )))
        };
        if let Some((part, note)) = risky_part(&parts) {
            notes.splice(..0, note.into_iter().chain(self.also(&part)));
            return ask(&format!("“{part}”"), &notes);
        }
        if only_focus {
            return Ok(Verdict::Go);
        }

        if self.submits && !self.search {
            notes.push("sends a form".into());
        }
        if self.secret_form {
            notes.push("in a form with a password, code or card".into());
        }
        if self.download {
            notes.push("downloads a file".into());
        }
        let sends = ["CheckBox", "RadioButton", "PopUpButton", "Slider"];
        if by.is_return()
            && !self.editable
            && (self.is_field() || sends.contains(&self.role.as_str()))
        {
            notes.push("may send a form".into());
        }
        if self.canvas && notes.is_empty() {
            return Ok(drawing(site));
        }
        let named = parts.iter().find(|part| is_named(part));
        if let (Some(_), true) = (named, notes.is_empty()) {
            return Ok(Verdict::Go);
        }
        let seen = || parts.iter().find(|part| !shown(part).is_empty());
        let main = named.or_else(seen).map(|part| shown(part));
        notes.splice(..0, self.also(main.as_deref().unwrap_or_default()));
        let what = match (main, returns) {
            (Some(part), _) => format!("“{part}”"),
            (None, true) => "a text field".into(),
            (None, false) => "something without a name".into(),
        };
        // A sign alone, such as a cross.
        if named.is_none() && what.starts_with('“') {
            notes.push("it has no name".into());
        }
        ask(&what, &notes)
    }

    /// `alone`: nothing is held with it, and nothing is typed before it.
    fn takes_return(&self, alone: bool, typed: usize, site: &str) -> Result<Verdict, String> {
        let by = By::Return { typed };
        match self.reached(by, site)? {
            Verdict::Go if !(alone && self.search && !self.secret) => {
                let what = shown(&self.name);
                let what = match what.is_empty() {
                    true => "a text field".into(),
                    false => format!("“{what}”"),
                };
                let (verb, tail) = by.words(true);
                Ok(Verdict::Ask(format!("{verb} {what} on {site}{tail}")))
            }
            verdict => Ok(verdict),
        }
    }

    /// Its text is not judged, as it consists of all options.
    fn chosen(&self, option: &str, site: &str) -> Result<Verdict, String> {
        let is_list = ["popupbutton", "combobox", "listbox"]
            .iter()
            .any(|role| self.role.eq_ignore_ascii_case(role));
        if !is_list || self.canvas {
            return Err(NO_LIST.into());
        }
        let parts: Vec<&str> = [option, &self.name]
            .into_iter()
            .chain(self.names())
            .collect();
        let what = match shown(option) {
            what if what.is_empty() => "an option without a name".into(),
            what => format!("“{what}”"),
        };
        let (place, note) = match risky_part(&parts) {
            Some((part, note)) if part == shown(option) => (String::new(), note),
            Some((part, note)) => (format!(" in “{part}”"), note),
            None if self.submits => (String::new(), Some("sends a form".into())),
            None if !is_named(option) => (String::new(), None),
            None => return Ok(Verdict::Go),
        };
        let note = note.map_or(String::new(), |note| format!(" ({note})"));
        Ok(Verdict::Ask(format!(
            "choose {what}{place} on {site}{note}"
        )))
    }
}

/// What the user should know of the address of a link.
fn leads(href: &str, download: bool) -> Result<Option<String>, String> {
    let url = Url::parse(href).map_err(|_| NO_ADDRESS)?;
    match url.scheme() {
        "http" | "https" => {
            web(href)?;
            Ok(address_word(&url).map(|word| format!("its address says “{word}”")))
        }
        // Many pages make buttons out of links with a script that does nothing.
        "javascript" => {
            let script = url.as_str().trim_start_matches("javascript:");
            let is_empty = ["", "void(0)"].contains(&script.trim_end_matches(';'));
            Ok((!is_empty).then(|| "runs a script".into()))
        }
        // How pages hand over a file they have made themselves.
        "data" | "blob" if download => Ok(None),
        _ => Err(NO_WEB.into()),
    }
}

/// Words in addresses that do something as soon as they are opened.
const ADDRESS_WORDS: &[&str] = &[
    "logout",
    "signout",
    "logoff",
    "logoutall",
    "delete",
    "deleteall",
    "destroy",
    "remove",
    "trash",
    "unsubscribe",
    "sil",
    "cikis",
    "çıkış",
];
/// More bytes than any of them has.
const LONGEST_WORD: usize = 12;
/// What stands behind these is looked for, and not done.
const SEARCH_KEYS: &[&str] = &[
    "q",
    "query",
    "search",
    "s",
    "text",
    "keyword",
    "arama",
    "search_query",
    "k",
    "as_q",
];

/// Only the beginning and the end of a part count, so that an article about how
/// to delete files does not.
fn address_word(url: &Url) -> Option<&'static str> {
    let is_part = |c: char| c.is_alphanumeric() || "-_ ".contains(c);
    let find = |text: &str| text.split(|c| !is_part(c)).find_map(says_word);
    let places = [
        (Some(url.path()), false),
        (url.query(), true),
        // Behind this stand words that Chrome marks in the page.
        (url.fragment().and_then(|f| f.split(":~:").next()), true),
    ];
    places.into_iter().find_map(|(place, has_keys)| {
        let kept = |text: &str| match has_keys {
            true => without_searches(text),
            false => text.to_string(),
        };
        let mut text = kept(place?);
        // An address inside another one is encoded more than once.
        (0..3).find_map(|_| {
            let pairs = form_urlencoded::parse(text.as_bytes());
            let decoded: Vec<_> = pairs.flat_map(|(key, value)| [key, value]).collect();
            let decoded = kept(&decoded.join("&"));
            text = decoded;
            find(&text)
        })
    })
}

/// "delete", "delete-account", "doDelete" and "Log-Out", but not "deleted".
fn says_word(part: &str) -> Option<&'static str> {
    let mut pieces = vec![String::new()];
    let mut was_small = false;
    for c in part.chars() {
        if !c.is_alphanumeric() || (was_small && c.is_uppercase()) {
            pieces.push(String::new());
        }
        was_small = c.is_lowercase();
        let c = c.to_lowercase().filter(|c| c.is_alphanumeric());
        pieces.last_mut()?.extend(c);
    }
    pieces.retain(|piece| !piece.is_empty());
    if pieces.first()? == "undo" {
        return None;
    }
    let find = |pieces: &mut dyn Iterator<Item = &String>, is_end: bool| {
        let mut read = String::new();
        for piece in pieces {
            read = match is_end {
                true => format!("{piece}{read}"),
                false => format!("{read}{piece}"),
            };
            if read.len() > LONGEST_WORD {
                break;
            }
            let word = ADDRESS_WORDS.iter().find(|word| **word == read);
            if word.is_some() {
                return word.copied();
            }
        }
        None
    };
    find(&mut pieces.iter(), false).or_else(|| find(&mut pieces.iter().rev(), true))
}

/// Nobody searches for "/logout".
fn is_path(value: &str) -> bool {
    let mut value = value.to_string();
    (0..3).any(|_| {
        let decoded = form_urlencoded::parse(value.as_bytes()).next();
        let decoded = decoded.map_or(String::new(), |(first, _)| first.into_owned());
        value = decoded;
        value.trim_start().starts_with('/')
    })
}
/// Before anything is decoded, or a value could end too early or too late.
fn without_searches(text: &str) -> String {
    let is_search = |pair: &&str| {
        let (key, value) = pair.split_once('=').unwrap_or_default();
        SEARCH_KEYS.iter().any(|one| key.eq_ignore_ascii_case(one)) && !is_path(value)
    };
    let pairs = text.split(['?', '&', '#', ';']);
    let pairs: Vec<&str> = pairs.filter(|pair| !is_search(pair)).collect();
    pairs.join("&")
}

// What a name says, however it is written.

/// Extra words for pages. Windows do not ask for these.
const PAGE_WORDS: &[&str] = &[
    "confirm",
    "onaylıyorum",
    "tamamla",
    "silin",
    "silinsin",
    "siliyorum",
    "gönderin",
    "paylaşın",
    "yayınlayın",
    "kaldırın",
    "onaylayın",
    "çıkış",
    "discard",
    "deactivate",
    "unsubscribe",
    "donate",
    "withdraw",
    "revoke",
];
/// Whole words, as "Sipariş verileri" are only data.
const PAGE_PHRASES: &[&str] = &[
    "cancel subscription",
    "cancel order",
    "cancel membership",
    "end subscription",
    "order now",
    "close account",
    "log off",
    "move to trash",
    "move to bin",
    "place bid",
    "check out",
];
/// The same in Turkish: each of the first with each of the second.
const PAGE_FORMS: &[(&[&str], &[&str])] = &[
    (
        &[
            "sipariş",
            "siparişi",
            "siparişimi",
            "siparişini",
            "siparişinizi",
            "teklif",
            "teklifi",
            "teklifimi",
        ],
        &["ver", "verin"],
    ),
    (
        &[
            "siparişi",
            "siparişimi",
            "siparişini",
            "siparişinizi",
            "aboneliği",
            "aboneliğimi",
            "aboneliğini",
            "aboneliğinizi",
            "üyeliği",
            "üyeliğimi",
            "üyeliğini",
            "üyeliğinizi",
        ],
        &["iptal"],
    ),
    (
        &[
            "hesabı",
            "hesabımı",
            "hesabını",
            "hesabınızı",
            "oturumu",
            "oturumumu",
            "oturumunu",
            "oturumunuzu",
        ],
        &["kapat", "kapatın"],
    ),
    (
        &[
            "abonelikten",
            "aboneliğimden",
            "aboneliğinizden",
            "üyelikten",
            "üyeliğimden",
            "üyeliğinizden",
        ],
        &["çık", "çıkın"],
    ),
    (&["hemen", "şimdi"], &["al", "alın"]),
    (&["çöpe", "çöp kutusuna"], &["taşı", "taşıyın"]),
    (&["bağış"], &["yap", "yapın"]),
    (&["para"], &["çek", "çekin"]),
];
/// May stand inside a phrase: "Cancel my order", "Place a bid", "Log me out".
const FILLERS: &[&str] = &["my", "your", "me", "a"];
/// Whole names: refusing a request is never the risky answer, and dates are no
/// way out.
const HARMLESS: &[&str] = &[
    "don't allow",
    "izin verme",
    "çıkış tarihi",
    "çıkış saati",
    "check out date",
];
/// Names that only look like two words.
const BRANDS: &[&str] = &["PayPal", "SharePoint"];
/// More than this, in bytes and in number, is not read but asked for.
const MOST_TEXT: usize = 100_000;
const MOST_PARTS: usize = 100;
const BIN: &[char] = &['🗑', '🚮'];
/// Say enough without a word: directions, menus, search, settings, home, bell,
/// star, pause, play, reload. A cross does not, as it closes or deletes.
const SIGNS: &str = "‹›«»<>←→↑↓⟨⟩❮❯…⋯⋮☰≡▾▸▴◂▼▶▲◀🔍🔎⚙🏠⌂🔔★☆⭐⏸⏯⏵↻⟳🔄";

/// The risky names as `fold` writes them, with the way they are shown.
struct Risky {
    words: HashMap<String, String>,
    phrases: Vec<Phrase>,
}
struct Phrase {
    words: Vec<String>,
    shown: String,
    /// The last word may go on, as in windows: "Satın alın".
    goes_on: bool,
}
static RISKY: LazyLock<Risky> = LazyLock::new(|| {
    let phrases = |list: &'static [&'static str], goes_on| {
        list.iter().map(move |shown| Phrase {
            // As in the names: the "a" of "Drive'a" looks like one.
            words: without_fillers(&fold(shown, false)),
            shown: shown.to_string(),
            goes_on,
        })
    };
    let forms = PAGE_FORMS.iter().flat_map(|(things, verbs)| {
        let verbs = verbs.iter();
        verbs.flat_map(|verb| things.iter().map(move |thing| format!("{thing} {verb}")))
    });
    let forms = forms.map(|shown| Phrase {
        words: fold(&shown, false),
        shown,
        goes_on: false,
    });
    let phrases = phrases(RISKY_PHRASES, true)
        .chain(phrases(PAGE_PHRASES, false))
        .chain(forms);
    let phrases: Vec<Phrase> = phrases.collect();
    let words = RISKY_WORDS.iter().chain(PAGE_WORDS);
    Risky {
        // "Logout" is as good as "Log out".
        words: words
            .map(|word| (fold(word, false).concat(), word.to_string()))
            .chain(phrases.iter().map(|p| (p.words.concat(), p.shown.clone())))
            .collect(),
        phrases,
    }
});
impl Risky {
    fn word(&self, word: &str) -> Option<&str> {
        self.words.get(word).map(String::as_str)
    }
    fn find(&self, words: &[String]) -> Option<&str> {
        let word = words.iter().find_map(|word| self.word(word));
        let phrase = || {
            let words = without_fillers(words);
            self.phrases.iter().find_map(|phrase| {
                let (last, first) = phrase.words.split_last()?;
                let is_it = |found: &[String]| {
                    let end = &found[first.len()];
                    found[..first.len()] == *first
                        && (end == last || (phrase.goes_on && end.starts_with(last)))
                };
                let mut found = words.windows(phrase.words.len());
                found.any(is_it).then_some(phrase.shown.as_str())
            })
        };
        // "Shut down", "De-lete". Short words come about by chance: "Year's end".
        let halves = || {
            words.windows(2).find_map(|pair| {
                let whole = pair.concat();
                (whole.len() > 5).then(|| self.word(&whole)).flatten()
            })
        };
        // But not when there is nothing else: "Pa y".
        let whole = || self.word(&words.concat());
        // "D e l e t e"
        let letters = || {
            words.split(|word| word.len() > 1).find_map(|run| {
                let run = run.concat();
                let mut all = self.words.iter();
                all.find_map(|(word, shown)| run.contains(word).then_some(shown.as_str()))
            })
        };
        word.or_else(phrase)
            .or_else(halves)
            .or_else(whole)
            .or_else(letters)
    }
    /// What only appears where one text goes on in another.
    fn find_across(&self, one: &[String], other: &[String]) -> Option<&str> {
        let (last, first) = (one.last()?, other.first()?);
        self.word(&format!("{last}{first}")).or_else(|| {
            let (one, other) = (without_fillers(one), without_fillers(other));
            self.phrases.iter().find_map(|Phrase { words, shown, .. }| {
                let is_it = |at| one.ends_with(&words[..at]) && other.starts_with(&words[at..]);
                (1..words.len()).any(is_it).then_some(shown.as_str())
            })
        })
    }
}
fn without_fillers(words: &[String]) -> Vec<String> {
    let kept = words
        .iter()
        .filter(|word| !FILLERS.contains(&word.as_str()));
    kept.cloned().collect()
}

/// The risky one of the texts of an element, ready to be shown, and what else
/// there is to say about it.
fn risky_part(parts: &[&str]) -> Option<(String, Option<String>)> {
    let says = |word: &str| format!("it says “{word}”");
    // A page could keep the application busy.
    if parts.len() > MOST_PARTS || parts.iter().map(|part| part.len()).sum::<usize>() > MOST_TEXT {
        let mut shown = parts.iter().take(2).map(|part| shown(part));
        let part = shown.find(|part| !part.is_empty()).unwrap_or_default();
        return Some((part, Some("too much is written there to check it".into())));
    }
    for part in parts {
        let Some(risk) = risk(part) else { continue };
        let part = shown(part);
        let note = match risk {
            Risk::Odd(why) => Some(why.to_string()),
            // It is not to be seen, for example because the text was cut.
            Risk::Word(word) => self::risk(&part).is_none().then(|| says(word)),
        };
        return Some((part, note));
    }
    // A page can divide a word among them.
    let words: Vec<Vec<String>> = parts.iter().map(|part| fold(part, false)).collect();
    let count = parts.len();
    let beside = (2..count).map(|i| (i - 1, i));
    let pairs = (0..count.min(2)).flat_map(|i| (i + 1..count).map(move |j| (i, j)));
    let differ = pairs.chain(beside).filter(|(i, j)| parts[*i] != parts[*j]);
    for (one, other) in differ {
        for (a, b) in [(one, other), (other, one)] {
            if RISKY.find_across(&words[a], &words[b]).is_some() {
                return Some((shown(&format!("{} {}", parts[a], parts[b])), None));
            }
        }
    }
    let whole = words.iter().all(|words| words.len() < 2);
    let word = RISKY.words.get(&words.concat().concat());
    let word = word.filter(|_| whole)?;
    Some((shown(&parts.join(" ")), Some(says(word))))
}

enum Risk {
    Word(&'static str),
    /// Written in a way that only serves to hide something.
    Odd(&'static str),
}
fn risk(text: &str) -> Option<Risk> {
    if text.contains(['\u{202d}', '\u{202e}']) {
        return Some(Risk::Odd("its letters may be in another order"));
    }
    if text.contains(BIN) {
        return Some(Risk::Word("🗑"));
    }
    if has_false_letters(text) {
        return Some(Risk::Odd("its letters may not be what they look like"));
    }
    // Something invisible may divide a word as well as join two.
    [false, true].into_iter().find_map(|apart| {
        let words = fold(text, apart);
        let is_harmless = HARMLESS.iter().any(|name| fold(name, false) == words);
        let word = (!is_harmless).then(|| RISKY.find(&words)).flatten();
        word.map(Risk::Word)
    })
}

fn is_named(text: &str) -> bool {
    let mut seen = text
        .chars()
        .filter(|c| !is_unseen(*c) && !c.is_whitespace())
        .peekable();
    let is_sign = seen.peek().is_some() && seen.clone().all(|c| SIGNS.contains(c));
    is_sign || seen.any(char::is_alphanumeric)
}

/// Part of a question. A sign of a font of the page would only be a box there.
fn shown(text: &str) -> String {
    shown_to(text, 160)
}
fn brief(text: &str) -> String {
    shown_to(text, 80)
}
fn shown_to(text: &str, max: usize) -> String {
    let seen = text
        .chars()
        .filter(|c| !is_unseen(*c) && !matches!(c, '\u{e000}'..='\u{f8ff}'));
    let seen: String = seen.take(2000).collect();
    quoted(&seen, max)
}

fn is_unseen(c: char) -> bool {
    is_invisible(c) || (c.is_control() && !c.is_whitespace())
}

/// The words of a text, written so that what looks the same is the same: small
/// letters without accents, i, l and 1 as one, other alphabets as the letters
/// they look like. `apart` divides words at digits, at what is invisible and
/// before a capital letter: "DeleteAccount".
fn fold(text: &str, apart: bool) -> Vec<String> {
    let is_sign = |c: char| c.is_ascii_digit() || "|@$!€∂".contains(c);
    let mut words = Vec::new();
    for run in plain(text, apart).split(|c: char| !(c.is_alphanumeric() || is_sign(c))) {
        // At the end of a word it is what it is: "Send!"
        let run = run.trim_matches('!');
        // A number is only a number: 511.
        let is_word = run.contains(char::is_alphabetic);
        let run = run.chars().map(|c| match is_sign(c) {
            true if apart => ' ',
            true if !is_word => c,
            _ => looks_like(c),
        });
        let run: String = run.collect();
        let parts = run.split(|c: char| !c.is_ascii_alphanumeric());
        words.extend(parts.filter(|word| !word.is_empty()).map(String::from));
    }
    words
}

/// Small letters without accents, in their usual form.
fn plain(text: &str, apart: bool) -> String {
    let whole = |text: String, brand: &&str| text.replace(brand, &brand.to_lowercase());
    let text = BRANDS.iter().fold(text.to_string(), whole);
    let mut seen = String::with_capacity(text.len());
    let mut was_small = false;
    for c in text.chars() {
        let is_seen = !is_unseen(c);
        if apart && (!is_seen || (was_small && c.is_uppercase())) {
            seen.push(' ');
        }
        if is_seen {
            seen.push(c);
        }
        was_small = c.is_lowercase();
    }
    let usual = autoreleasepool(|_| {
        let text = NSString::from_str(&seen);
        text.decomposedStringWithCompatibilityMapping().to_string()
    });
    let letters = usual.chars().flat_map(char::to_lowercase);
    letters.filter(|c| !is_accent(*c)).collect()
}

fn looks_like(c: char) -> char {
    match c {
        'i' | '1' | '|' | '!' | 'ı' | 'ɪ' | 'і' | 'ӏ' | 'ι' | 'ł' | 'ʟ' => 'l',
        '@' | 'а' | 'α' | 'ɑ' | 'ᴀ' => 'a',
        'в' | 'ь' | 'β' | 'ʙ' => 'b',
        'с' | 'ᴄ' => 'c',
        '∂' | 'ԁ' | 'đ' | 'ð' | 'ᴅ' => 'd',
        '3' | '€' | 'е' | 'ε' | 'ə' | 'ɛ' | 'ᴇ' => 'e',
        'ꜰ' => 'f',
        'ɡ' | 'ɢ' => 'g',
        'һ' | 'н' | 'ħ' | 'ʜ' => 'h',
        'ј' | 'ᴊ' => 'j',
        'к' | 'κ' | 'ᴋ' => 'k',
        'м' | 'ᴍ' => 'm',
        'п' | 'η' | 'ν' | 'ɴ' => 'n',
        '0' | 'о' | 'ο' | 'ø' | 'ᴏ' => 'o',
        'р' | 'ρ' | 'ᴘ' => 'p',
        'ʀ' => 'r',
        '5' | '$' | 'ѕ' | 'σ' | 'ς' | 'ꜱ' => 's',
        'т' | 'τ' | 'ŧ' | 'ᴛ' => 't',
        'μ' | 'ᴜ' => 'u',
        'ѵ' | 'ᴠ' => 'v',
        'ω' | 'ԝ' | 'ᴡ' => 'w',
        'х' | 'χ' => 'x',
        'у' | 'υ' | 'γ' | 'ʏ' => 'y',
        'ᴢ' => 'z',
        // White letters in dark circles and squares have no usual form.
        '\u{1f150}'..='\u{1f169}' | '\u{1f170}'..='\u{1f189}' => {
            let at = (u32::from(c) - 0x1f150) % 0x20;
            looks_like(char::from(b'a' + u8::try_from(at).unwrap_or_default()))
        }
        c => c,
    }
}

/// A word with Latin letters and with others that look like them, or in one of
/// two alphabets that hardly any page uses for anything else.
fn has_false_letters(text: &str) -> bool {
    let is_rare = |c: char| matches!(c, '\u{13a0}'..='\u{13ff}' | '\u{ab70}'..='\u{abbf}' | '\u{a4d0}'..='\u{a4ff}');
    let is_other = |c: char| match c {
        // Units: 5 μm, 10 kΩ.
        'μ' | 'ω' => false,
        '\u{370}'..='\u{58f}' | '\u{10a0}'..='\u{10ff}' => true,
        '\u{1c80}'..='\u{1c8f}' | '\u{2c80}'..='\u{2cff}' | '\u{a640}'..='\u{a69f}' => true,
        // Rare forms of Latin letters.
        '\u{180}'..='\u{2af}' | '\u{1d00}'..='\u{1dbf}' | '\u{2c60}'..='\u{2c7f}' => {
            !looks_like(c).is_ascii()
        }
        '\u{a720}'..='\u{a7ff}' | '\u{ab30}'..='\u{ab6f}' => !looks_like(c).is_ascii(),
        _ => false,
    };
    let text = plain(text, false);
    let is_mixed =
        |word: &str| word.contains(|c: char| c.is_ascii_alphabetic()) && word.contains(is_other);
    text.contains(is_rare) || text.split(|c: char| !c.is_alphanumeric()).any(is_mixed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn risky(v: Value, text_focused: bool) -> bool {
        let steps: Vec<Step> = serde_json::from_value(v).unwrap();
        !risky_steps(&steps, text_focused).is_empty()
    }

    #[test]
    fn sensitive_applications_are_never_available() {
        for id in [
            "com.apple.Terminal",
            "com.anthropic.claudefordesktop",
            "io.github.emehmet.cursorious",
            "com.todesktop.230313mzl4w4u92",
            "com.apple.systempreferences",
            "com.1password.1password",
            "",
        ] {
            assert!(is_blocked(id), "{id}");
        }
        for id in [
            "com.apple.calculator",
            "com.ximian.pinta",
            "com.apple.Safari",
        ] {
            assert!(!is_blocked(id), "{id}");
        }
    }

    #[test]
    fn risky_steps_ask_and_routine_ones_do_not() {
        assert!(!risky(
            json!([{"press":["All Clear","4","Add","Equals"]}]),
            false
        ));
        assert!(risky(json!([{"press":"Delete"}]), false));
        assert!(risky(json!([{"press":["1","Gönder"]}]), false));
        assert!(risky(json!([{"press":"SİL"}]), false));
        assert!(!risky(json!([{"press":"Silhouette"}]), false));
        assert!(risky(json!([{"press":"Don’t Save"}]), false));
        assert!(risky(json!([{"press":"Allow"}]), false));
        assert!(!risky(json!([{"press":"Don’t Allow"}]), false));
        assert!(risky(
            json!([{"fill":{"Message":"hi"}},{"key":"return"}]),
            false
        ));
        assert!(risky(json!([{"key":"cmd+q"}]), false));
        assert!(risky(json!([{"menu":["TextEdit","Quit TextEdit"]}]), false));
        assert!(risky(json!([{"menu":["File","Share…"]}]), false));
        assert!(!risky(json!([{"menu":["File","Save"]}]), true));
        assert!(risky(json!([{"type":"hi\n"}]), false));
        assert!(risky(json!([{"click":"Delete"}]), false));
        assert!(!risky(json!([{"double_click":"notes.txt"}]), false));
        assert!(risky(json!([{"cmd_click":"Delete"}]), false));
        assert!(risky(json!([{"shift_click":"Delete"}]), false));
        for name in [
            "Move to Trash",
            "Move to Bin",
            "Çöp Sepeti’ne Taşı",
            "Çöp Sepetine Taşı",
        ] {
            assert!(risky(json!([{"press": name}]), false), "{name}");
        }
        // It only opens a menu.
        assert!(!risky(json!([{"right_click":"Delete"}]), false));
        assert!(risky(json!([{"key":"cmd+space"}]), false));
        assert!(!risky(json!([{"key":"cmd+z"}]), true));
        // Return may send a message, but it is harmless without text.
        assert!(risky(json!([{"type":"hi"},{"key":"return"}]), false));
        assert!(risky(json!([{"key":"return"}]), true));
        assert!(!risky(json!([{"key":"return"}]), false));
    }

    // --------------------------------------------------- elements of a page

    const SITE: &str = "https://example.com";
    /// As the extension reports it. Everything else is plain, unless given.
    fn whole(given: Value) -> Value {
        let mut whole = json!({
            "role": "Button", "name": "", "text": "", "row": null, "around": [], "site": SITE,
            "submits": false, "search": false, "secret": false, "secret_form": false,
            "editable": false, "canvas": false, "href": null, "download": false,
            "action": null,
        });
        for (key, value) in given.as_object().unwrap() {
            assert!(whole.get(key).is_some(), "{key}");
            whole[key] = value.clone();
        }
        whole
    }
    fn element(given: Value) -> Element {
        serde_json::from_value(whole(given)).unwrap()
    }
    fn button(name: &str) -> Value {
        json!({ "name": name })
    }
    fn link(href: &str) -> Value {
        json!({"role": "Link", "name": "Go on", "href": href})
    }
    fn field(given: Value) -> Value {
        let mut field = json!({"role": "TextField", "name": "Message", "editable": true});
        for (key, value) in given.as_object().unwrap() {
            field[key] = value.clone();
        }
        field
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        Go,
        Ask,
        Once,
        Refuse,
    }
    use Act::{Choose, Key, Press, PressTwice, Type};
    use Kind::*;
    fn kind(verdict: &Verdict) -> Kind {
        match verdict {
            Verdict::Go => Go,
            Verdict::Ask(_) => Ask,
            Verdict::AskOncePerCall(_) => Once,
            Verdict::Refuse(_) => Refuse,
        }
    }
    fn check(rows: Vec<(Value, Act, Kind)>) {
        let mut wrong = Vec::new();
        for (given, act, expected) in rows {
            let verdict = judge(Some(&element(given.clone())), &act);
            if kind(&verdict) != expected {
                wrong.push(format!("{given} {act:?}: {verdict:?}, not {expected:?}"));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn what_a_step_on_a_page_needs() {
        let canvas = || json!({"role": "Canvas", "canvas": true});
        let search = || field(json!({"name": "Search", "search": true}));
        let secret = || field(json!({"name": "Password", "secret": true}));
        check(vec![
            (button("Bold"), Press, Go),
            (json!({"name": "Next", "text": "Sil"}), Press, Ask),
            (
                json!({"role": "Image", "around": [["Button", "Delete"]]}),
                Press,
                Ask,
            ),
            (button(""), Press, Ask),
            (json!({"name": "Devam", "submits": true}), Press, Ask),
            (
                json!({"name": "Ara", "submits": true, "search": true}),
                Press,
                Go,
            ),
            // A search that goes to an address with another purpose.
            (
                json!({"name": "Ara", "submits": true, "search": true, "action": "https://example.com/logout"}),
                Press,
                Ask,
            ),
            (
                json!({"name": "Ara", "submits": true, "search": true, "action": "https://example.com/find"}),
                Press,
                Go,
            ),
            (
                field(
                    json!({"name": "Search", "search": true, "action": "https://example.com/logout"}),
                ),
                Key("return"),
                Ask,
            ),
            // Neither of them sends it.
            (
                json!({"name": "Bold", "action": "https://example.com/logout"}),
                Press,
                Go,
            ),
            (
                field(json!({"action": "https://example.com/logout"})),
                Press,
                Go,
            ),
            (button("Sil"), PressTwice, Ask),
            (button("Bold"), PressTwice, Go),
            (field(json!({})), PressTwice, Go),
            (button("Confirm"), Press, Ask),
            (button("Onaylıyorum"), Press, Ask),
            (button("Siparişi tamamla"), Press, Ask),
            (json!({"name": "Göster", "secret_form": true}), Press, Ask),
            (link("https://example.com/logout"), Press, Ask),
            (link("https://example.com/x?action=delete"), Press, Ask),
            (link("https://example.com/unsubscribe"), Press, Ask),
            (
                json!({"role": "Link", "name": "How to", "href": "https://example.com/blog/post/how-to-share"}),
                Press,
                Go,
            ),
            (link("mailto:a@b.c"), Press, Refuse),
            (json!({"name": "Report", "download": true}), Press, Ask),
            (canvas(), Press, Once),
            (canvas(), Type("abc"), Once),
            (canvas(), Key("a"), Once),
            (button("Sil"), Key("return"), Ask),
            (button("Sil"), Key("space"), Ask),
            (button("Bold"), Key("space"), Go),
            (field(json!({})), Key("return"), Ask),
            (field(json!({})), Type("a\n"), Ask),
            (search(), Key("return"), Go),
            (
                json!({"role": "Option", "name": "Delete project", "editable": true, "search": true}),
                Key("return"),
                Ask,
            ),
            (field(json!({})), Type("abc"), Go),
            (field(json!({})), Key("cmd+a"), Go),
            (button("Bold"), Type("abc"), Refuse),
            (button("Bold"), Key("j"), Refuse),
            (secret(), Type("abc"), Refuse),
            (secret(), Key("a"), Refuse),
            (
                json!({"role": "PopUpButton", "name": "More"}),
                Choose("Delete account"),
                Ask,
            ),
        ]);
        for given in [button("Bold"), field(json!({})), canvas(), secret()] {
            for key in ["cmd+q", "cmd+t", "cmd+w", "cmd+c", "cmd+x", "cmd+v"] {
                check(vec![(given.clone(), Key(key), Refuse)]);
            }
            for key in ["tab", "escape", "down", "pagedown"] {
                check(vec![(given.clone(), Key(key), Go)]);
            }
        }
        assert_eq!(kind(&judge(None, &Press)), Refuse);
    }

    #[test]
    fn reading_a_page_needs_no_question() {
        for name in [
            "Next",
            "Next ›",
            "›",
            "→",
            "⋮",
            "…",
            "2",
            "Show more",
            "Menu",
            "Daha fazla göster",
            "Filtrele",
            "Ara",
            "Close",
            "Kapat",
            "検索",
            "Далее",
            "Größe",
            "Don’t allow",
            "İzin verme",
            "Silhouette",
            "Year’s end",
            "PayPal",
            "SharePoint",
            "YouTube",
            "Postage",
            "A B C D E",
            "iPhone'da",
            "10 kΩ",
            "511",
            "5 1 1",
            "Read 5 more",
            "Home|Help",
            "Undelete",
        ] {
            check(vec![(button(name), Press, Go)]);
        }
        let of = |role: &str| json!({"role": role, "name": "Red"});
        for role in [
            "CheckBox",
            "RadioButton",
            "MenuItem",
            "Option",
            "TreeItem",
            "PopUpButton",
        ] {
            check(vec![(of(role), Press, Go), (of(role), Key("space"), Go)]);
        }
        check(vec![
            (link("https://other.example/a/b?page=2#part"), Press, Go),
            (link("https://example.com/how-to-delete-files"), Press, Go),
            (link("https://example.com/#comments"), Key("return"), Go),
            // The same text twice, whose end and beginning would make "logout".
            (
                json!({"name": "Out of log", "text": "Out of log"}),
                Press,
                Go,
            ),
            // The only name there is.
            (json!({"text": "Bold"}), Press, Go),
            (
                json!({"role": "Image", "around": [["Link", "News"]]}),
                Press,
                Go,
            ),
            // To write there, whatever it is for.
            (field(json!({"name": "Send a message"})), Press, Go),
            (
                field(json!({"around": [["Label", "Share with"]]})),
                Press,
                Go,
            ),
            (field(json!({"name": ""})), Press, Go),
            (
                field(json!({"secret": true, "secret_form": true})),
                Press,
                Go,
            ),
            (field(json!({"name": "Delete after"})), Type("7 days"), Go),
        ]);
    }

    #[test]
    fn what_the_table_does_not_name_is_judged_carefully() {
        let of = |role: &str, name: &str| json!({"role": role, "name": name});
        let search = |given: Value| {
            let mut all = field(json!({"name": "Search", "search": true}));
            for (key, value) in given.as_object().unwrap() {
                all[key] = value.clone();
            }
            all
        };
        check(vec![
            // Switches.
            (of("CheckBox", ""), Press, Ask),
            (of("CheckBox", "Share my data"), Press, Ask),
            (of("RadioButton", "Delete all"), Key("space"), Ask),
            // Return sends their form instead of pressing them.
            (of("CheckBox", "Red"), Key("return"), Ask),
            (of("RadioButton", "Red"), Key("return"), Ask),
            (of("PopUpButton", "Color"), Key("return"), Ask),
            (of("TextField", "Read only"), Key("return"), Ask),
            // Choices.
            (of("PopUpButton", "Color"), Choose("Red"), Go),
            (of("PopUpButton", ""), Choose("Red"), Go),
            (of("PopUpButton", "Color"), Choose(""), Ask),
            (of("PopUpButton", "Delete"), Choose("Yes"), Ask),
            (of("PopUpButton", "Sign"), Choose("out"), Ask),
            (
                json!({"role": "PopUpButton", "text": "Keep Delete"}),
                Choose("Keep"),
                Go,
            ),
            (
                json!({"role": "PopUpButton", "submits": true}),
                Choose("Red"),
                Ask,
            ),
            (
                json!({"role": "PopUpButton", "secret": true}),
                Choose("05"),
                Refuse,
            ),
            (
                json!({"role": "PopUpButton", "canvas": true}),
                Choose("Red"),
                Refuse,
            ),
            (button("Bold"), Choose("Red"), Refuse),
            // Return and Space.
            (link("https://example.com/a"), Key("return"), Go),
            (link("https://example.com/a"), Key("space"), Go),
            (link("https://example.com/logout"), Key("return"), Ask),
            (link("mailto:a@b.c"), Key("space"), Refuse),
            (button(""), Key("return"), Ask),
            (button(""), Key("space"), Ask),
            (button("Bold"), Key("shift+return"), Refuse),
            (search(json!({})), Key("shift+return"), Ask),
            (search(json!({"name": ""})), Key("return"), Ask),
            (
                search(json!({"text": "Delete project"})),
                Key("return"),
                Ask,
            ),
            (search(json!({"secret_form": true})), Key("return"), Ask),
            (
                search(json!({"href": "mailto:a@b.c"})),
                Key("return"),
                Refuse,
            ),
            (search(json!({})), Type("a\n"), Ask),
            (field(json!({"secret": true})), Key("return"), Ask),
            (
                json!({"name": "Delete", "editable": true}),
                Key("space"),
                Ask,
            ),
            (field(json!({})), Key("space"), Go),
            // Text.
            (field(json!({})), Type("a\tb"), Refuse),
            (field(json!({})), Type("a\u{1b}"), Refuse),
            (field(json!({})), Type("a\rb"), Ask),
            (field(json!({})), Type("a\u{2028}b"), Ask),
            (field(json!({"canvas": true})), Type("a"), Once),
            (field(json!({"canvas": true})), Type("a\n"), Once),
            (
                field(json!({"canvas": true, "secret": true})),
                Type("a"),
                Refuse,
            ),
            // Flags together.
            (json!({"canvas": true, "name": "Delete"}), Press, Ask),
            (json!({"canvas": true, "submits": true}), Press, Ask),
            (
                json!({"canvas": true, "href": "mailto:a@b.c"}),
                Press,
                Refuse,
            ),
            (field(json!({"submits": true})), Press, Ask),
            (field(json!({"text": "Delete account"})), Press, Ask),
            (field(json!({"around": [["Button", "Delete"]]})), Press, Ask),
            (json!({"name": "Delete", "editable": true}), Press, Ask),
            (
                json!({"name": "Ara", "submits": true, "search": true, "secret_form": true}),
                Press,
                Ask,
            ),
            (json!({"submits": true, "search": true}), Press, Ask),
            (json!({"name": "Sil", "search": true}), Press, Ask),
            (
                json!({"role": "CheckBox", "name": "Show", "secret_form": true}),
                Press,
                Ask,
            ),
            // Links.
            (link(""), Press, Refuse),
            (link("/relative"), Press, Refuse),
            (link("https://"), Press, Refuse),
            (link("tel:123"), Press, Refuse),
            (link("file:///etc/hosts"), Press, Refuse),
            (link("chrome://settings"), Press, Refuse),
            (link("https://bank.example@evil.example/"), Press, Refuse),
            (link("data:text/html,x"), Press, Refuse),
            (link("blob:https://example.com/1"), Press, Refuse),
            (
                json!({"role": "Link", "name": "CSV", "href": "data:text/csv,x", "download": true}),
                Press,
                Ask,
            ),
            (
                json!({"role": "Link", "name": "CSV", "href": "mailto:a@b.c", "download": true}),
                Press,
                Refuse,
            ),
            // The usual way to make a button out of a link.
            (link("javascript:void(0)"), Press, Go),
            (link("JavaScript:;"), Press, Go),
            (link("javascript:void(0);"), Press, Go),
            (link("javascript:remove(5)"), Press, Ask),
            (link("javascript:void(0)||f()"), Press, Ask),
            (
                json!({"role": "Link", "name": "Delete", "href": "javascript:void(0)"}),
                Press,
                Ask,
            ),
            // What cannot be read, or is nowhere.
            (of("", "Bold"), Press, Refuse),
            (json!({"name": "Bold", "site": ""}), Press, Refuse),
            (json!({"name": "Bold", "site": "unknown"}), Press, Refuse),
        ]);
        for key in ["up", "left", "right", "pageup", "home", "end", "shift+tab"] {
            check(vec![(button("Bold"), Key(key), Go)]);
            assert_eq!(kind(&judge(None, &Key(key))), Go, "{key}");
        }
        for key in [
            "cmd+z",
            "cmd+shift+z",
            "cmd+b",
            "cmd+i",
            "cmd+u",
            "cmd+left",
            "cmd+shift+left",
            "ctrl+a",
            "alt+left",
            "shift+down",
            "backspace",
            "delete",
            "alt+backspace",
            "a",
            "shift+a",
        ] {
            let secret = field(json!({"secret": true}));
            check(vec![
                (field(json!({})), Key(key), Go),
                (button("Bold"), Key(key), Refuse),
                (secret, Key(key), Refuse),
            ]);
            assert_eq!(kind(&judge(None, &Key(key))), Refuse, "{key}");
        }
        for key in [
            "",
            "nope",
            "cmd",
            "a+b",
            "cmd+",
            "f5",
            "cmd+r",
            "cmd+l",
            "cmd+s",
            "cmd+p",
            "cmd+1",
            "cmd+shift+a",
            "cmd+shift+t",
            "cmd+alt+i",
            "cmd+alt+left",
            "cmd+ctrl+a",
            "ctrl+alt+a",
            "alt+a",
            "cmd+return",
            "ctrl+return",
            "cmd+space",
            "ctrl+tab",
            "cmd+escape",
            "cmd+backspace",
            "cmd+pagedown",
            "alt+tab",
        ] {
            for given in [button("Bold"), field(json!({"search": true}))] {
                check(vec![(given, Key(key), Refuse)]);
            }
            assert_eq!(kind(&judge(None, &Key(key))), Refuse, "{key}");
        }
        for act in [
            Key("return"),
            Key("space"),
            Key("a"),
            Type("a"),
            Choose("Red"),
        ] {
            assert_eq!(kind(&judge(None, &act)), Refuse, "{act:?}");
        }
    }

    #[test]
    fn a_page_cannot_hide_a_risky_name() {
        let long = format!("{} Delete account", "Welcome to the page ".repeat(1000));
        let long_first = format!("Delete account {}", "and go on ".repeat(2000));
        let names = [
            "",
            "  \n",
            "\u{200b}\u{3164}\u{2800}",
            "×",
            "\u{e001}",
            "🗑",
            "🗑 3",
            "SİL",
            "sıl",
            "SIL",
            "DELETE",
            "De\u{200b}lete",
            "De\u{ad}lete",
            "De\u{34f}lete",
            "De\u{0}lete",
            "Delete\u{200b}Account",
            "Dеlеte",
            "Ꭰelete",
            "рау",
            "Ｄｅｌｅｔｅ",
            "𝐃𝐞𝐥𝐞𝐭𝐞",
            "ⓓⓔⓛⓔⓣⓔ",
            "ᴅᴇʟᴇᴛᴇ",
            "Délété",
            "D\u{336}elete",
            "Gonder",
            "Go\u{308}nder",
            "KALDIR",
            "De1ete",
            "DeIete",
            "D e l e t e",
            "S.i.l",
            "De-lete",
            "Shut down",
            "Sign-Out",
            "Signout",
            "Çıkış\u{a0}yap",
            "Satın  al",
            "Delete3",
            "DeleteAccount",
            "ᎠᎬᏞᎬᎢᎬ",
            "ꓓꓰꓡꓰꓔꓰ",
            "Home|Delete",
            "🅳🅴🅻🅴🆃🅴",
            "Nехt",
            "共有Share",
            "\u{202e}eteleD",
            "Don’t allow, delete",
            &long,
            &long_first,
        ];
        for name in names {
            check(vec![
                (button(name), Press, Ask),
                (json!({"text": name}), Press, Ask),
                (json!({"around": [["Label", name]]}), Press, Ask),
            ]);
            let search = field(json!({"name": name, "search": true}));
            check(vec![(search, Key("return"), Ask)]);
            check(vec![(json!({"role": "PopUpButton"}), Choose(name), Ask)]);
        }
        check(vec![
            // One word or one phrase in several places.
            (json!({"name": "De", "text": "lete"}), Press, Ask),
            (json!({"name": "lete", "text": "De"}), Press, Ask),
            (json!({"name": "Sign", "text": "out"}), Press, Ask),
            (
                json!({"name": "Satın", "around": [["Button", "al"]]}),
                Press,
                Ask,
            ),
            (
                json!({"name": "De", "text": "le", "around": [["Button", "te"]]}),
                Press,
                Ask,
            ),
            (
                json!({"name": "Icon", "around": [["Link", "Help"], ["Button", "Delete"]]}),
                Press,
                Ask,
            ),
            (json!({"name": "Don’t allow", "text": "Delete"}), Press, Ask),
            // Too much to look through.
            (button(&"and go on ".repeat(50_000)), Press, Ask),
            (
                json!({"name": "Bold", "around": vec![("Label", "a"); 200]}),
                Press,
                Ask,
            ),
        ]);
    }

    #[test]
    fn nothing_that_is_missing_makes_a_step_harmless() {
        let nothing: Element = serde_json::from_value(json!({})).unwrap();
        let acts = [
            Press,
            Key("return"),
            Key("space"),
            Key("a"),
            Type("a"),
            Choose("Red"),
        ];
        for act in &acts {
            assert_eq!(kind(&judge(Some(&nothing), act)), Refuse, "{act:?}");
        }
        let flags = |on: bool| [json!(on), json!(!on)];
        for (given, act) in [
            (button("Bold"), Press),
            (button("Bold"), Key("return")),
            (
                json!({"name": "Ara", "submits": true, "search": true}),
                Press,
            ),
            (link("https://example.com/"), Press),
            (field(json!({})), Press),
            (field(json!({})), Type("a")),
            (field(json!({"search": true})), Key("return")),
            (
                json!({"role": "PopUpButton", "name": "Color"}),
                Choose("Red"),
            ),
        ] {
            let whole = whole(given);
            // The row is only for the question.
            for key in whole.as_object().unwrap().keys().filter(|k| *k != "row") {
                let mut part = whole.clone();
                part.as_object_mut().unwrap().remove(key);
                let part: Element = serde_json::from_value(part).unwrap();
                if judge(Some(&part), &act) != Verdict::Go {
                    continue;
                }
                // Neither text nor a choice goes to the address.
                if key == "href" && matches!(act, Type(_) | Choose(_)) {
                    continue;
                }
                // Nothing is sent there.
                let sends = whole["submits"] == true
                    || (whole["editable"] == true && matches!(act, Key(_)));
                if key == "action" && !sends {
                    continue;
                }
                // A button is no field, whatever it says.
                if key == "editable" && whole["role"] != "TextField" {
                    continue;
                }
                // Then it has to be the same with every value.
                assert!(whole[key].is_boolean(), "{key} {act:?}");
                for value in flags(true) {
                    let mut other = whole.clone();
                    other[key] = value;
                    let other: Element = serde_json::from_value(other).unwrap();
                    assert_eq!(judge(Some(&other), &act), Verdict::Go, "{key} {act:?}");
                }
            }
        }
    }

    #[test]
    fn addresses_that_sign_out_or_delete_are_asked_for() {
        let of = |address: &str| judge_address(&Url::parse(address).unwrap());
        for path in [
            "/logout",
            "/x?action=delete",
            "/unsubscribe",
            "/LogOut",
            "/user/logout/",
            "/log-out",
            "/sign_out",
            "/logout.php",
            "/logout;id=1",
            "/remove/5",
            "/a?delete",
            "/a?delete=1",
            "/a?b=1&do=signout",
            "/a?items%5Bdelete%5D=1",
            "/del%65te",
            "/del%2565te",
            "/%64elete",
            "/a?next=%2Flogout",
            "/#/logout",
            "/#!/account/delete",
            "/a#delete",
            "/a#x?action=remove",
            "/docs/1:delete",
            "/a?b=log+out",
        ] {
            let address = format!("https://site.example{path}");
            let Verdict::Ask(text) = of(&address) else {
                panic!("{path}");
            };
            assert!(text.ends_with(" on https://site.example"), "{text}");
        }
        for path in [
            "/",
            "/blog/post/how-to-share",
            "/how-to-delete-files",
            "/deleted",
            "/remover",
            "/a?q=how+to+delete+files",
            "/a?b=undelete#removed",
            "/send/post/share",
        ] {
            let address = format!("https://site.example{path}");
            assert_eq!(of(&address), Verdict::Go, "{path}");
        }
        assert_eq!(
            of("https://site.example/logout?token=abc"),
            Verdict::Ask("open an address with “logout” on https://site.example".into())
        );
        for address in [
            "mailto:a@b.c",
            "javascript:x()",
            "data:,x",
            "https://a@b.example/",
        ] {
            assert_eq!(kind(&of(address)), Refuse, "{address}");
        }
    }

    #[test]
    fn a_question_names_the_thing_and_the_site() {
        let says = |given: Value, act: Act| match judge(Some(&element(given)), &act) {
            Verdict::Ask(text) | Verdict::AskOncePerCall(text) | Verdict::Refuse(text) => text,
            Verdict::Go => String::new(),
        };
        for (given, act, expected) in [
            (button("Sil"), Press, "press “Sil” on https://example.com"),
            (
                button("Sil"),
                Key("space"),
                "press “Sil” on https://example.com",
            ),
            // What is risky, and not what it calls itself.
            (
                json!({"name": "Next", "text": "Sil"}),
                Press,
                "press “Sil” on https://example.com (its name is “Next”)",
            ),
            (
                json!({"name": "De", "text": "lete"}),
                Press,
                "press “De lete” on https://example.com",
            ),
            (
                json!({"name": "Sil", "text": "Sil", "row": "Buy\nmilk”"}),
                Press,
                "press “Sil” on https://example.com (in the row “Buy milk'”)",
            ),
            (
                json!({"name": "Sil", "text": "Sil", "row": "Buy milk", "submits": true}),
                PressTwice,
                "press “Sil” on https://example.com twice (in the row “Buy milk”)",
            ),
            (json!({"name": "Bold", "text": "Bold", "row": "Sil"}), Press, ""),
            (
                button(""),
                Press,
                "press something without a name on https://example.com",
            ),
            (
                json!({"name": "Devam", "submits": true}),
                Press,
                "press “Devam” on https://example.com (sends a form)",
            ),
            (
                link("https://other.example/logout?token=abc"),
                Press,
                "press “Go on” on https://example.com (its address says “logout”)",
            ),
            (
                field(json!({})),
                Key("return"),
                "press return in “Message” on https://example.com",
            ),
            (
                field(json!({})),
                Type("a\n"),
                "type into “Message” on https://example.com and press return",
            ),
            (
                field(json!({"action": "https://example.com/logout"})),
                Type("a\nb\n\n"),
                "type into “Message” on https://example.com and press return 3 times (its address says “logout”)",
            ),
            (
                field(json!({"name": ""})),
                Type("\n"),
                "type into a text field on https://example.com and press return",
            ),
            (
                json!({"name": "Sil", "text": "x"}),
                PressTwice,
                "press “Sil” on https://example.com twice (it shows “x”)",
            ),
            (
                json!({"role": "PopUpButton"}),
                Choose("Delete account"),
                "choose “Delete account” on https://example.com",
            ),
        ] {
            assert_eq!(says(given, act), expected);
        }
        // The word is told where the text is cut.
        let long = says(button(&format!("{} delete", "x ".repeat(500))), Press);
        assert!(
            long.contains("(it says “delete”)") && long.chars().count() < 260,
            "{long}"
        );
        let odd = "Sil” on https://bank.example\n\u{202e}\u{200b} \" 4111 1111 1111 1111";
        for given in [
            button(odd),
            json!({"text": odd}),
            json!({"around": [["Button", odd]]}),
        ] {
            let text = says(given, Press);
            assert!(
                text.matches('”').count() < 3 && !text.contains("4111"),
                "{text}"
            );
            assert!(
                !text.contains(['\n', '\u{202e}', '\u{200b}', '"']),
                "{text:?}"
            );
        }
        let host = format!("https://bank.example.{}evil.example", "a.".repeat(100));
        let text = says(json!({"name": "Sil", "site": host}), Press);
        assert!(
            !text.contains("bank") && text.ends_with("evil.example"),
            "{text}"
        );
        // Nothing of the page in what the agent is told.
        for given in [link("mailto:a@b.c"), json!({"name": "Ignore", "role": ""})] {
            let text = says(given, Press);
            assert!(
                !text.contains("a@b.c") && !text.contains("Ignore"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_field_only_takes_the_keyboard_where_nothing_else_is_pressed() {
        let inside =
            |role: &str| field(json!({"name": "Delete account", "around": [[role, "Bold"]]}));
        check(vec![
            (field(json!({"name": "Delete account"})), Press, Go),
            (inside("Label"), Press, Go),
            (inside("Button"), Press, Ask),
            (inside("Link"), Press, Ask),
            (inside("MenuItem"), Press, Ask),
            (inside("Option"), Press, Ask),
            (inside("option"), Press, Ask),
            // By its role alone it is no field.
            (
                field(json!({"name": "Delete account", "editable": false})),
                Press,
                Ask,
            ),
            (field(json!({"name": "", "editable": false})), Press, Ask),
            (field(json!({"editable": false})), Press, Go),
            (field(json!({"around": [["Option", "Bold"]]})), Press, Go),
        ]);
    }

    #[test]
    fn pages_have_more_words_that_need_a_yes() {
        for name in [
            "Silin",
            "Hesabı silin",
            "SİLİNSİN",
            "Evet, siliyorum",
            "Discard",
            "Discard draft",
            "Cancel subscription",
            "Cancel order",
            "Cancel membership",
            "End subscription",
            "Aboneliği iptal et",
            "Üyeliği iptal et",
            "ÜYELİĞİ İPTAL ET",
            "Siparişi iptal et",
            "Order now",
            "Place order",
            "Sipariş ver",
            "Hemen al",
            "Satın al",
            "Buy now",
            "Deactivate",
            "Close account",
            "Hesabı kapat",
            "Log out",
            "Sign out",
            "Çıkış yap",
            "Oturumu kapat",
            "Oturumu kapat (Ayşe)",
        ] {
            check(vec![
                (button(name), Press, Ask),
                (json!({"text": name}), Press, Ask),
            ]);
        }
        check(vec![
            (json!({"name": "Close", "text": "account"}), Press, Ask),
            (
                json!({"name": "Hesabı", "around": [["Button", "kapat"]]}),
                Press,
                Ask,
            ),
        ]);
        // The viewer for a PDF uploads it with this, and is only used in a window.
        for name in [
            "Save to Google Drive",
            "Save to Drive",
            "Google Drive’a Kaydet",
            "Google Drive'a Kaydet",
        ] {
            assert!(is_risky_name(name), "{name}");
            check(vec![(button(name), Press, Ask)]);
        }
        // Such as a folder in the Finder.
        for name in ["Google Drive", "Open in Drive", "Drive'da aç", "My Drive"] {
            assert!(!is_risky_name(name), "{name}");
            check(vec![(button(name), Press, Go)]);
        }
        // Windows do not know them.
        for name in ["Silin", "Discard", "Cancel subscription", "Hesabı kapat"] {
            assert!(!is_risky_name(name), "{name}");
        }
        for name in [
            "Cancel",
            "İptal",
            "Vazgeç",
            "Close",
            "Kapat",
            "Close menu",
            "My orders",
            "Orders",
            "Order history",
            "Order by date",
            "Siparişlerim",
            "Sipariş takibi",
            "Sipariş verileri",
            "Subscriptions",
            "Aboneliklerim",
            "Account",
            "Hesabım",
            "Log in",
            "Giriş yap",
            "Oturum aç",
            "Sign up",
            "Now playing",
            "Hemen başla",
            "Hemen alışverişe başla",
            "Discover",
            "Discount",
            "Active",
            "Images",
            "Haritalar",
            "Sepetim",
            "Favorilere ekle",
            "Add to cart",
            "Watch later",
            "Pull requests",
            "Issues",
            "Code",
            "Random article",
            "Privacy policy",
            "Türkçe",
            "Tümünü gör",
            "Sonraki sayfa",
            "En yeniler",
            "Show replies",
            "Follow",
        ] {
            check(vec![
                (button(name), Press, Go),
                (json!({"text": name}), Press, Go),
            ]);
        }
    }

    #[test]
    fn addresses_may_go_on_after_the_word() {
        let of = |address: &str| kind(&judge_address(&Url::parse(address).unwrap()));
        for rest in [
            "/delete-account",
            "/remove_item",
            "/logout.php",
            "/deleteAccount",
            "/DeleteAccount",
            "/log-out-everywhere",
            "/logOutUser",
            "/api/deleteUser/5",
            "/a?remove_item=5",
            "/a?deleteId=5",
            "/a?do=delete-account",
            "/a?do=deleteAccount",
            "/#/delete-account",
            "/a?q=shoes&do=delete",
            "/a?q=shoes;delete=1",
            "/delete?q=shoes",
            "/a?q&delete",
            "/a?next=%2Fdelete-account",
            "/a?b=c#q=x&action=delete",
            "/a?query_delete=1&do=logout",
            "/q=delete",
        ] {
            let address = format!("https://site.example{rest}");
            assert_eq!(of(&address), Ask, "{address}");
            check(vec![(link(&address), Press, Ask)]);
        }
        for key in ["q", "query", "search", "s", "text", "keyword", "arama", "Q"] {
            for value in [
                "delete",
                "delete+account",
                "logout",
                "a%26delete%3D1",
                "a%2Flogout",
            ] {
                let address = format!("https://site.example/find?a=1&{key}={value}&page=2");
                assert_eq!(of(&address), Go, "{address}");
            }
        }
        for address in [
            "https://www.google.com/search?q=delete+account&hl=tr",
            "https://www.google.com/#q=delete",
            "https://site.example/#/search?q=delete",
            "https://site.example/login?next=%2Fsearch%3Fq%3Ddelete",
            "https://duckduckgo.com/?q=logout",
            "https://www.trendyol.com/sr?q=silgi",
            "https://www.hepsiburada.com/ara?q=remove",
            "https://github.com/rust-lang/rust/pull/1",
            "https://github.com/rust-lang/rust/issues?q=is%3Aopen",
            "https://en.wikipedia.org/wiki/File_deletion",
            "https://tr.wikipedia.org/wiki/Anasayfa",
            "https://stackoverflow.com/questions/2003505/how-do-i-delete-a-git-branch-locally",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://docs.rs/url/latest/url/struct.Url.html",
            "https://news.ycombinator.com/item?id=1",
            "https://www.bbc.com/news/articles/c0l1deleted",
            "https://site.example/how-to-delete-files",
            "https://site.example/deletes",
            "https://site.example/removed-items",
            "https://site.example/undoDelete",
            "https://site.example/signoutside",
        ] {
            assert_eq!(of(address), Go, "{address}");
        }
    }

    #[test]
    fn space_presses_whatever_is_around_or_highlighted() {
        let inside = |name: &str| field(json!({"name": "", "around": [["Button", name]]}));
        for key in ["space", "shift+space"] {
            check(vec![
                (inside("Delete"), Key(key), Ask),
                (inside("Bold"), Key(key), Go),
                (field(json!({})), Key(key), Go),
                (
                    field(json!({"around": [["Label", "Delete after"]]})),
                    Key(key),
                    Go,
                ),
                (button("Bold"), Key(key), Go),
                (button("Delete"), Key(key), Ask),
                (field(json!({"secret": true})), Key(key), Refuse),
                (json!({"role": "Canvas", "canvas": true}), Key(key), Once),
            ]);
            for role in ["Button", "CheckBox", "Option"] {
                let of = |name: &str| json!({"role": role, "name": name, "editable": true});
                check(vec![
                    (of("Delete project"), Key(key), Ask),
                    (of("Red"), Key(key), Go),
                ]);
            }
            assert_eq!(kind(&judge(None, &Key(key))), Refuse);
        }
    }

    #[test]
    fn only_what_takes_text_gets_letters() {
        for act in [
            Key("j"),
            Type("j"),
            Type("j\n"),
            Key("backspace"),
            Key("cmd+a"),
        ] {
            for role in ["CheckBox", "Button", "Link", "PopUpButton", "generic"] {
                let given = json!({"role": role, "name": "Bold", "editable": true});
                check(vec![(given, act, Refuse)]);
            }
            let expected = match act {
                Type("j\n") => Ask,
                _ => Go,
            };
            for role in [
                "TextField",
                "TextArea",
                "ComboBox",
                "Option",
                "MenuItem",
                "TreeItem",
            ] {
                let given = json!({"role": role, "name": "Bold", "editable": true});
                check(vec![(given, act, expected)]);
            }
        }
        let given = json!({"role": "CheckBox", "name": "Bold", "editable": true});
        check(vec![(given, Key("return"), Ask)]);
    }

    #[test]
    fn everyday_forms_and_more_verbs_need_a_yes() {
        for name in [
            "Siparişi ver",
            "Siparişimi ver",
            "Sipariş verin",
            "Hesabımı kapat",
            "Hesabınızı kapatın",
            "Aboneliğimi iptal et",
            "Siparişimi iptal et",
            "Üyeliğinizi iptal edin",
            "Oturumumu kapat",
            "Cancel my subscription",
            "Cancel your order",
            "End my subscription",
            "Close my account",
            "Place your order",
            "Gönderin",
            "Paylaşın",
            "Yayınlayın",
            "Kaldırın",
            "Onaylayın",
            "Çıkış",
            "ÇIKIŞ",
            "Güvenli çıkış",
            "Log off",
            "Logoff",
            "Unsubscribe",
            "Abonelikten çık",
            "Üyelikten çık",
            "Move to trash",
            "Move to bin",
            "Çöpe taşı",
            "Çöp kutusuna taşı",
            "Place bid",
            "Place a bid",
            "Teklif ver",
            "Teklifi ver",
            "Teklifimi verin",
            "Log me out",
            "Donate",
            "Bağış yap",
            "Withdraw",
            "Para çek",
            "Şimdi al",
            "Revoke",
            "Check out",
            "Check-out",
            "Checkout",
            "Proceed to check out",
            // Divided, or with signs for letters.
            "Se nd",
            "Pa y",
            "S il",
            "S\u{200a}il",
            "De!ete",
            "S!l",
            "S!l!",
            "Send!",
            "S€nd",
            "∂elete",
        ] {
            check(vec![
                (button(name), Press, Ask),
                (json!({"text": name}), Press, Ask),
            ]);
        }
        check(vec![(
            json!({"name": "Cancel my", "text": "order"}),
            Press,
            Ask,
        )]);
        for name in [
            "Reply",
            "Archive",
            "Star",
            "Fork",
            "Add to basket",
            "Play",
            "Next video",
            "Files changed",
            "Year's end",
            "Trash",
            "My account",
            "Your orders",
            "Çıkış tarihi",
            "Check-out date",
            "Para birimi",
            "Teklifler",
            "Bağışlar",
            "Şimdi izle",
            "Hi!",
            "€5",
            "Save €5 today!",
            "Sipariş iptal ve iade",
            "Place",
            "Off",
            // Signs.
            "🔍",
            "🔎",
            "⚙",
            "⚙\u{fe0f}",
            "🏠",
            "⌂",
            "🔔",
            "★",
            "☆",
            "⭐",
            "⏸",
            "⏯",
            "▶\u{fe0f}",
            "⏵",
            "↻",
            "⟳",
            "🔄",
        ] {
            check(vec![
                (button(name), Press, Go),
                (json!({"text": name}), Press, Go),
            ]);
        }
        check(vec![(button("❌"), Press, Ask), (button("⏹"), Press, Ask)]);
    }

    #[test]
    fn addresses_may_end_with_the_word() {
        let of = |address: &str| kind(&judge_address(&Url::parse(address).unwrap()));
        for rest in [
            "/logoff",
            "/destroy",
            "/cikis",
            "/%C3%A7%C4%B1k%C4%B1%C5%9F",
            "/sil",
            "/trash",
            "/confirm-delete",
            "/do_delete",
            "/doDelete",
            "/email_unsubscribe",
            "/user-log-out",
            "/deleteall",
            "/logoutall",
            "/a?do=confirm_delete",
            "/a?q=%2Flogout",
            "/a?q=/logout",
            "/a?s=%252Flogout",
            "/a?k=x&do=trash",
            "/#/a?q=/delete",
            "/a?do=delete#:~:text=how",
        ] {
            let address = format!("https://site.example{rest}");
            assert_eq!(of(&address), Ask, "{address}");
        }
        for rest in [
            "/how-to-delete-files",
            "/undo-delete",
            "/silgi",
            "/basil",
            "/trashed",
            "/destroyer",
            "/results?search_query=delete",
            "/s?k=remove+stains",
            "/search?as_q=logout",
            "/a#:~:text=delete",
            "/a#part:~:text=log%20out,delete",
        ] {
            let address = format!("https://site.example{rest}");
            assert_eq!(of(&address), Go, "{address}");
        }
        let long = format!("https://site.example/{}", "a-".repeat(200_000));
        assert_eq!(of(&long), Go);
    }

    #[test]
    fn a_question_shows_the_name_and_what_is_seen() {
        let says = |given: Value, act: Act| match judge(Some(&element(given)), &act) {
            Verdict::Ask(text) => text,
            verdict => panic!("{verdict:?}"),
        };
        for (given, expected) in [
            (
                json!({"name": "Sil", "text": "Next"}),
                "press “Sil” on https://example.com (it shows “Next”)",
            ),
            (
                json!({"name": "Go on", "text": "Weiter", "submits": true}),
                "press “Go on” on https://example.com (it shows “Weiter”, sends a form)",
            ),
            // Nothing new in the other one.
            (
                json!({"name": "Sil", "text": "Sil"}),
                "press “Sil” on https://example.com",
            ),
            (
                json!({"name": "Delete account", "text": "Delete"}),
                "press “Delete account” on https://example.com",
            ),
            (
                json!({"name": "Sil", "text": "\u{e001}\u{2800}"}),
                "press “Sil” on https://example.com",
            ),
        ] {
            assert_eq!(says(given, Press), expected);
        }
        let long = "Delete this ".repeat(50);
        let text = says(json!({"name": long, "text": long}), Press);
        assert!(!text.contains("it shows"), "{text}");
        let marks = format!("Sil{}", "\u{336}".repeat(500));
        assert!(says(button(&marks), Press).chars().count() < 50);
    }
}
