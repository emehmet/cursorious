//! What agents have done, for the user to look up in the menu. It is only kept in memory,
//! and no agent can read it. What was typed or filled in is not part of it.
use crate::{
    chrome::{run::action_header, sites::Site},
    hands, turkish,
};
use objc2::{rc::Retained, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSFont, NSTextView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDateFormatterStyle, NSPoint, NSRect, NSSize, NSString,
};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};

const MOST_CALLS: usize = 200;
const MOST_QUESTIONS: usize = 60;
/// Of one step, and how long each may be.
const MOST_NAMES: usize = 8;
const LONGEST_NAME: usize = 80;
const LONGEST_QUESTION: usize = 480;

/// One call of an agent.
struct Call {
    id: u64,
    time: String,
    agent: String,
    /// The application, and for a tab its site.
    place: String,
    steps: Vec<(&'static str, Vec<String>)>,
    /// The answer is `None` when there was none, or none here.
    questions: Vec<(String, Option<bool>)>,
    /// `None` while it runs.
    end: Option<End>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Done,
    Stopped(At),
    Refused(At),
    Failed(At),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    /// Before any step.
    First,
    /// This one of so many.
    Step(u32, u32),
    /// All of them had run.
    Last,
    Unknown,
}

/// The newest is the last.
struct Calls {
    count: u64,
    all: VecDeque<Call>,
}
static CALLS: Mutex<Calls> = Mutex::new(Calls {
    count: 0,
    all: VecDeque::new(),
});
fn calls() -> MutexGuard<'static, Calls> {
    CALLS.lock().unwrap_or_else(|e| e.into_inner())
}

impl Calls {
    /// `args` have been checked already.
    fn begin(&mut self, time: String, agent: &str, args: &Value) -> u64 {
        self.count += 1;
        let site = args["url"].as_str().and_then(|url| Site::of(url).ok());
        let app = short(args["app"].as_str().unwrap_or_default(), LONGEST_NAME);
        self.all.push_back(Call {
            id: self.count,
            time,
            agent: agent.into(),
            place: site.map_or(app, |site| site.to_string()),
            steps: steps(&args["steps"]),
            questions: Vec::new(),
            end: None,
        });
        if self.all.len() > MOST_CALLS {
            self.all.pop_front();
        }
        self.count
    }
    /// Only one call runs at a time, and so it is the last one that asks.
    fn asked(&mut self, header: &str, message: &str, answer: Option<bool>) {
        let running = self.all.back_mut().filter(|call| call.end.is_none());
        let Some(call) = running.filter(|call| call.questions.len() < MOST_QUESTIONS) else {
            return;
        };
        // All steps that are asked about stand below each other. Any other message begins
        // with a sentence, or with a line that only announces a text or a file.
        let mut lines = message
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        let is_steps = [true, false].into_iter().any(|turkish| {
            let known = action_header("\0", turkish);
            let (before, after) = known.split_once('\0').unwrap_or_default();
            header.starts_with(before) && header.ends_with(after)
        });
        let what = match is_steps {
            true => lines.collect::<Vec<_>>().join(", "),
            false => lines
                .next()
                .filter(|line| !line.ends_with(':'))
                .unwrap_or_default()
                .into(),
        };
        let question = format!("{} {what}", header.trim());
        let question = short(question.trim(), LONGEST_QUESTION);
        call.questions.push((question, answer));
    }
    fn end(&mut self, id: u64, result: &Result<Value, String>) {
        let Some(call) = self.all.iter_mut().rfind(|call| call.id == id) else {
            return;
        };
        let site = result.as_ref().ok().and_then(|r| r["url"].as_str());
        if let Some(site) = site.and_then(|url| Site::of(url).ok()) {
            call.place = site.to_string();
        }
        call.end = Some(match result {
            Ok(_) => End::Done,
            Err(error) => how_it_ended(error),
        });
    }
}

/// Never the reason itself, as it may hold what the page or the window says.
fn how_it_ended(error: &str) -> End {
    let line = error.lines().next().unwrap_or_default();
    let step = line.strip_prefix("Step ").and_then(|rest| {
        let (step, rest) = rest.split_once(" of ")?;
        let (all, _) = rest.split_once(' ')?;
        Some(At::Step(step.parse().ok()?, all.parse().ok()?))
    });
    let is_all = line.starts_with("Step 1 ran. After it: ")
        || (line.starts_with("All ") && line.contains(" ran. "))
        || line.ends_with("The steps of this call had already run.");
    let is_stopped = line.contains("Stopped by the user");
    let at = match step {
        _ if line.contains("None of the steps has run") => At::First,
        Some(step) => step,
        None if is_all => At::Last,
        None if is_stopped => At::Unknown,
        None => At::First,
    };
    if is_stopped {
        End::Stopped(at)
    } else if line.contains("did not allow") {
        End::Refused(at)
    } else {
        End::Failed(at)
    }
}

