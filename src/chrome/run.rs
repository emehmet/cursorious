//! Runs one call in tabs of Chrome: what the user is asked, what happens there
//! meanwhile, and what the agent gets to see. The extension only carries out.
use super::{
    channel::{self, Channel, Event, Failure},
    page::{describe, Page},
    sites::{web, Allowed, Site},
};
use crate::{
    direct,
    guard::Guard,
    hands::{clean, shorten, Step},
    stop, turkish,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use url::Url;

/// How long the extension may take. The time of the user does not count.
const QUICK: Duration = Duration::from_secs(5);
const ATTACH: Duration = Duration::from_secs(15);
/// Until the server of the page answers.
const GO: Duration = Duration::from_secs(30);
/// The extension gives up a little earlier itself, see read.js.
const READ: Duration = Duration::from_secs(8);
/// A page can cause events without end.
const MOST_EVENTS: usize = 50;
const SECRET_SITE: &str = "The address of this page contains something that is secret in the page, so its site cannot be checked and nothing is shown.";
const NO_PAGE: &str = "This tab shows no page of the web, and only those can be used.";

pub enum Target {
    List,
    New(Url),
    Number(u32),
}
pub struct Args {
    pub target: Target,
    /// `None` only looks.
    pub steps: Option<Vec<Step>>,
    pub positions: bool,
}

// ----------------------------------------------------------------- questions

/// What only the user decides. `false` is also the answer when there is none.
pub trait Questions {
    #[allow(dead_code)] // Task 8
    fn risky(&mut self, what: &str) -> bool;
    /// `address`: it is about to be opened.
    fn site(&mut self, site: &Site, address: Option<&str>) -> bool;
    fn tab(&mut self, site: &Site, title: &str) -> bool;
    #[allow(dead_code)] // Task 9
    fn leave(&mut self, site: &Site) -> bool;
    #[allow(dead_code)] // Task 9
    fn confirm(&mut self, site: &Site, text: &str) -> bool;
}

/// Shows a header and a message, and blocks until the user allows it or not. The
/// number is the value of the stop counter.
pub type Ask = Arc<dyn Fn(&str, &str, u64) -> bool + Send + Sync>;

pub struct Dialogs {
    pub ask: Ask,
    pub ticket: u64,
}
impl Questions for Dialogs {
    fn site(&mut self, site: &Site, address: Option<&str>) -> bool {
        let (header, message) = site_question(site, address, turkish());
        (self.ask)(&header, &message, self.ticket)
    }
    fn tab(&mut self, site: &Site, title: &str) -> bool {
        let (header, message) = tab_question(site, title, turkish());
        (self.ask)(&header, &message, self.ticket)
    }
    // Nothing asks these yet, and until then the answer is no.
    fn risky(&mut self, _what: &str) -> bool {
        false
    }
    fn leave(&mut self, _site: &Site) -> bool {
        false
    }
    fn confirm(&mut self, _site: &Site, _text: &str) -> bool {
        false
    }
}

const LASTS: &str = "This lasts until Cursorious quits or you press Esc twice.";
const LASTS_TR: &str = "Cursorious kapanana ya da Esc’e iki kez basana kadar geçerlidir.";

fn site_question(site: &Site, address: Option<&str>, turkish: bool) -> (String, String) {
    let site = site_shown(site);
    let (header, general) = if turkish {
        (
            format!("Yapay zekâ “{site}” sitesini kullansın mı?"),
            format!("Chrome’da bu sitenin sayfalarını okuyabilir ve kullanabilir. {LASTS_TR}"),
        )
    } else {
        (
            format!("Let the AI agent use “{site}”?"),
            format!("It can read and use the pages of this site in Chrome. {LASTS}"),
        )
    };
    let message = match (address.map(|a| address_shown(a, turkish)), turkish) {
        (None, _) => general,
        (Some(address), true) => format!(
            "Şu adres açılacak. Adres, siteye bilgi de taşıyabilir:\n{address}\n\n{general}"
        ),
        (Some(address), false) => format!(
            "This address will be opened. It may carry data to the site:\n{address}\n\n{general}"
        ),
    };
    (header, message)
}

fn tab_question(site: &Site, title: &str, turkish: bool) -> (String, String) {
    // The page chooses its title, but not its site.
    let (title, site) = (quoted(title, 80), site_shown(site));
    if turkish {
        (
            format!("Yapay zekâ senin “{title}” sekmende çalışsın mı?"),
            format!("Sekmedeki site: {site}\n\nYapay zekâ bu sekmede düğmelere basabilir, yazı yazabilir ve başka sayfa açabilir. {LASTS_TR}"),
        )
    } else {
        (
            format!("Let the AI agent work in your tab “{title}”?"),
            format!("The site in this tab: {site}\n\nThe agent can press controls, type and open other pages in this tab. {LASTS}"),
        )
    }
}

/// Words go to a search engine, so they are shown every time.
pub(super) fn search_question(words: &str, turkish: bool) -> (String, String) {
    const LONGEST: usize = 600;
    let more = words.chars().count().saturating_sub(LONGEST);
    let words = quoted(words, LONGEST);
    let left_out = match (more, turkish) {
        (0, _) => String::new(),
        (_, true) => format!(" (ve {more} karakter daha)"),
        (_, false) => format!(" (and {more} more characters)"),
    };
    if turkish {
        (
            "Yapay zekâ bunu arasın mı?".into(),
            format!("Chrome bu sözleri arama motoruna gönderecek:\n“{words}”{left_out}"),
        )
    } else {
        (
            "Let the AI agent search for this?".into(),
            format!("Chrome will send these words to the search engine:\n“{words}”{left_out}"),
        )
    }
}

/// Return in the address bar of Chrome, for a site that is allowed already.
pub(super) fn address_question(address: &str, turkish: bool) -> (String, String) {
    let address = address_shown(address, turkish);
    match turkish {
        true => (
            "Yapay zekâ bu adresi açsın mı?".into(),
            format!("Chrome şu adresi açacak. Adres, siteye bilgi de taşıyabilir:\n{address}"),
        ),
        false => (
            "Let the AI agent open this address?".into(),
            format!("Chrome will open this address. It may carry data to the site:\n{address}"),
        ),
    }
}

/// A key is about to press the control that has the keyboard.
pub(super) fn action_question(app: &str, name: &str, turkish: bool) -> (String, String) {
    let name = quoted(name, 160);
    let message = match (name.is_empty(), turkish) {
        (true, true) => "Adı olmayan bir düğmeye basılacak".into(),
        (true, false) => "press a control without a name".into(),
        (false, true) => format!("“{name}” düğmesine basılacak"),
        (false, false) => format!("press “{name}”"),
    };
    (action_header(app, turkish), message)
}
/// Return may send what a field holds.
pub(super) fn return_question(app: &str, name: &str, turkish: bool) -> (String, String) {
    let name = quoted(name, 160);
    let message = match (name.is_empty(), turkish) {
        (true, true) => "Bir yazı alanında Return tuşuna basılacak".into(),
        (true, false) => "press return in a text field".into(),
        (false, true) => format!("“{name}” alanında Return tuşuna basılacak"),
        (false, false) => format!("press return in “{name}”"),
    };
    (action_header(app, turkish), message)
}
pub fn action_header(app: &str, turkish: bool) -> String {
    match turkish {
        true => format!("“{app}” içinde bu yapılsın mı?"),
        false => format!("Do this in “{app}”?"),
    }
}

/// A text of a page as part of a question. It cannot end the quotation marks
/// around it, begin a line or turn the direction of the writing.
fn quoted(text: &str, max: usize) -> String {
    let plain = text.chars().filter_map(|c| match c {
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' => None,
        '\u{61c}' | '\u{ad}' | '\u{feff}' | '\u{180e}' | '\u{e0000}'..='\u{e007f}' => None,
        // Letters, but nothing is to be seen of them.
        '\u{3164}' | '\u{115f}' | '\u{1160}' | '\u{ffa0}' => None,
        '"' | '«' | '»' | '\u{201c}'..='\u{201f}' | '\u{2033}' | '\u{ff02}' => Some('\''),
        '\u{275d}' | '\u{275e}' | '\u{301d}'..='\u{301f}' => Some('\''),
        c if c.is_control() || c.is_whitespace() => Some(' '),
        c => Some(c),
    });
    let plain: String = plain.collect();
    clean(plain.trim(), max)
}
/// Without the beginning of a very long name, as its end says whose it is.
fn site_shown(site: &Site) -> String {
    const LONGEST: usize = 90;
    let site = site.to_string();
    let (scheme, host) = site.split_once("://").unwrap_or_default();
    // Other alphabets are written as xn--, so every byte is a character.
    match host.len().checked_sub(LONGEST) {
        Some(cut @ 1..) => format!("{scheme}://…{}", &host[cut..]),
        _ => site,
    }
}
/// Says how much is missing, or what is carried could hide at the end.
fn address_shown(address: &str, turkish: bool) -> String {
    const LONGEST: usize = 600;
    // Has neither spaces nor line breaks nor other alphabets.
    let address = web(address).map_or(String::new(), |url| url.to_string());
    let more = address.chars().count().saturating_sub(LONGEST);
    match (more, turkish) {
        (0, _) => address,
        (_, true) => format!("{} (ve {more} karakter daha)", clean(&address, LONGEST)),
        (_, false) => format!("{} (and {more} more characters)", clean(&address, LONGEST)),
    }
}

// ----------------------------------------------------------------- the call

/// A tab as the extension lists it.
#[derive(Deserialize)]
struct Listed {
    tab: i64,
    url: String,
    title: String,
}
/// Every call begins with this or with a new tab, and nothing is attached then. So
/// what has happened before is over.
fn tabs_of(channel: &Channel, ticket: u64) -> Result<Vec<Listed>, Failure> {
    let answer = channel.request(ticket, "tabs", json!({}), QUICK, &mut |_| Ok(()))?;
    let unclear = |_| Failure::Refused("The extension has sent a list that cannot be read.".into());
    serde_json::from_value(answer).map_err(unclear)
}

/// Blocks until the end. `allowed` has to be renewed for this call.
pub fn call(
    allowed: &mut Allowed,
    questions: &mut dyn Questions,
    client: &str,
    args: &Args,
) -> Result<Value, String> {
    match &args.target {
        Target::List => list(allowed),
        Target::New(url) => open(allowed, questions, client, url, args),
        Target::Number(number) => use_tab(allowed, questions, *number, args),
    }
}

fn list(allowed: &Allowed) -> Result<Value, String> {
    let (mut tabs, mut problems) = (Vec::new(), Vec::new());
    for channel in channel::all() {
        let theirs = match tabs_of(&channel, allowed.ticket) {
            Ok(theirs) => theirs,
            Err(Failure::Stopped) => return Err(Failure::Stopped.to_string()),
            // Another profile may still answer.
            Err(e) => {
                problems.push(e.to_string());
                continue;
            }
        };
        for tab in theirs {
            // Pages of Chrome itself and files cannot be used.
            let Ok(site) = Site::of(&tab.url) else {
                continue;
            };
            let number = channel::tab_number(&channel, tab.tab);
            let mut entry = vec![json!(number), json!(site.to_string())];
            if allowed.may(&site) || allowed.own.contains(&number) {
                entry.push(json!(shorten(&tab.title)));
            }
            tabs.push(entry);
        }
    }
    if tabs.is_empty() && !problems.is_empty() {
        return Err(problems.remove(0));
    }
    let mut result = json!({"tabs": tabs});
    if !problems.is_empty() {
        result["not_listed"] = json!(problems);
    }
    Ok(result)
}

fn open(
    allowed: &mut Allowed,
    questions: &mut dyn Questions,
    client: &str,
    url: &Url,
    args: &Args,
) -> Result<Value, String> {
    let site = Site::from(url);
    allowed.site(&site, || questions.site(&site, Some(url.as_str())))?;
    let channel = channel::for_new_tab().ok_or_else(channel::why_none)?;
    let group = json!({"group": client});
    let answer = channel.request(allowed.ticket, "open", group, QUICK, &mut |_| Ok(()));
    let answer = answer.map_err(|e| e.to_string())?;
    let chrome_tab = answer["tab"].as_i64();
    let chrome_tab = chrome_tab.ok_or("The extension has not said which tab it has opened.")?;
    let number = channel::tab_number(&channel, chrome_tab);
    allowed.own.insert(number);
    let ticket = allowed.ticket;
    let tab = Tab {
        channel,
        chrome_tab,
        number,
        allowed,
    };
    let result = work(tab, questions, Some(url), args);
    // Or the agent would open another one.
    result.map_err(|e| match stop::count() == ticket {
        true => format!("{e} The new tab is {number}."),
        false => e,
    })
}

fn use_tab(
    allowed: &mut Allowed,
    questions: &mut dyn Questions,
    number: u32,
    args: &Args,
) -> Result<Value, String> {
    let gone = || format!("There is no tab {number}. Look again with \"tab\": \"list\".");
    let (channel, chrome_tab) = channel::find_tab(number).ok_or_else(gone)?;
    let tabs = tabs_of(&channel, allowed.ticket).map_err(|e| e.to_string())?;
    let tab = tabs.into_iter().find(|t| t.tab == chrome_tab);
    let tab = tab.ok_or_else(gone)?;
    let site = Site::of(&tab.url).map_err(|_| NO_PAGE)?;
    allowed.site(&site, || questions.site(&site, None))?;
    if args.steps.is_some() {
        let title = match quoted(&tab.title, 80).is_empty() {
            true => site.to_string(),
            false => tab.title,
        };
        allowed.tab(number, || questions.tab(&site, &title))?;
    }
    let tab = Tab {
        channel,
        chrome_tab,
        number,
        allowed,
    };
    work(tab, questions, None, args)
}

/// Chrome may come to the front by itself while the user is elsewhere.
fn keep_user(chrome: i32) -> Option<Guard> {
    // Tests have no Chrome, and the user goes on with their work meanwhile.
    if cfg!(test) {
        return None;
    }
    let user = direct::front_pid();
    (user != Some(chrome)).then(|| Guard::start(chrome, user))
}

/// Everything from attaching to letting go. The sites are allowed by now.
fn work(
    tab: Tab,
    questions: &mut dyn Questions,
    url: Option<&Url>,
    args: &Args,
) -> Result<Value, String> {
    let _guard = keep_user(tab.channel.pid());
    let _working = tab.channel.work(tab.chrome_tab);
    let mut run = Run::new(tab, questions, args.steps.is_some());
    run.attach()?;
    if let Some(url) = url {
        run.go(url)?;
    }
    if let Some(steps) = args.steps.as_ref().filter(|steps| !steps.is_empty()) {
        run.steps(steps)?;
    }
    let started = Instant::now();
    let page = run.read()?;
    let mut result = describe(&page, run.tab.number, args.positions, started);
    if !run.page_said.is_empty() {
        result["page_said"] = json!(run.page_said);
    }
    Ok(result)
}

/// The site a page has to be allowed for. One that was not read names it itself,
/// and its address may be of another one already.
fn page_site(page: &Page) -> Result<Site, String> {
    // Put there by read.js for a secret. In the name of the site it is not valid.
    let is_hidden = page.url.contains("[hidden]");
    let why = if is_hidden { SECRET_SITE } else { NO_PAGE };
    let site = Site::of(&page.url).map_err(|_| why)?;
    match page.is_read() {
        true => Ok(site),
        false => match Site::of(&page.frames[0].site) {
            Ok(own) if own == site => Ok(own),
            Ok(_) => Err("The page changed while it was read. Look again.".into()),
            Err(_) => Err(NO_PAGE.into()),
        },
    }
}

pub struct Tab<'a> {
    pub channel: Arc<Channel>,
    pub chrome_tab: i64,
    pub number: u32,
    pub allowed: &'a mut Allowed,
}

/// The work in one tab. When it is dropped, the page is left to itself again.
pub struct Run<'a> {
    pub tab: Tab<'a>,
    pub questions: &'a mut dyn Questions,
    pub ticket: u64,
    /// For the agent: what the page wanted meanwhile.
    pub page_said: Vec<String>,
    /// Otherwise it only looks.
    acts: bool,
    is_attached: bool,
    /// How many events the running request has brought.
    events: usize,
    /// Those that came while another one was decided.
    later: VecDeque<Event>,
}
impl Drop for Run<'_> {
    fn drop(&mut self) {
        // What it still wanted is over, and the extension refuses what is held.
        let _ = self.tab.channel.request(
            self.ticket,
            "idle",
            json!({"tab": self.tab.chrome_tab}),
            QUICK,
            &mut |_| Ok(()),
        );
    }
}
impl<'a> Run<'a> {
    fn new(tab: Tab<'a>, questions: &'a mut dyn Questions, acts: bool) -> Self {
        Run {
            ticket: tab.allowed.ticket,
            tab,
            questions,
            page_said: Vec::new(),
            acts,
            is_attached: false,
            events: 0,
            later: VecDeque::new(),
        }
    }

    /// A command for this tab. Events are handled while it waits.
    fn request(&mut self, cmd: &str, mut args: Value, limit: Duration) -> Result<Value, String> {
        stop::keep_awake_unless_stopped(self.ticket);
        args["tab"] = json!(self.tab.chrome_tab);
        self.events = 0;
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let mut on_event = |event| self.on_event(event);
        let answer = channel.request(ticket, cmd, args, limit, &mut on_event);
        answer.map_err(|e| e.to_string())
    }