fn short(text: &str, max: usize) -> String {
    hands::clean(&text.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

/// What each step was about, by its name in the tools. Steps of one kind in a row are one.
fn steps(steps: &Value) -> Vec<(&'static str, Vec<String>)> {
    let mut all: Vec<(&'static str, Vec<String>)> = Vec::new();
    let steps = steps.as_array().into_iter().flatten();
    for (kind, value) in steps.filter_map(Value::as_object).flatten() {
        let (kind, names) = match &**kind {
            "press" => ("press", names(value)),
            "click" | "double_click" | "right_click" | "shift_click" | "cmd_click" => {
                ("click", names(value))
            }
            "menu" => ("menu", vec![names(value).join(" > ")]),
            "fill" => {
                let fields = value.as_object().into_iter().flatten();
                ("fill", fields.map(|(name, _)| name.clone()).collect())
            }
            // A single letter is typed by it, also with shift or alt.
            "key" => {
                let is_named = |key: &&str| {
                    let last = key.rsplit('+').next().unwrap_or_default();
                    let is_command = key.contains("cmd+") || key.contains("ctrl+");
                    last.chars().count() > 1 || (is_command && key.is_ascii())
                };
                let key = value.as_str().filter(is_named);
                ("key", key.map(String::from).into_iter().collect())
            }
            "type" | "type_ring" => ("type", vec![]),
            "go" => {
                let site = value.as_str().and_then(|url| Site::of(url).ok());
                (
                    "go",
                    site.map(|site| site.to_string()).into_iter().collect(),
                )
            }
            "files" => {
                let last = |path: &String| path.rsplit('/').next().unwrap_or_default().to_string();
                ("files", names(value).iter().map(last).collect())
            }
            "move" | "drag" | "drag_to" => ("drag", vec![]),
            "scroll" => ("scroll", vec![]),
            "close_tab" => ("close_tab", vec![]),
            _ => continue,
        };
        // Behind a field `look` shows what it holds.
        let name = |name: &String| {
            name.split(" = \"")
                .next()
                .map(|one| short(one, LONGEST_NAME))
        };
        let names = names.iter().filter_map(name);
        match all.last_mut().filter(|last| last.0 == kind) {
            Some(last) => last.1.extend(names),
            None => all.push((kind, names.collect())),
        }
    }
    all
}
/// One or several. Points have none.
fn names(value: &Value) -> Vec<String> {
    match value {
        Value::String(name) => vec![name.clone()],
        Value::Array(all) => all
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => vec![],
    }
}

/// A call begins. The answer is for `end`.
pub fn begin(agent: &str, args: &Value) -> u64 {
    let time = NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
        &NSDate::now(),
        NSDateFormatterStyle::NoStyle,
        NSDateFormatterStyle::MediumStyle,
    );
    calls().begin(time.to_string(), agent, args)
}
pub fn asked(header: &str, message: &str, answer: Option<bool>) {
    calls().asked(header, message, answer);
}
pub fn end(id: u64, result: &Result<Value, String>) {
    calls().end(id, result);
}

// ----------------------------------------------------------------- the window

/// What was done, or what was to be done when not all of it ran.
fn verb(kind: &str, is_done: bool, turkish: bool) -> &'static str {
    let (done, wanted, done_en, wanted_en) = match kind {
        "read" => ("okudu", "okuyacaktı", "read it", "was to read it"),
        "press" => ("bastı", "basacaktı", "pressed", "was to press"),
        "click" => ("tıkladı", "tıklayacaktı", "clicked", "was to click"),
        "menu" => (
            "menüden seçti",
            "menüden seçecekti",
            "chose from the menu",
            "was to choose from the menu",
        ),
        "fill" => (
            "alan doldurdu",
            "alan dolduracaktı",
            "filled in",
            "was to fill in",
        ),
        "key" => (
            "tuşa bastı",
            "tuşa basacaktı",
            "pressed a key",
            "was to press a key",
        ),
        "type" => (
            "yazı yazdı",
            "yazı yazacaktı",
            "typed a text",
            "was to type a text",
        ),
        "go" => (
            "sayfa açtı",
            "sayfa açacaktı",
            "opened a page",
            "was to open a page",
        ),
        "files" => (
            "dosya verdi",
            "dosya verecekti",
            "gave a file",
            "was to give a file",
        ),
        "drag" => ("sürükledi", "sürükleyecekti", "dragged", "was to drag"),
        "scroll" => ("kaydırdı", "kaydıracaktı", "scrolled", "was to scroll"),
        _ => (
            "sekmesini kapattı",
            "sekmesini kapatacaktı",
            "closed its tab",
            "was to close its tab",
        ),
    };
    match (is_done, turkish) {
        (true, true) => done,
        (false, true) => wanted,
        (true, false) => done_en,
        (false, false) => wanted_en,
    }
}

fn told(all: &VecDeque<Call>, turkish: bool) -> String {
    let mut text = String::from(match turkish {
        true => "En yeni iş en üstte. Bu liste yalnızca bellekte durur: diske yazılmaz, yapay zekâ onu göremez ve Cursorious kapanınca silinir. Yapay zekânın yazdığı metinler ayrıca yazılmaz, ama bir adın ya da sorunun içinde geçebilir.\n",
        false => "The newest is at the top. This list is only kept in memory: it is not written to the disk, no agent can see it, and it is gone when Cursorious quits. What the agent typed is not listed, but a name or a question can contain it.\n",
    });
    if all.is_empty() {
        text += if turkish {
            "\nHenüz bir şey yapılmadı.\n"
        } else {
            "\nNothing has been done yet.\n"
        };
    }
    for call in all.iter().rev() {
        text += &format!("\n{}  {}  {}\n", call.time, call.agent, call.place);
        let is_done = matches!(
            call.end,
            Some(
                End::Done | End::Stopped(At::Last) | End::Refused(At::Last) | End::Failed(At::Last)
            )
        );
        if call.steps.is_empty() {
            text += &format!("    {}\n", verb("read", is_done, turkish));
        }
        for (kind, names) in &call.steps {
            let mut shown: Vec<String> = names
                .iter()
                .take(MOST_NAMES)
                .map(|n| format!("“{n}”"))
                .collect();
            if let more @ 1.. = names.len().saturating_sub(MOST_NAMES) {
                shown.push(format!("+{more}"));
            }
            let colon = if shown.is_empty() { "" } else { ": " };
            text += &format!(
                "    {}{colon}{}\n",
                verb(kind, is_done, turkish),
                shown.join(", ")
            );
        }
        for (question, answer) in &call.questions {
            let answer = match (answer, turkish) {
                (Some(true), true) => "izin verdin",
                (Some(false), true) => "izin vermedin",
                (None, true) => "burada yanıt verilmedi",
                (Some(true), false) => "you allowed it",
                (Some(false), false) => "you did not allow it",
                (None, false) => "no answer here",
            };
            text += &format!("    ? {question} → {answer}\n");
        }
        let (how, at) = match (call.end, turkish) {
            (None, true) => ("sürüyor", At::First),
            (None, false) => ("still running", At::First),
            (Some(End::Done), true) => ("tamamlandı", At::First),
            (Some(End::Done), false) => ("done", At::First),
            (Some(End::Stopped(at)), true) => ("sen durdurdun", at),
            (Some(End::Stopped(at)), false) => ("stopped by you", at),
            (Some(End::Refused(at)), true) => ("izin verilmediği için bitti", at),
            (Some(End::Refused(at)), false) => ("ended, as it was not allowed", at),
            (Some(End::Failed(at)), true) => ("yapılamadı", at),
            (Some(End::Failed(at)), false) => ("failed", at),
        };
        let end = match (at, turkish) {
            _ if call.steps.is_empty() => how.into(),
            (At::First, _) => how.into(),
            (At::Step(step, all), true) => {
                format!("{how}: {all} adımdan {step}. adımda kaldı, sonrakiler çalışmadı")
            }
            (At::Step(step, all), false) => {
                format!("{how}: at step {step} of {all}, those after it did not run")
            }
            (At::Last, true) => format!("{how}, ama adımların hepsi çalışmıştı"),
            (At::Last, false) => format!("{how}, but all steps had run"),
            (At::Unknown, true) => format!("{how}, adımların bir kısmı çalışmış olabilir"),
            (At::Unknown, false) => format!("{how}, some of the steps may have run"),
        };
        text += &format!("    = {end}\n");
    }
    text
}

thread_local! {
    /// Only one, which stays when it is closed.
    static WINDOW: RefCell<Option<(Retained<NSWindow>, Retained<NSTextView>)>> = const { RefCell::new(None) };
}

/// The whole list as the user sees it.
pub fn text() -> String {
    told(&calls().all, turkish())
}

/// The menu item.
pub fn show(mtm: MainThreadMarker) {
    let text = NSString::from_str(&text());
    WINDOW.with_borrow_mut(|known| {
        let (window, view) = known.get_or_insert_with(|| window(mtm));
        view.setString(&text);
        view.scrollRangeToVisible((0..0).into());
        NSApplication::sharedApplication(mtm).activate();
        window.makeKeyAndOrderFront(None);
    });
}
fn window(mtm: MainThreadMarker) -> (Retained<NSWindow>, Retained<NSTextView>) {
    let place = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 460.0));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            place,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // It is kept here and shown again.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(title(turkish()).trim_end_matches('…')));
    let scroll = NSTextView::scrollableTextView(mtm);
    let view = scroll
        .documentView()
        .and_then(|view| view.downcast::<NSTextView>().ok());
    let view = view.expect("a text view");
    view.setEditable(false);
    view.setTextContainerInset(NSSize::new(10.0, 10.0));
    view.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    window.setContentView(Some(&scroll));
    window.center();
    (window, view)
}
pub fn title(turkish: bool) -> &'static str {
    if turkish {
        "Yapay zekâ ne yaptı…"
    } else {
        "What the agent did…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn empty() -> Calls {
        Calls {
            count: 0,
            all: VecDeque::new(),
        }
    }

    #[test]
    fn a_call_is_told_without_what_was_typed() {
        let mut calls = empty();
        let args = json!({"app": "Google Chrome", "tab": "3", "steps": [
            {"press": ["Bold", "Delete (in \"Buy milk\")"]}, {"press": "Save#2"}, {"click": [10, 20]},
            {"fill": {"Card": "hunter22", "Seats": "4"}}, {"type": "hunter22"}, {"key": "h"}, {"key": "cmd+s"},
            {"wait_text": "hunter22"}, {"menu": ["File", "Save"]}, {"go": "https://a.example/?q=hunter22"},
            {"files": ["/Users/ada/hunter22/letter.pdf"]}, {"close_tab": true},
        ]});
        let id = calls.begin("14:05".into(), "Claude", &args);
        calls.asked(
            "Do this in “Google Chrome”?",
            "press “Delete”\npress “Send”",
            Some(true),
        );
        calls.asked(
            "“https://a.example” asks",
            "The question of the page:\n“hunter22”\n\nMore",
            None,
        );
        calls.asked("Use it?", "It can read it.\nMore", Some(true));
        calls.asked("And this?", "", Some(false));
        let running = told(&calls.all, false);
        assert!(running.contains("= still running"), "{running}");
        assert!(running.contains("    was to press: “Bold”"), "{running}");
        calls.end(
            id,
            &Ok(json!({"url": "https://shop.example/cart?q=hunter22", "texts": ["hunter22"]})),
        );
        // Nothing is asked for it any more.
        calls.asked("Late", "", Some(true));
        let text = told(&calls.all, false);
        let (_, text) = text.split_once("\n\n").unwrap();
        assert_eq!(
            text,
            "14:05  Claude  https://shop.example
    pressed: “Bold”, “Delete (in \"Buy milk\")”, “Save#2”
    clicked
    filled in: “Card”, “Seats”
    typed a text
    pressed a key: “cmd+s”
    chose from the menu: “File > Save”
    opened a page: “https://a.example”
    gave a file: “letter.pdf”
    closed its tab
    ? Do this in “Google Chrome”? press “Delete”, press “Send” → you allowed it
    ? “https://a.example” asks → no answer here
    ? Use it? It can read it. → you allowed it
    ? And this? → you did not allow it
    = done
"
        );
    }

    #[test]
    fn a_name_is_told_without_what_a_field_holds() {
        let mut calls = empty();
        let args = json!({"app": "Mail", "steps": [
            {"press": ["Note [TextArea] = \"my hunter22\" (in \"Eva\")", "4"]},
            {"fill": {"[TextArea] = \"Dear hunter22\"": ""}},
            {"key": "shift+H"}, {"key": "alt+q"}, {"key": "ctrl+a"}, {"key": "return"}, {"key": "ö"},
        ]});
        calls.begin(String::new(), "AI", &args);
        let text = told(&calls.all, false);
        assert!(
            text.contains(
                "    was to press: “Note [TextArea]”, “4”
    was to fill in: “[TextArea]”
    was to press a key: “ctrl+a”, “return”
"
            ),
            "{text}"
        );
        assert!(!text.contains("hunter22"));
    }

    #[test]
    fn what_did_not_run_is_not_told_as_done() {
        let mut calls = empty();
        let args = json!({"app": "Mail", "steps": [{"press": "Archive"}, {"press": "Delete"}, {"press": "Send"}]});
        let id = calls.begin(String::new(), "AI", &args);
        let error = "Step 2 of 3 failed: The user did not allow this action. Step 1 ran.";
        calls.end(id, &Err(error.into()));
        let [tr, en] = [true, false].map(|turkish| told(&calls.all, turkish));
        assert!(en.contains("was to press: ") && !en.contains("    pressed"));
        assert!(en.contains("= ended, as it was not allowed: at step 2 of 3"));
        assert!(tr.contains("basacaktı: ") && !tr.contains("bastı"));
        assert!(tr.contains("3 adımdan 2. adımda kaldı"));
        // The press was sent, and what came of it was refused.
        let id = calls.begin(
            String::new(),
            "AI",
            &json!({"app": "B", "steps": [{"press": "Pay"}]}),
        );
        let error = "Step 1 ran. After it: The user did not allow https://a.example.";
        calls.end(id, &Err(error.into()));
        let text = told(&calls.all, false);
        assert!(text.contains("    pressed: “Pay”\n    = ended, as it was not allowed, but all"));
    }

    #[test]
    fn the_end_is_told_without_what_the_page_says() {
        for (error, expected) in [
            (
                "Step 2 of 3 failed: There is no \"hunter22\".\nThe page now: did not allow",
                End::Failed(At::Step(2, 3)),
            ),
            (
                "Step 2 of 3 failed: The user did not allow this action. Step 1 ran.",
                End::Refused(At::Step(2, 3)),
            ),
            ("Stopped by the user.", End::Stopped(At::Unknown)),
            (
                "Stopped by the user. The steps of this call had already run.",
                End::Stopped(At::Last),
            ),
            (
                "Step 1 ran. After it: The user did not allow https://a.example.",
                End::Refused(At::Last),
            ),
            (
                "All 3 steps ran. After them: The page",
                End::Failed(At::Last),
            ),
            ("All steps ran. The window", End::Failed(At::Last)),
            (
                "Step 3 of 4 does not work in a tab. None of the steps has run.",
                End::Failed(At::First),
            ),
            ("The application is not running.", End::Failed(At::First)),
            ("Step x of 3", End::Failed(At::First)),
            ("", End::Failed(At::First)),
        ] {
            let mut calls = empty();
            let id = calls.begin(String::new(), "AI", &json!({"app": "Mail"}));
            calls.end(id, &Err(error.into()));
            assert_eq!(calls.all[0].end, Some(expected), "{error}");
            for turkish in [true, false] {
                assert!(!told(&calls.all, turkish).contains("hunter22"));
            }
        }
    }

    #[test]
    fn the_newest_come_first_and_the_oldest_go() {
        let mut calls = empty();
        for i in 0..MOST_CALLS + 5 {
            let many: Vec<String> = (0..20).map(|n| format!("{n}{}", "x".repeat(500))).collect();
            let args = json!({"app": format!("App {i}"), "steps": [{"press": many}]});
            let id = calls.begin(String::new(), "AI", &args);
            for _ in 0..MOST_QUESTIONS + 5 {
                calls.asked(&"y".repeat(5000), "z", Some(true));
            }
            calls.end(id, &Ok(json!({})));
        }
        assert_eq!(calls.all.len(), MOST_CALLS);
        assert_eq!(calls.all[0].questions.len(), MOST_QUESTIONS);
        // One that is gone already changes nothing.
        calls.end(1, &Err("Stopped by the user.".into()));
        let text = told(&calls.all, true);
        assert!(text.find("App 204").unwrap() < text.find("App 203").unwrap());
        assert!(!text.contains("App 4\n") && text.contains("+12") && !text.contains("durdurdun"));
        assert!(text.lines().all(|line| line.chars().count() < 900));
    }
}