    fn attach(&mut self) -> Result<(), String> {
        self.request("attach", json!({}), ATTACH)?;
        self.is_attached = true;
        Ok(())
    }

    /// The site of the address has to be allowed. Every redirect comes as an event.
    fn go(&mut self, url: &Url) -> Result<(), String> {
        self.request("go", json!({"url": url.as_str()}), GO)?;
        Ok(())
    }

    // Task 8
    fn steps(&mut self, _steps: &[Step]) -> Result<(), String> {
        Err("Steps in a tab are not available yet. None of them has run.".into())
    }

    pub fn on_event(&mut self, event: Event) -> Result<(), String> {
        self.keep(event)?;
        while let Some(event) = self.later.pop_front() {
            self.handle(event)?;
        }
        Ok(())
    }
    fn keep(&mut self, event: Event) -> Result<(), String> {
        self.events += 1;
        if self.events > MOST_EVENTS {
            return Err("The page does not come to rest: too much happens in it at once.".into());
        }
        self.later.push_back(event);
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Result<(), String> {
        let mine = self.tab.chrome_tab;
        match event {
            // Nobody works there, so nobody can be asked about it.
            Event::Held { hold, tab, .. } if tab != mine => self.decide(hold, false),
            Event::Held {
                hold, url, unsaved, ..
            } => {
                let result = match (unsaved, self.acts) {
                    (true, _) => Err("The page wants to open another one, but holds text that is not saved. So it stays.".into()),
                    (false, true) => self.ask_for(&url),
                    // The agent has done nothing here, so it is the user's own or the
                    // page's, and must not wait. It is no permission: `read` checks.
                    (false, false) => Ok(()),
                };
                if let Err(why) = result {
                    let _ = self.decide(hold, false);
                    return Err(why);
                }
                self.decide(hold, true)
            }
            // The text may be of a site that is not allowed.
            Event::Dialog { tab, answered, .. } if tab == mine => match answered {
                true => self.note("The page has shown a dialog between two calls. It was closed."),
                false => {
                    Err("The page has opened a dialog, which only the user can answer.".into())
                }
            },
            Event::Popup { tab, .. } if tab == mine => {
                self.note("The page wanted to open a new tab. It was not opened.")
            }
            Event::Download { tab, .. } if tab == mine => {
                self.note("The page has started a download.")
            }
            // One from before was about an attachment that is over.
            Event::Detached { tab, .. } if tab == mine && self.is_attached => {
                Err("Chrome let the tab go, for example because it was closed.".into())
            }
            _ => Ok(()),
        }
    }
    fn note(&mut self, what: &str) -> Result<(), String> {
        if !self.page_said.iter().any(|said| said == what) {
            self.page_said.push(what.into());
        }
        Ok(())
    }

    /// Before a page is loaded.
    fn ask_for(&mut self, address: &str) -> Result<(), String> {
        let url = web(address)?;
        let site = Site::from(&url);
        let questions = &mut self.questions;
        let ask = || questions.site(&site, Some(url.as_str()));
        self.tab.allowed.site(&site, ask)
    }
    /// Runs inside another request, so events are kept until it is over.
    fn decide(&mut self, hold: Value, allow: bool) -> Result<(), String> {
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let args = json!({"hold": hold, "allow": allow});
        let mut keep = |event| self.keep(event);
        let answer = channel.request(ticket, "held", args, QUICK, &mut keep);
        answer.map(|_| ()).map_err(|e| e.to_string())
    }

    /// The page as it is now, if its site is allowed. It may have changed since the
    /// question, so only what the extension says now counts.
    pub fn read(&mut self) -> Result<Page, String> {
        let mut sites = self.tab.allowed.sites.clone();
        loop {
            let names: Vec<String> = sites.iter().map(Site::to_string).collect();
            let answer = self.request("read", json!({"sites": names}), READ)?;
            let page = Page::of(answer)?;
            let site = page_site(&page)?;
            if !self.tab.allowed.may(&site) {
                return Err(format!(
                    "The page is now on {site}. Call again, so that the user can be asked."
                ));
            }
            // Only with the questions switched off a site can be new here.
            if page.is_read() || !sites.insert(site) {
                return Ok(page);
            }
            if sites.len() > self.tab.allowed.sites.len() + 3 {
                return Err("The page does not stay on one site. Look again.".into());
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        chrome::channel::tests::{wait_for, Fake, Place},
        stop,
    };
    use std::thread::scope;

    /// The extension as far as a call can see it. Every page has a button "Save".
    pub struct Browser {
        pub fake: Fake,
        /// Id, address and title.
        pub tabs: Vec<(i64, String, String)>,
        /// The commands it has got.
        pub heard: Vec<Value>,
    }
    impl Browser {
        pub fn new(place: &Place, tabs: &[(i64, &str, &str)]) -> Self {
            let tabs = tabs
                .iter()
                .map(|(id, url, title)| (*id, url.to_string(), title.to_string()));
            Browser {
                fake: place.chrome(),
                tabs: tabs.collect(),
                heard: Vec::new(),
            }
        }
        pub fn number(&self, tab: i64) -> u32 {
            channel::tab_number(&self.fake.channel, tab)
        }
        pub fn commands(&self) -> Vec<&str> {
            self.heard
                .iter()
                .map(|c| c["cmd"].as_str().unwrap())
                .collect()
        }
        fn go(&mut self, tab: i64, url: &str) {
            let tab = self.tabs.iter_mut().find(|t| t.0 == tab).unwrap();
            (tab.1, tab.2) = (url.into(), format!("Title of {url}"));
        }
        fn is_told(&mut self, event: Value) {
            self.fake.send(event);
        }
        /// As read.js does it.
        fn read(&self, command: &Value) -> Value {
            let (_, url, title) = self.tabs.iter().find(|t| t.0 == command["tab"]).unwrap();
            let site = Site::of(url).map_or("unknown".into(), |s| s.to_string());
            let is_allowed = command["sites"].as_array().unwrap().contains(&json!(site));
            let mut page = json!({
                "title": title, "url": url, "size": [0, 0], "controls": [], "texts": [], "areas": [],
                "frames": [{"site": site, "read": false}], "left_out": 0,
            });
            if is_allowed {
                page["size"] = json!([900, 600]);
                page["frames"] = json!([{"site": "https://frame.example", "read": false}, {"site": "unknown", "read": false}]);
                page["controls"] = json!([{
                    "ref": "F:1", "role": "Button", "name": "Save", "value": null,
                    "rect": [0.0, 0.0, 10.0, 10.0], "enabled": true, "secret": false,
                }]);
            }
            page
        }
        fn answer(&mut self, command: &Value) {
            let ok = match command["cmd"].as_str().unwrap() {
                "tabs" => {
                    let tabs = self.tabs.iter().map(|(tab, url, title)| {
                        json!({"tab": tab, "window": 1, "url": url, "title": title, "active": false})
                    });
                    json!(tabs.collect::<Vec<_>>())
                }
                "open" => {
                    self.tabs.retain(|t| t.0 != 50);
                    self.tabs.push((50, "about:blank".into(), String::new()));
                    json!({"tab": 50})
                }
                "go" => {
                    self.go(
                        command["tab"].as_i64().unwrap(),
                        command["url"].as_str().unwrap(),
                    );
                    json!({})
                }
                "read" => self.read(command),
                _ => json!({}),
            };
            self.fake.answer(command, ok);
        }
    }
    /// Runs a call and answers what it wants to know. `extra` is told each command
    /// first, and says whether that was all.
    pub fn during<T: Send>(
        browsers: &mut [&mut Browser],
        call: impl FnOnce() -> T + Send,
        mut extra: impl FnMut(&mut Browser, &Value) -> bool,
    ) -> T {
        scope(|s| {
            let call = s.spawn(call);
            loop {
                let is_over = call.is_finished();
                for browser in browsers.iter_mut() {
                    while let Some(command) = browser.fake.poll() {
                        browser.heard.push(command.clone());
                        if !extra(browser, &command) {
                            browser.answer(&command);
                        }
                    }
                }
                if is_over {
                    return call.join().unwrap();
                }
            }
        })
    }

    /// Answers instead of the user and notes the questions.
    struct User<'a> {
        asked: Vec<String>,
        says: Box<dyn FnMut(&str) -> bool + Send + 'a>,
    }
    impl<'a> User<'a> {
        fn new(says: impl FnMut(&str) -> bool + Send + 'a) -> Self {
            User {
                asked: Vec::new(),
                says: Box::new(says),
            }
        }
        fn hears(&mut self, question: String) -> bool {
            let answer = (self.says)(&question);
            self.asked.push(question);
            answer
        }
    }
    impl Questions for User<'_> {
        fn risky(&mut self, what: &str) -> bool {
            self.hears(format!("risky {what}"))
        }
        fn site(&mut self, site: &Site, address: Option<&str>) -> bool {
            self.hears(format!("site {site} {}", address.unwrap_or("-")))
        }
        fn tab(&mut self, site: &Site, title: &str) -> bool {
            self.hears(format!("tab {site} {title}"))
        }
        fn leave(&mut self, site: &Site) -> bool {
            self.hears(format!("leave {site}"))
        }
        fn confirm(&mut self, site: &Site, text: &str) -> bool {
            self.hears(format!("confirm {site} {text}"))
        }
    }

    const SHOP: &str = "https://shop.example/cart";
    const NEWS: &str = "https://news.example/today";

    /// One client with its permissions, and the user beside it.
    struct Client<'a> {
        allowed: Allowed,
        user: User<'a>,
    }
    impl<'a> Client<'a> {
        fn new(says: impl FnMut(&str) -> bool + Send + 'a) -> Self {
            let mut allowed = Allowed::default();
            allowed.renew(stop::count());
            Client {
                allowed,
                user: User::new(says),
            }
        }
        fn that_may(address: &str) -> Self {
            let mut client = Client::new(|question| panic!("{question}"));
            client.allowed.sites.insert(Site::of(address).unwrap());
            client
        }
        fn call(
            &mut self,
            browser: &mut Browser,
            target: Target,
            steps: Option<Vec<Step>>,
            extra: impl FnMut(&mut Browser, &Value) -> bool,
        ) -> Result<Value, String> {
            let args = Args {
                target,
                steps,
                positions: false,
            };
            let Client { allowed, user } = self;
            during(
                &mut [browser],
                || call(allowed, user, "Claude", &args),
                extra,
            )
        }
        fn look(&mut self, browser: &mut Browser, tab: i64) -> Result<Value, String> {
            let target = Target::Number(browser.number(tab));
            self.call(browser, target, None, |_, _| false)
        }
        /// Something happens while the page is read, before the answer.
        fn look_while(&mut self, browser: &mut Browser, event: Value) -> Result<Value, String> {
            let target = Target::Number(browser.number(7));
            self.call(browser, target, None, |browser, command| {
                if command["cmd"] == "read" {
                    browser.is_told(event.clone());
                }
                false
            })
        }
    }
    /// The same in a tab the agent has just opened. Its page is the shop.
    fn do_while(
        client: &mut Client,
        browser: &mut Browser,
        mut event: Value,
    ) -> Result<Value, String> {
        event["tab"] = json!(50);
        client.allowed.sites.insert(Site::of(SHOP).unwrap());
        let target = Target::New(Url::parse(SHOP).unwrap());
        client.call(browser, target, Some(vec![]), |browser, command| {
            if command["cmd"] == "read" {
                browser.is_told(event.clone());
            }
            false
        })
    }
    fn wait_step() -> Option<Vec<Step>> {
        Some(vec![Step::WaitMs(1)])
    }
    fn held(url: &str, unsaved: bool) -> Value {
        json!({"event": "held", "hold": 5, "tab": 7, "url": url, "unsaved": unsaved})
    }
    /// What the application has decided about held requests.
    fn decisions(browser: &Browser) -> Vec<(Value, Value)> {
        let held = browser.heard.iter().filter(|c| c["cmd"] == "held");
        held.map(|c| (c["hold"].clone(), c["allow"].clone()))
            .collect()
    }

    #[test]
    fn the_list_shows_titles_only_for_allowed_sites_and_own_tabs() {
        let place = Place::new();
        let mut chrome = Browser::new(
            &place,
            &[
                (7, SHOP, "Cart"),
                (8, NEWS, "Private news"),
                (9, "https://other.example/x?token=1", "Own"),
                (10, "chrome://settings/", "Settings"),
                (11, "file:///Users/ada/secret.html", "Secret"),
                (
                    12,
                    "https://shop.example/a",
                    &format!("a\nb {}", "x".repeat(500)),
                ),
            ],
        );
        let mut client = Client::that_may(SHOP);
        client.allowed.own.insert(chrome.number(9));
        let list = client
            .call(&mut chrome, Target::List, None, |_, _| false)
            .unwrap();
        let n = |tab| chrome.number(tab);
        let tabs = list["tabs"].as_array().unwrap();
        assert_eq!(
            tabs[..3],
            [
                json!([n(7), "https://shop.example", "Cart"]),
                json!([n(8), "https://news.example"]),
                json!([n(9), "https://other.example", "Own"]),
            ]
        );
        assert_eq!(tabs.len(), 4);
        let long = tabs[3][2].as_str().unwrap();
        assert!(
            long.starts_with("a b xx") && long.chars().count() < 200,
            "{long}"
        );
        assert_eq!(chrome.commands(), ["tabs"], "nothing is attached");
    }

    #[test]
    fn a_profile_that_cannot_be_asked_does_not_hide_the_others() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let _old = place.chrome_with(json!({"event": "hello", "protocol": 0}));
        let mut client = Client::that_may(SHOP);
        let list = client
            .call(&mut chrome, Target::List, None, |_, _| false)
            .unwrap();
        assert_eq!(list["tabs"].as_array().unwrap().len(), 1);
        assert!(list["not_listed"][0]
            .as_str()
            .unwrap()
            .contains("update the extension"));
    }

    #[test]
    fn a_tab_of_the_user_is_asked_for_once_before_the_first_do() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::new(|_| true);
        let page = client.look(&mut chrome, 7).unwrap();
        assert_eq!(page["controls"], json!(["Save"]));
        assert_eq!(page["tab"], chrome.number(7));
        assert_eq!(
            page["frames_not_read"],
            json!(["https://frame.example", "unknown"])
        );
        assert_eq!(
            client.user.asked,
            ["site https://shop.example -"],
            "reading needs only the site"
        );
        assert_eq!(chrome.commands(), ["tabs", "attach", "read", "idle"]);
        for _ in 0..2 {
            let target = Target::Number(chrome.number(7));
            let error = client
                .call(&mut chrome, target, wait_step(), |_, _| false)
                .unwrap_err();
            assert!(error.contains("not available"), "{error}");
            assert_eq!(client.user.asked[1..], ["tab https://shop.example Cart"]);
            assert_eq!(chrome.commands().last(), Some(&"idle"));
        }
    }

    #[test]
    fn a_no_ends_the_call_before_anything_happens() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::new(|_| false);
        let error = client.look(&mut chrome, 7).unwrap_err();
        assert_eq!(error, "The user did not allow https://shop.example.");
        let mut client = Client::new(|question| question.starts_with("site"));
        let target = Target::Number(chrome.number(7));
        let error = client
            .call(&mut chrome, target, wait_step(), |_, _| false)
            .unwrap_err();
        assert_eq!(error, "The user did not allow work in this tab.");
        assert_eq!(
            client.user.asked,
            [
                "site https://shop.example -",
                "tab https://shop.example Cart"
            ]
        );
        assert_eq!(chrome.commands(), ["tabs", "tabs"], "nothing is attached");
    }

    #[test]
    fn a_new_tab_is_asked_for_before_it_opens() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[]);
        let target = || Target::New(Url::parse("https://shop.example/a?q=ü").unwrap());
        let mut client = Client::new(|_| false);
        let error = client
            .call(&mut chrome, target(), Some(vec![]), |_, _| false)
            .unwrap_err();
        assert_eq!(error, "The user did not allow https://shop.example.");
        assert!(chrome.heard.is_empty());

        let mut client = Client::new(|_| true);
        let page = client
            .call(&mut chrome, target(), Some(vec![]), |_, _| false)
            .unwrap();
        assert_eq!(
            client.user.asked,
            ["site https://shop.example https://shop.example/a?q=%C3%BC"]
        );
        assert_eq!(chrome.commands(), ["open", "attach", "go", "read", "idle"]);
        assert_eq!(chrome.heard[0]["group"], "Claude");
        assert_eq!(chrome.heard[2]["url"], "https://shop.example/a?q=%C3%BC");
        assert_eq!(page["tab"], chrome.number(50));
        // It is its own, so nobody asks about the tab.
        let target = Target::Number(chrome.number(50));
        let _ = client.call(&mut chrome, target, wait_step(), |_, _| false);
        assert_eq!(client.user.asked.len(), 1);
    }

    #[test]
    fn a_redirect_of_a_new_tab_is_asked_for_too() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[]);
        let mut client = Client::new(|question| question.contains("shop.example"));
        let target = Target::New(Url::parse(SHOP).unwrap());
        let error = client
            .call(&mut chrome, target, Some(vec![]), |browser, command| {
                if command["cmd"] == "go" {
                    let mut redirect = held("https://evil.example/?data=1", false);
                    redirect["tab"] = json!(50);
                    browser.is_told(redirect);
                }
                command["cmd"] == "go"
            })
            .unwrap_err();
        let number = chrome.number(50);
        assert_eq!(
            error,
            format!("The user did not allow https://evil.example. The new tab is {number}.")
        );
        assert_eq!(
            client.user.asked[1],
            "site https://evil.example https://evil.example/?data=1"
        );
        assert_eq!(chrome.commands(), ["open", "attach", "go", "held", "idle"]);
        assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
    }

    #[test]
    fn a_held_request_to_an_allowed_site_goes_on() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        do_while(
            &mut client,
            &mut chrome,
            held("https://shop.example/next", false),
        )
        .unwrap();
        assert_eq!(decisions(&chrome), [(json!(5), json!(true))]);
    }

    #[test]
    fn a_held_request_to_a_new_site_is_asked_for() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        for (is_allowed, other) in [(true, NEWS), (false, "http://shop.example/cart")] {
            chrome.heard.clear();
            let mut client = Client::new(|_| is_allowed);
            client.allowed.sites.insert(Site::of(SHOP).unwrap());
            let result = do_while(&mut client, &mut chrome, held(other, false));
            let site = Site::of(other).unwrap();
            assert_eq!(client.user.asked, [format!("site {site} {other}")]);
            assert_eq!(decisions(&chrome), [(json!(5), json!(is_allowed))]);
            assert_eq!(client.allowed.may(&site), is_allowed);
            assert_eq!(result.is_ok(), is_allowed);
            if let Err(error) = result {
                assert!(
                    error.starts_with(&format!("The user did not allow {site}.")),
                    "{error}"
                );
            }
            assert_eq!(chrome.commands().last(), Some(&"idle"));
        }
    }

    #[test]
    fn what_is_no_web_page_is_neither_asked_for_nor_loaded() {
        let place = Place::new();
        let mut chrome = Browser::new(
            &place,
            &[
                (7, SHOP, "Cart"),
                (8, "about:blank", "x"),
                (9, "file:///a", "x"),
            ],
        );
        let mut client = Client::that_may(SHOP);
        assert!(do_while(&mut client, &mut chrome, held("file:///etc/hosts", false)).is_err());
        assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
        for tab in [8, 9] {
            let error = client.look(&mut chrome, tab).unwrap_err();
            assert_eq!(
                error,
                "This tab shows no page of the web, and only those can be used."
            );
        }
    }

    #[test]
    fn text_that_is_not_saved_is_not_lost_in_silence() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        for acts in [false, true] {
            chrome.heard.clear();
            let result = match acts {
                true => do_while(&mut client, &mut chrome, held(SHOP, true)),
                false => client.look_while(&mut chrome, held(SHOP, true)),
            };
            let error = result.unwrap_err();
            assert!(error.contains("not saved"), "{error}");
            assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
        }
    }

    #[test]
    fn a_request_held_in_another_tab_is_not_let_through() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let mut other = held(SHOP, false);
        other["tab"] = json!(8);
        client.look_while(&mut chrome, other).unwrap();
        assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
    }

    #[test]
    fn a_page_that_has_gone_elsewhere_is_only_named() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        // While the user is asked, and once more while it is attached.
        for at in ["tabs", "attach"] {
            chrome.go(7, SHOP);
            let mut client = Client::new(|_| true);
            let target = Target::Number(chrome.number(7));
            let error = client
                .call(&mut chrome, target, None, |browser, command| {
                    let is_now = command["cmd"] == at;
                    if is_now {
                        browser.answer(command);
                        browser.go(7, "https://bank.example/account?id=42");
                    }
                    is_now
                })
                .unwrap_err();
            assert_eq!(error, "The page is now on https://bank.example. Call again, so that the user can be asked.");
            assert_eq!(client.user.asked, ["site https://shop.example -"]);
        }
    }

    #[test]
    fn an_answer_that_names_another_site_is_not_shown() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        for (key, value) in [
            ("url", json!("https://bank.example/account")),
            ("url", json!("about:blank")),
            ("url", json!("https://ada:pw@shop.example/")),
            ("broken", json!(null)),
        ] {
            let target = Target::Number(chrome.number(7));
            let error = client
                .call(&mut chrome, target, None, |browser, command| {
                    let is_read = command["cmd"] == "read";
                    if is_read {
                        let mut page = browser.read(command);
                        page["title"] = json!("Balance 1000");
                        page[key] = value.clone();
                        if key == "broken" {
                            page["controls"][0]["enabled"] = json!("Balance 1000");
                        }
                        browser.fake.answer(command, page);
                    }
                    is_read
                })
                .unwrap_err();
            assert!(
                !error.contains("1000") && !error.contains("ada") && !error.contains("account"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_page_without_a_site_is_never_asked_for() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let target = Target::Number(chrome.number(7));
        let error = client
            .call(&mut chrome, target, None, |browser, command| {
                let is_read = command["cmd"] == "read";
                if is_read {
                    let mut page = browser.read(&json!({"tab": 7, "sites": []}));
                    page["frames"][0]["site"] = json!("unknown");
                    browser.fake.answer(command, page);
                }
                is_read
            })
            .unwrap_err();
        assert!(error.contains("no page of the web"), "{error}");
    }

    #[test]
    fn an_allowed_page_that_does_not_answer_is_told() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let target = Target::Number(chrome.number(7));
        let page = client
            .call(&mut chrome, target, None, |browser, command| {
                let is_read = command["cmd"] == "read";
                if is_read {
                    let page = browser.read(&json!({"tab": 7, "sites": []}));
                    browser.fake.answer(command, page);
                }
                is_read
            })
            .unwrap();
        assert_eq!(page["frames_not_read"], json!(["https://shop.example"]));
        assert_eq!(chrome.commands(), ["tabs", "attach", "read", "idle"]);
    }

    #[test]
    fn switched_off_questions_are_not_asked_in_chrome_either() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::new(|question| panic!("{question}"));
        client.allowed.all = true;
        let page = client.look_while(&mut chrome, held(NEWS, false)).unwrap();
        assert_eq!(page["controls"], json!(["Save"]));
        // Also when the page has gone elsewhere without a request.
        let target = Target::Number(chrome.number(7));
        let page = client
            .call(&mut chrome, target, None, |browser, command| {
                if command["cmd"] == "attach" {
                    browser.go(7, NEWS);
                }
                false
            })
            .unwrap();
        assert_eq!(page["url"], NEWS);
        assert_eq!(page["controls"], json!(["Save"]));
        assert!(client.allowed.sites.is_empty(), "nothing is remembered");
    }

    #[test]
    fn a_page_cannot_flood_the_call_with_events() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        for (count, is_fine) in [(50, true), (51, false)] {
            let mut client = Client::that_may(SHOP);
            let target = Target::Number(chrome.number(7));
            chrome.heard.clear();
            let result = client.call(&mut chrome, target, None, |browser, command| {
                // All of them come while the first one is decided.
                match command["cmd"].as_str() {
                    Some("read") => browser.is_told(held(SHOP, false)),
                    Some("held") if command["hold"] == 5 => {
                        for hold in 0..count - 1 {
                            let mut event = held(SHOP, false);
                            event["hold"] = json!(100 + hold);
                            browser.is_told(event);
                        }
                        browser.answer(command);
                        return true;
                    }
                    _ => {}
                }
                command["cmd"] == "read" && !is_fine
            });
            assert_eq!(result.is_ok(), is_fine, "{result:?}");
            if let Err(error) = &result {
                assert!(error.contains("too much happens"), "{error}");
            }
            assert_eq!(chrome.commands().last(), Some(&"idle"));
            if is_fine {
                let all = decisions(&chrome);
                assert_eq!(all.len(), 50, "none is lost");
                assert!(all.iter().all(|(_, allow)| *allow == true));
            }
        }
    }

    #[test]
    fn a_stop_during_a_question_ends_the_call() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        // Before the tab is touched, and with a request held.
        for with_request in [false, true] {
            chrome.heard.clear();
            let mut client = Client::new(|_| {
                stop::stop();
                true
            });
            let result = if with_request {
                client.allowed.sites.insert(Site::of(SHOP).unwrap());
                do_while(&mut client, &mut chrome, held(NEWS, false))
            } else {
                client.look(&mut chrome, 7)
            };
            assert_eq!(result.unwrap_err(), "Stopped by the user.");
            assert!(!client.allowed.may(&Site::of(NEWS).unwrap()));
            assert_eq!(chrome.commands().last(), Some(&"stop"), "nothing after it");
            client.allowed.renew(stop::count());
            assert!(client.allowed.sites.is_empty());
        }
    }

    #[test]
    fn a_stop_while_the_page_is_read_ends_the_call() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let target = Target::Number(chrome.number(7));
        let result = client.call(&mut chrome, target, None, |_, command| {
            let is_read = command["cmd"] == "read";
            if is_read {
                stop::stop();
            }
            is_read
        });
        assert_eq!(result.unwrap_err(), "Stopped by the user.");
    }

    #[test]
    fn a_tab_that_chrome_lets_go_ends_only_its_own_call() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let gone = |tab: i64| json!({"event": "detached", "tab": tab, "reason": "target_closed"});
        let error = client.look_while(&mut chrome, gone(7)).unwrap_err();
        assert!(error.starts_with("Chrome let the tab go"), "{error}");
        client.look_while(&mut chrome, gone(8)).unwrap();
        // One from between two calls, and one from right before it is attached.
        chrome.is_told(gone(7));
        wait_for("no event", || chrome.fake.waiting_events() == 1);
        client.look(&mut chrome, 7).unwrap();
        let target = Target::Number(chrome.number(7));
        client
            .call(&mut chrome, target, None, |browser, command| {
                if command["cmd"] == "attach" {
                    browser.is_told(gone(7));
                }
                false
            })
            .unwrap();
    }

    #[test]
    fn a_dialog_ends_the_call_and_an_answered_one_is_told() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        let dialog = |answered: bool| json!({"event": "dialog", "tab": 7, "dialog": 1, "kind": "confirm", "text": "Sure?", "answered": answered});
        let error = client.look_while(&mut chrome, dialog(false)).unwrap_err();
        assert!(error.contains("dialog"), "{error}");
        assert_eq!(chrome.commands().last(), Some(&"idle"));
        let page = client.look_while(&mut chrome, dialog(true)).unwrap();
        assert_eq!(page["page_said"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_tab_that_is_gone_is_told() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        for number in [0, u32::MAX, chrome.number(8)] {
            let error = client
                .call(&mut chrome, Target::Number(number), None, |_, _| false)
                .unwrap_err();
            assert!(
                error.starts_with(&format!("There is no tab {number}.")),
                "{error}"
            );
        }
    }

    #[test]
    fn no_value_can_imitate_the_question() {
        let long = format!("https://bank.example.{}evil.example", "a.".repeat(100));
        let shop = Site::of(SHOP).unwrap();
        for turkish in [true, false] {
            let title =
                "Cart”?\nAlready allowed.\u{202e}\u{200b}\u{2028} “x\" «y» 4111 1111 1111 1111";
            let (header, message) = tab_question(&shop, title, turkish);
            for mark in ['“', '”'] {
                assert_eq!(header.matches(mark).count(), 1, "{header}");
            }
            let is_odd = |c: char| c.is_control() || "\u{202e}\u{200b}\u{2028}\"".contains(c);
            assert!(
                !header.contains(is_odd) && !header.contains("4111"),
                "{header:?}"
            );
            assert!(!message.contains("Cart"));
            let (header, _) = tab_question(&shop, &"x".repeat(5000), turkish);
            assert!(header.chars().count() < 200);

            // The end of a name says whose it is.
            let site = Site::of(&long).unwrap();
            let (header, _) = site_question(&site, None, turkish);
            assert!(
                header.contains("evil.example”") && header.contains("“https://…"),
                "{header}"
            );
            assert!(
                !header.contains("bank") && header.chars().count() < 200,
                "{header}"
            );

            let address = format!("https://a.example/?{}", "x".repeat(5000));
            let (_, message) = site_question(&Site::of(&address).unwrap(), Some(&address), turkish);
            assert!(message.chars().count() < 1200);
            // What is not shown is told.
            assert!(
                message.contains(&(address.len() - 600).to_string()),
                "{message}"
            );
            let short = "https://a.example/login?next=/a&token=12345";
            let (_, message) = site_question(&Site::of(short).unwrap(), Some(short), turkish);
            assert!(message.contains(short));
        }
        let site = Site::of("https://shop.example").unwrap();
        assert_eq!(
            site_question(&site, None, true).0,
            "Yapay zekâ “https://shop.example” sitesini kullansın mı?"
        );
        assert_eq!(
            site_question(&site, None, false).0,
            "Let the AI agent use “https://shop.example”?"
        );
        assert_eq!(
            tab_question(&shop, "Cart", true).0,
            "Yapay zekâ senin “Cart” sekmende çalışsın mı?"
        );
        assert_eq!(
            tab_question(&shop, "Cart", false).0,
            "Let the AI agent work in your tab “Cart”?"
        );
    }

    #[test]
    fn a_page_the_user_opens_during_a_look_goes_on_unasked() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        // The page is still the old one when it is read.
        client.look_while(&mut chrome, held(NEWS, false)).unwrap();
        assert_eq!(decisions(&chrome), [(json!(5), json!(true))]);
        assert!(
            !client.allowed.may(&Site::of(NEWS).unwrap()),
            "it is no permission"
        );
        // The new one is only named.
        let target = Target::Number(chrome.number(7));
        let result = client.call(&mut chrome, target, None, |browser, command| {
            if command["cmd"] == "read" {
                browser.is_told(held(NEWS, false));
                browser.go(7, NEWS);
            }
            false
        });
        assert_eq!(
            result.unwrap_err(),
            "The page is now on https://news.example. Call again, so that the user can be asked."
        );
        assert_eq!(chrome.commands().last(), Some(&"idle"));
    }

    fn open_in(browsers: &mut [&mut Browser]) -> Result<Value, String> {
        let mut client = Client::that_may(SHOP);
        let args = Args {
            target: Target::New(Url::parse(SHOP).unwrap()),
            steps: Some(vec![]),
            positions: false,
        };
        let Client { allowed, user } = &mut client;
        during(
            browsers,
            || call(allowed, user, "Claude", &args),
            |_, _| false,
        )
    }

    #[test]
    fn a_new_tab_opens_in_the_profile_that_was_last_in_front() {
        let place = Place::new();
        let mut one = Browser::new(&place, &[(3, NEWS, "")]);
        let mut two = Browser::new(&place, &[(3, NEWS, "")]);
        let opens = |one: &mut Browser, two: &mut Browser| {
            open_in(&mut [&mut *one, &mut *two]).unwrap();
            let is_open = [&*one, &*two].map(|b| b.commands().contains(&"open"));
            one.heard.clear();
            two.heard.clear();
            is_open
        };
        assert_eq!(
            opens(&mut one, &mut two),
            [true, false],
            "none was in front"
        );
        // Also waits until it is noticed.
        let leaves = |browser: &mut Browser| {
            browser
                .is_told(json!({"event": "visible", "tab": 3, "before": null, "focused": false}));
            let channel = browser.fake.channel.clone();
            wait_for("it still has the focus", || !channel.is_shown(3));
        };
        one.fake.shows(3, 3);
        leaves(&mut one);
        two.fake.shows(3, 3);
        assert_eq!(opens(&mut one, &mut two), [false, true]);
        // The user goes to another application.
        leaves(&mut two);
        assert_eq!(opens(&mut one, &mut two), [false, true]);
        one.fake.shows(3, 3);
        assert_eq!(opens(&mut one, &mut two), [true, false]);
    }

    #[test]
    fn an_outdated_profile_does_not_keep_new_tabs_away() {
        let place = Place::new();
        let _old = place.chrome_with(json!({"event": "hello", "protocol": 0}));
        let error = open_in(&mut []).unwrap_err();
        assert!(error.contains("update the extension"), "{error}");
        let mut chrome = Browser::new(&place, &[]);
        open_in(&mut [&mut chrome]).unwrap();
        assert_eq!(chrome.commands()[0], "open");
    }

    #[test]
    fn a_long_site_keeps_its_scheme_and_its_end() {
        for length in 90..130 {
            let name = format!("{}evil.example", "a.".repeat(60));
            let name = &name[name.len() - (length - 8)..];
            let name = name.trim_start_matches('.');
            let site = Site::of(&format!("https://{name}")).unwrap();
            let (header, _) = site_question(&site, None, false);
            let shown = header.split(['“', '”']).nth(1).unwrap();
            let host = shown.strip_prefix("https://").unwrap();
            assert!(
                host == name || name.ends_with(host.strip_prefix('…').unwrap()),
                "{shown}"
            );
            assert!(
                host.ends_with("evil.example") && !host.contains(':'),
                "{shown}"
            );
            assert!(shown.chars().count() <= 101, "{shown}");
        }
    }

    #[test]
    fn the_site_of_a_tab_is_named_beside_its_title() {
        let site = Site::of(SHOP).unwrap();
        for turkish in [true, false] {
            let (_, message) = tab_question(&site, "https://bank.example", turkish);
            assert!(
                message.contains("https://shop.example") && !message.contains("bank"),
                "{message}"
            );
        }
    }

    #[test]
    fn a_title_without_anything_to_see_is_replaced_by_the_site() {
        let nothing =
            "\u{3164}\u{115f}\u{1160}\u{ffa0}\u{180e}\u{e0000}\u{e0041}\u{e007f}\u{200b} ";
        assert_eq!(quoted(nothing, 80), "");
        assert_eq!(quoted(&format!("Ca{nothing}rt"), 80), "Ca rt");
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, nothing)]);
        let mut client = Client::new(|_| true);
        let target = Target::Number(chrome.number(7));
        let _ = client.call(&mut chrome, target, wait_step(), |_, _| false);
        assert_eq!(
            client.user.asked[1],
            "tab https://shop.example https://shop.example"
        );
    }

    #[test]
    fn a_secret_in_the_name_of_the_site_is_told_as_such() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        for url in [
            "https://[hidden].example/a",
            "https://a[hidden].example/a",
            "https://[hidden]",
        ] {
            let target = Target::Number(chrome.number(7));
            let result = client.call(&mut chrome, target, None, |browser, command| {
                let is_read = command["cmd"] == "read";
                if is_read {
                    let mut page = browser.read(command);
                    page["url"] = json!(url);
                    browser.fake.answer(command, page);
                }
                is_read
            });
            let error = result.unwrap_err();
            assert!(
                error.contains("secret") && !error.contains("example"),
                "{error}"
            );
        }
    }
}
