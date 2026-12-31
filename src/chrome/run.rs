//! Runs one call in tabs of Chrome: what the user is asked, what happens there
//! meanwhile, and what the agent gets to see. The extension only carries out.
mod beside;
mod events;

use super::{
    channel::{self, Channel, Event, Failure},
    leaving::Stay,
    page::{describe, leave_out, names_a_row, Known, Page},
    sites::{site_shown, web, Allowed, File, Leads, Site},
    window::Picked,
};
use crate::{
    direct,
    guard::Guard,
    hands::{
        clean, is_missing, labels, one_line, quoted, shorten, Awaited, Fields, Names, Place, Step,
    },
    image,
    keys::{self, Named},
    lock,
    policy::{is_break, judge, judge_address, unnamed, Act, Element, Verdict},
    server, stop, turkish,
};
use events::{Wants, LET_GO};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use url::Url;

/// Milliseconds. The extension of the tests answers at once.
const fn or_in_tests(real: u64, in_tests: u64) -> Duration {
    Duration::from_millis(if cfg!(test) { in_tests } else { real })
}

/// How long the extension may take. The time of the user does not count.
const QUICK: Duration = Duration::from_secs(5);
const ATTACH: Duration = Duration::from_secs(15);
/// Until the server of the page answers.
const GO: Duration = Duration::from_secs(30);
/// The extension gives up a little earlier itself, see read.js.
const READ: Duration = Duration::from_secs(8);
/// Two looks at the page and the picture between them. The extension gives up earlier.
const SHOT: Duration = Duration::from_secs(20);
/// Looking at an element and acting on it. A page may be slow.
const ACT: Duration = or_in_tests(10_000, 1000);
/// How long a name is waited for.
const APPEARS: Duration = Duration::from_secs(2);
/// As in windows.
const TEXT_APPEARS: Duration = Duration::from_secs(5);
/// A page is at rest when it has not changed for so long, but nobody waits longer
/// than the second one.
const REST: Duration = or_in_tests(300, 40);
const LONGEST_REST: Duration = Duration::from_secs(3);
/// Between two looks at a page that is still changing.
const AGAIN: Duration = or_in_tests(250, 40);
/// The extension takes no more of a text at once, in units of UTF-16.
const PART: usize = 200;
const SECRET_SITE: &str = "The address of this page contains something that is secret in the page, so its site cannot be checked and nothing is shown.";
const READ_CHANGED: &str = "The page changed while it was read. Look again.";
/// What the extension says when an element is not what it was.
const CHANGED: &str = "changed";
const CHANGED_SHOWN: &str = "It changed meanwhile. Look again.";
const NOT_SURE: &str = "It is not sure that it arrived. Look again before you repeat it.";
const NO_SITE: &str =
    "What is there belongs to a frame without a site, so nobody can be asked about it. Leave it to the user.";
const UNSAVED: &str = "The page holds text that is not saved, so it stays.";
/// Its name could be what must not be told.
const UNTOLD: &str = "A field has changed what was typed, and what it holds now cannot be told.";
const SITE_SHOWN: &str =
    "There is no picture, as the page shows a frame of another site that is not allowed.";
const SECRET_SHOWN: &str =
    "There is no picture while a filled secret field, such as a password, a code or a card, or its content can be seen.";
/// The page a new tab begins with.
const EMPTY: &str = "about:blank";
const NO_PAGE: &str = "This tab shows no page of the web, and only those can be used in a tab. For a PDF or a file from the disk, call without tab.";

/// For a tab of the agent whose first page has not come, as when it was a download or the
/// user has said no.
const STILL_EMPTY: &str = "This tab of yours is still empty, as no page has come. Begin with {\"go\":\"https://…\"}, or close it with {\"close_tab\":true}.";

/// Of another page than the agent has sent it to.
const LEAVING: &str =
    "Another page is loading in this tab, which the user may have opened. Look again in a moment.";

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
    /// A picture is wanted, and whether the user has switched that on.
    pub image: Option<bool>,
    pub want: image::Want,
    /// The agent needs the tab no longer after this.
    pub last: bool,
}

// ----------------------------------------------------------------- questions

/// What only the user decides. `false` is also the answer when there is none.
pub trait Questions {
    fn risky(&mut self, what: &str) -> bool;
    /// `address`: it is about to be opened.
    fn site(&mut self, site: &Site, address: Option<&str>) -> bool;
    fn tab(&mut self, site: &Site, title: &str) -> bool;
    /// A page with text that is not saved. `address`: what comes in its place.
    fn leave(&mut self, site: &Site, address: Option<&str>) -> bool;
    /// The page itself asks this.
    fn confirm(&mut self, site: &Site, text: &str) -> bool;
    /// These files are about to go to the page.
    fn files(&mut self, files: &Picked, sites: &[String]) -> bool;
    /// From now on a question ends with a no when this is true.
    fn until(&mut self, is_over: IsOver);
}
pub type IsOver = Arc<dyn Fn() -> bool + Send + Sync>;

/// Shows a header and a message, and blocks until the user allows it or not. The
/// number is the value of the stop counter, and the function says whether there is
/// nothing left to ask about.
pub type Ask = Arc<dyn Fn(&str, &str, u64, &dyn Fn() -> bool) -> bool + Send + Sync>;

pub struct Dialogs {
    ask: Ask,
    ticket: u64,
    is_over: IsOver,
}
impl Dialogs {
    pub fn new(ask: Ask, ticket: u64) -> Self {
        Dialogs {
            ask,
            ticket,
            is_over: Arc::new(|| false),
        }
    }
    /// Not one of the `Questions`, as no tab of the agent shows a file.
    pub(super) fn file(&self, file: &File) -> bool {
        self.hear(file_question(file, turkish()))
    }
    fn hear(&self, (header, message): (String, String)) -> bool {
        (self.ask)(&header, &message, self.ticket, &*self.is_over)
    }
}
impl Questions for Dialogs {
    fn site(&mut self, site: &Site, address: Option<&str>) -> bool {
        self.hear(site_question(site, address, turkish()))
    }
    fn tab(&mut self, site: &Site, title: &str) -> bool {
        self.hear(tab_question(site, title, turkish()))
    }
    fn risky(&mut self, what: &str) -> bool {
        self.hear((action_header("Google Chrome", turkish()), what.into()))
    }
    fn leave(&mut self, site: &Site, address: Option<&str>) -> bool {
        self.hear(leave_question(site, address, turkish()))
    }
    fn confirm(&mut self, site: &Site, text: &str) -> bool {
        self.hear(page_question(site, text, turkish()))
    }
    fn files(&mut self, files: &Picked, sites: &[String]) -> bool {
        self.hear(choose_question(files, sites, turkish()))
    }
    fn until(&mut self, is_over: IsOver) {
        self.is_over = is_over;
    }
}

const LASTS: &str =
    "This lasts until the agent’s session ends, Cursorious quits or you press Esc twice.";
const LASTS_TR: &str = "Yapay zekânın oturumu bitene, Cursorious kapanana ya da Esc’e iki kez basana kadar geçerlidir.";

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

fn file_question(file: &File, turkish: bool) -> (String, String) {
    const LONGEST: usize = 600;
    let (folder, name, is_folder) = file.parts();
    let left_out = left_out(folder, LONGEST, turkish);
    // No name is longer than 255 characters, so none is cut.
    let (name, folder) = (quoted(name, 255), quoted(folder, LONGEST));
    let (header, message) = match (is_folder, turkish) {
        (false, true) => (
            format!("Yapay zekâ “{name}” dosyasını kullansın mı?"),
            "Chrome’da yalnız bu dosyayı okuyabilir ve kullanabilir. Dosyanın klasörü:",
        ),
        (false, false) => (
            format!("Let the AI agent use the file “{name}”?"),
            "It can read and use this file in Chrome, and no other one. The file is in:",
        ),
        (true, true) => (
            format!("Yapay zekâ “{name}” klasörünün listesini kullansın mı?"),
            "Chrome’da bu klasördeki adları okuyabilir. Dosyalar ayrıca sorulur. Klasörün yeri:",
        ),
        (true, false) => (
            format!("Let the AI agent use the list of the folder “{name}”?"),
            "It can read the names in this folder in Chrome. You are asked for each file. The folder is in:",
        ),
    };
    let lasts = if turkish { LASTS_TR } else { LASTS };
    (header, format!("{message}\n{folder}{left_out}\n\n{lasts}"))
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

/// The page is not what asks here, but its name is known from the browser only.
fn page_header(site: &Site, turkish: bool) -> String {
    let site = site_shown(site);
    match turkish {
        true => format!("“{site}” soruyor"),
        false => format!("“{site}” asks"),
    }
}
/// A `confirm` of the page. Its text can say anything, also that it comes from us.
fn page_question(site: &Site, text: &str, turkish: bool) -> (String, String) {
    const LONGEST: usize = 400;
    let left_out = left_out(text, LONGEST, turkish);
    let text = quoted(text, LONGEST);
    let message = match turkish {
        true => format!("Sayfanın sorusu:\n“{text}”{left_out}\n\nİzin verirsen sayfaya “Tamam”, vermezsen “İptal” yanıtı gider."),
        false => format!("The question of the page:\n“{text}”{left_out}\n\nIf you allow it, the page gets “OK” as the answer, otherwise “Cancel”."),
    };
    (page_header(site, turkish), message)
}
fn leave_question(site: &Site, address: Option<&str>, turkish: bool) -> (String, String) {
    let next = match (address.map(|a| address_shown(a, turkish)), turkish) {
        (None, _) => String::new(),
        (Some(address), true) => format!("\n\nYerine şu adres açılacak:\n{address}"),
        (Some(address), false) => {
            format!("\n\nThis address will be opened in its place:\n{address}")
        }
    };
    let message = match turkish {
        true => format!("Sayfadan çıkılsın mı? Sayfada kaydedilmemiş yazı var, izin verirsen kaybolabilir.{next}"),
        false => format!("Leave the page? It holds text that is not saved, and if you allow it, that may be lost.{next}"),
    };
    (page_header(site, turkish), message)
}

/// How much `quoted` cuts off, or it could hide at the end.
fn left_out(text: &str, longest: usize, turkish: bool) -> String {
    match (text.chars().count().saturating_sub(longest), turkish) {
        (0, _) => String::new(),
        (more, true) => format!(" (ve {more} karakter daha)"),
        (more, false) => format!(" (and {more} more characters)"),
    }
}

/// Words go to a search engine, so they are shown every time.
pub(super) fn search_question(words: &str, turkish: bool) -> (String, String) {
    const LONGEST: usize = 600;
    let left_out = left_out(words, LONGEST, turkish);
    let words = quoted(words, LONGEST);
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
/// What is chosen in a panel for files is about to go to the page of a site.
pub(super) fn choose_question(
    chosen: &Picked,
    sites: &[String],
    turkish: bool,
) -> (String, String) {
    const LONGEST: usize = 600;
    let sites = quoted(&sites.join(", "), 300);
    let is_save = matches!(chosen, Picked::Save(..));
    let header = match (is_save, turkish) {
        (false, true) => format!("Yapay zekâ “{sites}” sitesine dosya versin mi?"),
        (false, false) => format!("Let the AI agent give a file to “{sites}”?"),
        (true, true) => format!("Yapay zekâ “{sites}” sitesinden kaydetsin mi?"),
        (true, false) => format!("Let the AI agent save from “{sites}”?"),
    };
    let message = match (chosen, turkish) {
        (Picked::Files(files), _) => {
            let one = |file: &File| {
                let (folder, name, is_folder) = file.parts();
                let cut = left_out(folder, LONGEST, turkish);
                let whole = match (is_folder, turkish) {
                    (false, _) => "",
                    (true, true) => " (klasör, içindeki her şeyle)",
                    (true, false) => " (folder, with all that is in it)",
                };
                let folder = quoted(folder, LONGEST);
                let leads = match (file.target(), turkish) {
                    (None, _) => String::new(),
                    (Some(Leads::Path(to)), _) => {
                        let cut = left_out(to, LONGEST, turkish);
                        let to = quoted(to, LONGEST);
                        match turkish {
                            true => format!("\nBu bir bağlantı, asıl dosya: {to}{cut}"),
                            false => format!("\nThis is a link that leads to {to}{cut}"),
                        }
                    }
                    (Some(Leads::Unknown), true) => {
                        "\nBunun başka bir dosyaya giden bir bağlantı olup olmadığı anlaşılamadı.".into()
                    }
                    (Some(Leads::Unknown), false) => {
                        "\nIt could not be found out whether this is a link to another file.".into()
                    }
                };
                format!("“{}”{whole}\n{folder}{cut}{leads}", quoted(name, 255))
            };
            let lines: Vec<String> = files.iter().map(one).collect();
            let begin = if turkish { "Seçili olan:" } else { "Chosen now:" };
            format!("{begin}\n{}", lines.join("\n"))
        }
        (Picked::Save(name, folder), true) => format!(
            "“{}” adıyla “{}” içine kaydedilecek.",
            quoted(name, 255),
            quoted(folder, 255)
        ),
        (Picked::Save(name, folder), false) => format!(
            "Save as “{}” in “{}”.",
            quoted(name, 255),
            quoted(folder, 255)
        ),
        (Picked::Unknown, true) => {
            "Dosya penceresinde neyin seçili olduğu okunamadı. Emin değilsen önce pencereye bak."
                .into()
        }
        (Picked::Unknown, false) => {
            "What is chosen in the window for files could not be read. If in doubt, look there first."
                .into()
        }
    };
    (header, message)
}
pub fn action_header(app: &str, turkish: bool) -> String {
    match turkish {
        true => format!("“{app}” içinde bu yapılsın mı?"),
        false => format!("Do this in “{app}”?"),
    }
}

/// Says how much is missing, or what is carried could hide at the end.
fn address_shown(address: &str, turkish: bool) -> String {
    const LONGEST: usize = 600;
    // Has neither spaces nor line breaks nor other alphabets.
    let address = web(address).map_or(String::new(), |url| url.to_string());
    match left_out(&address, LONGEST, turkish) {
        nothing if nothing.is_empty() => address,
        more => format!("{}{more}", clean(&address, LONGEST)),
    }
}

// ----------------------------------------------------------------- the call

/// A tab as the extension lists it.
#[derive(Deserialize)]
struct Listed {
    tab: i64,
    url: String,
    title: String,
    /// It is empty, and the user has sent it to a page that has not come yet. An older
    /// extension does not say so.
    #[serde(default)]
    leaving: bool,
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
    // Before anybody is asked and before a tab is opened.
    fit_a_tab(args.steps.as_deref().unwrap_or_default())?;
    match &args.target {
        Target::List => list(allowed),
        Target::New(url) => open(allowed, questions, client, url, args),
        Target::Number(number) => use_tab(allowed, questions, client, *number, args),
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
            if allowed.may(&site) {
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
    if let Some(what) = risk_of(url)? {
        allow_risky(allowed, questions, &what)?;
    }
    allowed.site(&site, || questions.site(&site, Some(url.as_str())))?;
    let channel = channel::for_new_tab().ok_or_else(channel::why_none)?;
    let group = json!({"group": client});
    let answer = channel.request(allowed.ticket, "open", group, QUICK, &mut |_| Ok(()));
    let answer = answer.map_err(|e| e.to_string())?;
    let chrome_tab = opened(&answer)?;
    let stay = Stay::begin(&channel, chrome_tab, args.last);
    let number = channel::tab_number(&channel, chrome_tab);
    allowed.own.insert(number);
    let ticket = allowed.ticket;
    let tab = Tab {
        channel,
        chrome_tab,
        number,
        site,
        allowed,
        stay: &stay,
    };
    let result = work(tab, questions, client, Some(url), args);
    // Or the agent would open another one.
    result.map_err(|e| match stop::count() == ticket {
        true => format!("{e} The new tab is {number}."),
        false => e,
    })
}

/// From the answer to `open`.
fn opened(answer: &Value) -> Result<i64, String> {
    let tab = answer["tab"].as_i64();
    tab.ok_or("The extension has not said which tab it has opened.".into())
}

fn use_tab(
    allowed: &mut Allowed,
    questions: &mut dyn Questions,
    client: &str,
    number: u32,
    args: &Args,
) -> Result<Value, String> {
    let gone = || {
        match channel::has_ended(number) {
        true => format!("Tab {number} was one of a connection to Chrome that has ended, as when Chrome or Cursorious was started again. The tabs have new numbers now. Look with \"tab\": \"list\"."),
        false => format!("There is no tab {number}. Look again with \"tab\": \"list\"."),
    }
    };
    let (channel, chrome_tab) = channel::find_tab(number).ok_or_else(gone)?;
    let stay = Stay::begin(&channel, chrome_tab, args.last);
    let tabs = tabs_of(&channel, allowed.ticket).map_err(|e| e.to_string())?;
    let tab = tabs.into_iter().find(|t| t.tab == chrome_tab);
    let tab = tab.ok_or_else(gone)?;
    // Chrome says nothing of the empty page until it is there.
    let is_empty = ["", EMPTY].contains(&&*tab.url) && allowed.own.contains(&number);
    if is_empty && tab.leaving {
        return Err(LEAVING.into());
    }
    let first = args.steps.as_ref().and_then(|steps| steps.first());
    // Where it goes first counts for one without a page.
    let address = match (is_empty, first) {
        (false, _) => None,
        (true, Some(Step::Go(address))) => Some(web(address)?),
        (true, Some(Step::CloseTab(_))) => {
            return close_empty(&channel, chrome_tab, number, allowed)
        }
        (true, _) => return Err(STILL_EMPTY.into()),
    };
    let site = match &address {
        Some(url) => Site::from(url),
        None => Site::of(&tab.url).map_err(|_| NO_PAGE)?,
    };
    let of = channel.clone();
    questions.until(Arc::new(move || of.is_gone()));
    allowed.site(&site, || {
        questions.site(&site, address.as_ref().map(Url::as_str))
    })?;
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
        site,
        allowed,
        stay: &stay,
    };
    work(tab, questions, client, None, args)
}

/// Nothing of it is looked at, and no site is there to ask for.
fn close_empty(
    channel: &Channel,
    chrome_tab: i64,
    number: u32,
    allowed: &mut Allowed,
) -> Result<Value, String> {
    let ticket = allowed.ticket;
    let ask = |cmd, limit| {
        let args = json!({"tab": chrome_tab});
        let answer = channel.request(ticket, cmd, args, limit, &mut |_| Ok(()));
        answer.map_err(|e| e.to_string())
    };
    let mut result = ask("close", GO);
    // It has shown a page before, and the extension has to look at what is there now.
    if result.as_ref().is_err_and(|e| has_let_go(e)) {
        result = ask("attach", ATTACH).and_then(|_| ask("close", GO));
        if result.is_err() {
            let _ = ask("idle", QUICK);
        }
    }
    result.map_err(not_closed)?;
    allowed.own.remove(&number);
    allowed.told.remove(&number);
    Ok(json!({"closed_tab": number}))
}
/// What the extension says instead of closing a tab.
fn not_closed(e: String) -> String {
    match e.as_str() {
        "unsaved" => UNSAVED.into(),
        "shown" => SHOWN.into(),
        "leaving" => LEAVING.into(),
        e if e.contains("Unknown command") => TOO_OLD.into(),
        _ => e,
    }
}

/// Chrome may come to the front by itself while the user is elsewhere.
fn keep_user(chrome: i32) -> Option<Guard> {
    // Tests have no Chrome, and the user goes on with their work meanwhile.
    if cfg!(test) || server::answers().is_some() {
        return None;
    }
    let user = direct::front_pid();
    (user != Some(chrome)).then(|| Guard::start(chrome, user))
}

/// Everything from attaching to letting go. The sites are allowed by now.
fn work(
    tab: Tab,
    questions: &mut dyn Questions,
    client: &str,
    url: Option<&Url>,
    args: &Args,
) -> Result<Value, String> {
    if args.steps.is_none() {
        lock::touch_tab();
    }
    let _guard = keep_user(tab.channel.pid());
    let _working = tab.channel.work(tab.chrome_tab);
    let mut run = Run::new(tab, questions, client, args.steps.is_some(), args.positions);
    (run.is_last, run.image, run.want) = (args.last, args.image, args.want);
    run.all(url, args.steps.as_deref()).map_err(|mut e| {
        // With the page it has been told already.
        if run.sure().is_ok() && !e.contains("\nThe page now: ") {
            for said in run.page_said() {
                e.push_str(&format!("\n{said}"));
            }
        }
        e
    })
}

/// What the user has to know of an address before it is opened.
fn risk_of(url: &Url) -> Result<Option<String>, String> {
    match judge_address(url) {
        Verdict::Go => Ok(None),
        Verdict::Ask(what) | Verdict::AskOncePerCall(what) => Ok(Some(what)),
        Verdict::Refuse(why) => Err(why),
    }
}
/// Every time anew.
fn allow_risky(allowed: &Allowed, questions: &mut dyn Questions, what: &str) -> Result<(), String> {
    match allowed.all || allowed.hears(|| questions.risky(what))? {
        true => Ok(()),
        false => Err("The user did not allow this action.".into()),
    }
}

/// Steps in a window that no tab has.
fn needs_front(step: &Step) -> bool {
    matches!(
        step,
        Step::Menu(_) | Step::Drag(_) | Step::Move(_) | Step::DragTo(_) | Step::TypeRing(_)
    )
}

/// What nothing may come of. A text goes to places that cannot be read, such as a drawing,
/// and whoever is told that nothing has changed types it again.
fn is_press(step: &Step) -> bool {
    matches!(
        step,
        Step::Press(_)
            | Step::Click(_)
            | Step::DoubleClick(_)
            | Step::RightClick(_)
            | Step::ShiftClick(_)
            | Step::CmdClick(_)
    )
}
fn only_presses(steps: &[Step]) -> bool {
    let is_quiet =
        |step: &Step| matches!(step, Step::Hover(_) | Step::WaitText(_) | Step::WaitMs(_));
    steps.iter().any(is_press) && steps.iter().all(|step| is_press(step) || is_quiet(step))
}
const UNCHANGED: &str = "What can be read of the page is the same as before these steps. If they were meant to change something here, look for another way before you repeat them. What is only drawn or sent in the background does not show here.";

/// Chrome would open another tab or window for it, in front of the user.
const LEADS: &str = "This leads to another page, and with cmd or shift Chrome would open it in a new tab or window. Nothing was pressed. Press it, or open its address with \"tab\": \"new\".";
/// The page has asked for them and has not got them yet.
const WANTS_FILES: &str = "The page wants files to be chosen, and no panel was opened. Give them with {\"files\": [\"/path/of/file\"]} as the next step, which asks the user, or leave it to them.";
const NO_WISH: &str = "The page has not asked for files. Press the button for it first, and send files right after that in the same call.";
const NO_ACCESS: &str = "Chrome does not let the extension give files to pages yet. Nothing was given. Ask the user to open chrome://extensions, choose Details at Cursorious and switch on \"Allow access to file URLs\", once.";
const FILE_CHANGED: &str =
    "The file has changed its place while the user was asked, so it was not given.";
const NOT_OWN: &str = "Only a tab that you have opened yourself can be closed, and this one is not. Leave it to the user.";
const SHOWN: &str = "The user has this tab in view, so it stays open.";
const TOO_OLD: &str = "The extension in Chrome is older than Cursorious and cannot do this yet, so nothing was done. Ask the user to update it.";

fn controls_of(page: &Page) -> HashSet<String> {
    labels(page.controls.iter().map(|c| (&*c.role, &*c.name)))
}

fn fit_a_tab(steps: &[Step]) -> Result<(), String> {
    match steps.iter().position(needs_front) {
        None => Ok(()),
        Some(i) => Err(format!("Step {} of {} does not work in a tab. There are press, fill, click, double_click, right_click, shift_click, cmd_click, type, key, scroll, hover, wait_text, wait_ms, go, files and close_tab. None of the steps has run.", i + 1, steps.len())),
    }
}

/// What `aim` tells first. Without a token one of the sites is not allowed, and
/// nothing else is told.
#[derive(Deserialize)]
struct Aim {
    page: String,
    /// Of the innermost frame.
    site: String,
    /// Of a frame that lies there under something else.
    under: Option<String>,
    token: Option<u64>,
    /// Pressing it opens something of macOS, in front of the user.
    opens: Option<String>,
    /// How it is filled in, whatever role the page gives it.
    takes: Option<String>,
    /// The document, the frame and the node, as one word.
    place: Option<String>,
    disabled: Option<bool>,
}
struct Aimed {
    token: u64,
    place: String,
    is_disabled: bool,
    element: Element,
    opens: Option<String>,
    is_list: bool,
    /// If it was found by its row: its `ref`, and what the row says.
    row: Option<(String, String)>,
}
impl Aimed {
    fn stays_closed(&self) -> Result<(), String> {
        match self.opens.as_deref() {
            None => Ok(()),
            Some("menu") => Err("This list would open a menu of macOS in front of the user. Use fill with the option.".into()),
            Some("calendar") => Err("This could open a calendar in front of the user. Use fill with the value, for example 2026-12-23.".into()),
            Some("files") => Err("This opens a panel of macOS for files. Send {\"press\": …} for it and {\"files\": [\"/path\"]} right after that, and no panel opens.".into()),
            Some(_) => Err("This would open a panel of macOS in front of the user. Leave it to them.".into()),
        }
    }
}
/// The field that the page has asked files for.
#[derive(Deserialize)]
struct Wanted {
    number: u64,
    several: bool,
    page: String,
    /// Of the frame it is in.
    site: String,
}
fn whole(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => path.into(),
    }
}
/// Whether a row says what it said before. The pointer has come there meanwhile, and that
/// often brings a few words more or takes some away. The extension cuts long ones.
fn is_same_row(before: &str, now: &str) -> bool {
    const CUT: usize = 50;
    let words = |row: &str| -> Vec<String> {
        let mut words: Vec<String> = row.split_whitespace().map(String::from).collect();
        if row.chars().count() > CUT && words.len() > 1 {
            words.pop();
        }
        words
    };
    let (before, now) = (words(before), words(now));
    let is_part = |some: &[String], all: &[String]| {
        let mut all = all.iter();
        !some.is_empty() && some.iter().all(|word| all.any(|one| one == word))
    };
    is_part(&before, &now) || is_part(&now, &before)
}
/// Where a file really is. The page gets that one, and the user is asked about it.
fn real_file(path: &str) -> Result<String, String> {
    let real = std::fs::canonicalize(whole(path))
        .ok()
        .filter(|p| p.is_file());
    let real = real.and_then(|real| real.into_os_string().into_string().ok());
    real.ok_or_else(|| format!("There is no file {path} that can be given."))
}
/// What the page says of an element, once nothing in it is secret.
#[derive(Deserialize)]
struct Shown {
    name: Option<String>,
    text: Option<String>,
    row: Option<String>,
    around: Option<Vec<(String, String)>>,
    href: Option<String>,
    action: Option<String>,
}
/// The answer to an input.
fn has_arrived(answer: &Value) -> Result<(), String> {
    match answer["sure"] == true {
        true => Ok(()),
        false => Err(NOT_SURE.into()),
    }
}

/// What a field has made of a text.
enum Now {
    /// Or nothing is known of it.
    AsTyped,
    Holds(String),
    Untold,
}

/// Every one as long as the extension takes it, and no character is cut in two.
fn parts(text: &str) -> Vec<&str> {
    let (mut parts, mut from, mut units) = (Vec::new(), 0, 0);
    for (at, c) in text.char_indices() {
        if units + c.len_utf16() > PART {
            parts.push(&text[from..at]);
            (from, units) = (at, 0);
        }
        units += c.len_utf16();
    }
    if from < text.len() {
        parts.push(&text[from..]);
    }
    parts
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
            Ok(_) => Err(READ_CHANGED.into()),
            Err(_) => Err(NO_PAGE.into()),
        },
    }
}

/// What Chrome and the extension say of a tab that is not attached any more, or
/// cannot be, because of what is in its page.
fn has_let_go(error: &str) -> bool {
    [
        "The tab is not attached.",
        "Chrome has let the tab go.",
        "Debugger is not attached",
        "Detached while handling command",
        "Cannot access a chrome-extension://",
    ]
    .iter()
    .any(|one| error.starts_with(one))
}

fn elsewhere(site: &Site) -> String {
    format!("The page is now on {site}. Call again, so that the user can be asked.")
}
fn disabled(name: &str) -> String {
    format!("\"{name}\" is disabled.")
}
/// What a field of the page has in it.
fn held(value: &str) -> String {
    match quoted(value, 160) {
        text if text.is_empty() => "holds nothing".into(),
        text => format!("holds “{text}”"),
    }
}
fn shown_as_changed<T>(result: Result<T, String>) -> Result<T, String> {
    result.map_err(|e| match e == CHANGED {
        true => CHANGED_SHOWN.into(),
        false => e,
    })
}

pub struct Tab<'a> {
    pub channel: Arc<Channel>,
    pub chrome_tab: i64,
    pub number: u32,
    /// Where the agent has gone, not where the page leads by itself.
    pub site: Site,
    pub allowed: &'a mut Allowed,
    pub stay: &'a Stay,
}

/// The work in one tab. When it is dropped, the page is left to itself again.
pub struct Run<'a> {
    pub tab: Tab<'a>,
    pub questions: &'a mut dyn Questions,
    pub ticket: u64,
    /// Whose tabs these are.
    client: String,
    /// What the page wanted meanwhile.
    wants: Wants,
    /// Otherwise it only looks.
    acts: bool,
    is_last: bool,
    positions: bool,
    /// As in `Args`.
    image: Option<bool>,
    want: image::Want,
    started: Instant,
    /// How much of the time since then was spent on questions and other events.
    away: Duration,
    /// Of this, how long the agent has waited for a user who works in this tab.
    waited: Duration,
    /// The page as a step has read it, for the next name in the same step.
    page: Option<Page>,
    /// The controls before the last step that may have changed them, see `Awaited`.
    earlier: HashSet<String>,
    /// These steps begin on a page that this call has opened.
    is_new_page: bool,
    /// The agent has gone to a page that was not read yet. Until Chrome shows it, a new
    /// tab still has its empty one.
    is_coming: bool,
    /// Questions one yes is enough for.
    agreed: HashSet<String>,
    is_attached: bool,
    /// The page is left to itself again.
    is_over: bool,
    /// The agent goes to a page, so what is loaded is not wanted by the one before.
    is_going: bool,
    /// Something was sent to the page that can change it.
    has_acted: bool,
    /// An event could not be allowed, and that has ended the running request after
    /// it was sent.
    is_refused: bool,
    /// An event has ended a command, as when the user has said no.
    is_ended: bool,
    /// Something was sent to the tab since `page` was read.
    is_old: bool,
    /// Where the next input has to go, as in `Aimed`.
    in_row: Option<(String, String)>,
    /// Sites the user has said no to. Nobody is asked twice in a call.
    refused: HashSet<Site>,
    /// The sign on the screen, and what it says.
    sign: Option<(Site, Option<lock::Hold>)>,
}
impl Drop for Run<'_> {
    fn drop(&mut self) {
        self.rest();
    }
}
impl<'a> Run<'a> {
    fn new(
        tab: Tab<'a>,
        questions: &'a mut dyn Questions,
        client: &str,
        acts: bool,
        positions: bool,
    ) -> Self {
        let mut run = Run {
            ticket: tab.allowed.ticket,
            tab,
            questions,
            client: client.into(),
            wants: Wants::default(),
            acts,
            is_last: false,
            positions,
            image: None,
            want: image::Want::default(),
            started: Instant::now(),
            away: Duration::ZERO,
            waited: Duration::ZERO,
            page: None,
            earlier: HashSet::new(),
            is_new_page: false,
            is_coming: false,
            agreed: HashSet::new(),
            is_attached: false,
            is_over: false,
            is_going: false,
            has_acted: false,
            is_refused: false,
            is_ended: false,
            is_old: false,
            in_row: None,
            refused: HashSet::new(),
            sign: None,
        };
        run.watch(None);
        run
    }

    /// What the page still wanted is over, and the extension refuses what is held.
    /// The page that has opened this one goes on meanwhile.
    fn rest(&mut self) {
        if std::mem::replace(&mut self.is_over, true) {
            return;
        }
        let Wants {
            opener,
            later,
            of_opener,
            ..
        } = &mut self.wants;
        let mut keep = |event: Event| {
            if Some(event.tab()) == *opener {
                of_opener.push(event);
            }
            Ok(())
        };
        for event in later.drain(..) {
            let _ = keep(event);
        }
        let args = json!({"tab": self.tab.chrome_tab});
        let channel = &self.tab.channel;
        let _ = channel.request(self.ticket, "idle", args, QUICK, &mut keep);
    }

    /// A command for this tab. Events are handled while it waits.
    fn request(&mut self, cmd: &str, mut args: Value, limit: Duration) -> Result<Value, String> {
        stop::keep_awake_unless_stopped(self.ticket);
        args["tab"] = json!(self.tab.chrome_tab);
        // Left behind by an event that has ended the last one.
        self.handle_all().inspect_err(|_| self.is_ended = true)?;
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let mut on_event = |event| {
            let result = self.on_event(event);
            self.is_ended |= result.is_err();
            result
        };
        let answer = channel.request(ticket, cmd, args, limit, &mut on_event);
        answer.map_err(|e| {
            self.is_refused &= !matches!(e, Failure::Unsent(_));
            match e.to_string() {
                e if has_let_go(&e) => LET_GO.into(),
                e => e,
            }
        })
    }

    fn attach(&mut self) -> Result<(), String> {
        self.request("attach", json!({}), ATTACH)?;
        self.is_attached = true;
        // What the extension has kept since the last call has come by now.
        let kept = self.tab.channel.take_kept(self.tab.chrome_tab);
        self.wants.later.extend(kept);
        self.handle_all()
    }

    /// Tells the user where the agent works, as long as it does more than look.
    fn show(&mut self, site: &Site) -> Result<(), String> {
        if !self.acts || self.sign.as_ref().is_some_and(|(shown, _)| shown == site) {
            return Ok(());
        }
        // Tests show nothing on the screen of whoever runs them.
        let hold = match cfg!(test) || server::answers().is_some() {
            true => None,
            false => Some(lock::Hold::tab(
                &site_shown(site),
                self.tab.number,
                &self.client,
                self.is_last,
            )?),
        };
        self.sign = Some((site.clone(), hold));
        Ok(())
    }

    /// The site of the address has to be allowed. Every redirect comes as an event.
    fn go(&mut self, url: &Url) -> Result<(), String> {
        self.has_acted = true;
        self.is_going = true;
        let answer = self.request("go", json!({"url": url.as_str()}), GO);
        self.is_going = false;
        answer.map_err(|e| match e == "unsaved" {
            true => UNSAVED.into(),
            false => e,
        })?;
        self.tab.site = Site::from(url);
        self.is_coming = true;
        Ok(())
    }

    /// The same as a step, or for a new tab. A tab of the user is only left with a
    /// yes, every time.
    fn go_to(&mut self, address: &str) -> Result<(), String> {
        let url = web(address)?;
        let risk = risk_of(&url)?;
        let is_own = self.tab.allowed.own.contains(&self.tab.number);
        let mut left = None;
        let what = match is_own || self.tab.allowed.all {
            true => risk,
            false => {
                let page = self.read()?;
                let title = quoted(&page.title, 80);
                left = Some(page.url);
                let title = match title.is_empty() {
                    true => "a page without a title".into(),
                    false => format!("“{title}”"),
                };
                let leave = format!(
                    "leave {title} and open {}",
                    address_shown(url.as_str(), false)
                );
                Some(risk.map_or(leave.clone(), |risk| format!("{leave}\n{risk}")))
            }
        };
        if let Some(what) = what {
            self.ask_risky(&what)?;
        }
        self.ask_for(url.as_str())?;
        self.give_way()?;
        // The yes was about that page. Titles change by themselves.
        if let Some(left) = left {
            if self.read()?.url != left {
                return Err(
                    "The tab shows another page than the one the user was asked about. Look again."
                        .into(),
                );
            }
        }
        match self.go(&url) {
            Err(e) if e == UNSAVED => {
                // The next steps are meant for the new page.
                let (number, problem) = self.open_tab(&url)?;
                return Err(match problem {
                    None => format!("{e} The address was opened in the new tab {number} instead, so go on there."),
                    Some(problem) => format!("{e} The address was meant for the new tab {number} instead, but: {problem}"),
                });
            }
            result => result?,
        }
        self.settled().map(|_| ())
    }

    /// To the field that has asked for them. The user is asked every time.
    fn give_files(&mut self, paths: &[String]) -> Result<(), String> {
        let real = |path: &String| real_file(path);
        let files = paths.iter().map(real).collect::<Result<Vec<_>, _>>()?;
        let until = self.worked() + APPEARS;
        let wanted = loop {
            let answer = self.request("wanted", json!({}), ACT);
            let answer = answer.map_err(|e| match e.as_str() {
                "no access" => NO_ACCESS.into(),
                e if e.contains("Unknown command") => TOO_OLD.into(),
                _ => e,
            })?;
            match Wanted::deserialize(&answer) {
                Ok(wanted) => break wanted,
                Err(_) if self.worked() > until => return Err(NO_WISH.into()),
                Err(_) => self.listen(AGAIN)?,
            }
        };
        if files.len() > 1 && !wanted.several {
            return Err("The page takes only one file here. Nothing was given.".into());
        }
        let page = Site::of(&wanted.page).map_err(|_| NO_PAGE)?;
        if !self.tab.allowed.may(&page) {
            return Err(elsewhere(&page));
        }
        let site = Site::of(&wanted.site).map_err(|_| NO_SITE)?;
        let started = Instant::now();
        let result = self.ask_site(&site, None);
        self.away += started.elapsed();
        result?;

        let mut sites = vec![page.to_string(), site.to_string()];
        sites.dedup();
        let address = |path: &Path| Url::from_file_path(path).ok().map(String::from);
        let real: Vec<_> = files.iter().map(|path| address(path.as_ref())).collect();
        let picked = Picked::of(&real);
        // A hidden name may also be a link to one that is not.
        let sent: Vec<_> = paths.iter().map(|path| address(&whole(path))).collect();
        let is_hidden = picked.needs_a_yes() || Picked::of(&sent).needs_a_yes();
        if !self.tab.allowed.all || is_hidden {
            self.is_there()?;
            let started = Instant::now();
            let questions = &mut self.questions;
            let answer = self.tab.allowed.hears(|| questions.files(&picked, &sites));
            self.away += started.elapsed();
            self.is_there()?;
            if !answer? {
                return Err(
                    "The user did not allow this file. Nothing was given to the page.".into(),
                );
            }
        }
        if files
            .iter()
            .any(|path| real_file(path).as_ref() != Ok(path))
        {
            return Err(FILE_CHANGED.into());
        }
        let args = json!({"number": wanted.number, "files": files});
        self.act("give", args)?;
        self.has_files();
        Ok(())
    }

    /// Only one the agent has opened. The user's own are theirs to close.
    fn close(&mut self) -> Result<(), String> {
        let number = self.tab.number;
        if !self.tab.allowed.own.contains(&number) {
            return Err(NOT_OWN.into());
        }
        self.give_way()?;
        // That it is let go is what is wanted now.
        self.is_attached = false;
        if let Err(e) = self.request("close", json!({}), GO) {
            self.is_attached = true;
            return Err(not_closed(e));
        }
        self.tab.allowed.own.remove(&number);
        self.tab.allowed.told.remove(&number);
        Ok(())
    }

    fn all(&mut self, url: Option<&Url>, steps: Option<&[Step]>) -> Result<Value, String> {
        self.show(&self.tab.site.clone())?;
        self.attach()?;
        if let Some(url) = url {
            self.go(url)?;
            self.is_new_page = true;
            if steps.is_some_and(|steps| !steps.is_empty()) {
                self.settled()?;
            }
        }
        match steps {
            Some(steps) => self.steps(steps),
            None => self.read().and_then(|page| self.told(&page)),
        }
    }

    /// Runs them in order and stops at the first that fails. Then the page is told
    /// as it is once it has come to rest.
    pub fn steps(&mut self, steps: &[Step]) -> Result<Value, String> {
        let n = steps.len();
        // The first name is looked for in the same reading.
        (self.page, self.is_ended) = (None, false);
        if only_presses(steps) {
            let page = self.read();
            self.sure()?;
            match page {
                Ok(page) => (self.page, self.is_old) = (Some(page), false),
                // The user has said no to something meanwhile, for example.
                Err(e) if self.is_ended => {
                    return self.failed(format!("Step 1 of {n} failed: {e}"), self.has_acted);
                }
                Err(_) => {}
            }
        }
        let before = self.page.clone();
        // After the address of a new page everything on it is new, also when the first step goes there.
        let is_awaited = steps.iter().any(|s| matches!(s, Step::WaitText(_)));
        let is_left = matches!(steps.first(), Some(Step::Go(_)));
        if is_awaited && !self.is_new_page && !is_left {
            let page = before.clone().or_else(|| self.read().ok());
            self.earlier = page.as_ref().map(controls_of).unwrap_or_default();
        }
        self.sure()?;
        for (i, step) in steps.iter().enumerate() {
            if i > 0 {
                self.page = None;
            }
            let result = self.step(step);
            // The page as it was read for this step.
            if let Some(page) = &self.page {
                self.earlier = controls_of(page);
            }
            if matches!(step, Step::Go(_)) {
                self.earlier.clear();
            }
            // Also when a stop came together with something else.
            self.sure()?;
            if let Err(e) = result {
                let ran = match i {
                    0 => String::new(),
                    1 => " Step 1 ran.".into(),
                    i => format!(" Steps 1 to {i} ran."),
                };
                return self.failed(
                    format!("Step {} of {n} failed: {e}{ran}", i + 1),
                    self.has_acted,
                );
            }
        }
        if matches!(steps.last(), Some(Step::CloseTab(_))) {
            let mut result = json!({"closed_tab": self.tab.number});
            let said = self.page_said();
            if !said.is_empty() {
                result["page_said"] = json!(said);
            }
            return Ok(result);
        }
        match self.settled() {
            Ok(page) => {
                let mut result = self.told(&page)?;
                let is_same = before.is_some_and(|before| page.says_the_same(&before));
                if is_same && !page.loading && !page.busy && self.page_said().is_empty() {
                    result["unchanged"] = json!(UNCHANGED);
                }
                Ok(result)
            }
            Err(e) => {
                self.sure()?;
                let ran = match n {
                    0 => String::new(),
                    1 => "Step 1 ran. After it: ".into(),
                    n => format!("All {n} steps ran. After them: "),
                };
                Err(format!("{ran}{e}"))
            }
        }
    }
    /// The error, and the page as it is now. What an input has started may still be
    /// on its way, and after this call nobody could be asked about it. A page that
    /// could not be read once is left alone.
    fn failed(&mut self, mut e: String, is_moving: bool) -> Result<Value, String> {
        let page = match is_moving {
            true => self.settled(),
            false => self.read(),
        };
        match page {
            Ok(page) => e.push_str(&format!("\nThe page now: {}", self.report(&page))),
            Err(more) if is_moving && !e.contains(&more) => {
                e.push_str(&format!(" Meanwhile: {more}"))
            }
            Err(_) => {}
        }
        self.sure()?;
        Err(e)
    }
    fn sure(&self) -> Result<(), String> {
        match stop::count() == self.ticket {
            true => Ok(()),
            false => Err(Failure::Stopped.to_string()),
        }
    }
    /// With the picture, if one is wanted. A missing one is no failure, as the steps
    /// have already run.
    fn told(&mut self, page: &Page) -> Result<Value, String> {
        let picture = self.image.map(|is_on| match is_on {
            true => self.picture(page),
            false => Err(image::SWITCHED_OFF.into()),
        });
        self.sure()?;
        let mut result = self.report(page);
        if let Some(picture) = picture {
            image::put(&mut result, picture, || lock::taken(self.ticket));
        }
        Ok(result)
    }
    /// The extension takes none that would show what `read` leaves out.
    fn picture(&mut self, page: &Page) -> Result<image::Picture, String> {
        if !page.is_read() {
            return Err("There is no picture, as the page could not be read.".into());
        }
        let allowed = &self.tab.allowed;
        let mut sites = allowed.sites.clone();
        // Only with the questions switched off there are more of them.
        let shown = page.frames.iter().map(|frame| &*frame.site);
        let shown = shown.chain([&*page.url]).flat_map(Site::of);
        sites.extend(shown.filter(|site| allowed.may(site)));
        let sites: Vec<String> = sites.iter().map(Site::to_string).collect();
        let answer = self.request("shot", json!({"sites": sites}), SHOT);
        let answer = answer.map_err(|e| match e.as_str() {
            "site" => SITE_SHOWN.into(),
            "secret" => SECRET_SHOWN.into(),
            _ => e,
        })?;
        image::of_tab(
            answer["png"].as_str().unwrap_or_default(),
            page.size,
            self.want,
        )
    }
    fn report(&mut self, page: &Page) -> Value {
        let mut result = describe(page, self.tab.number, self.positions, self.started);
        // Of texts with their positions nothing is left out, and nothing is kept.
        let before = self.tab.allowed.told.remove(&self.tab.number);
        if let Some(now) = Known::of(page).filter(|_| !self.positions) {
            if let Some(before) = before.filter(|_| self.acts) {
                leave_out(&mut result, &before, &now);
            }
            self.tab.allowed.told.insert(self.tab.number, now);
        }
        let said = self.page_said();
        if !said.is_empty() {
            result["page_said"] = json!(said);
        }
        result
    }

    fn step(&mut self, step: &Step) -> Result<(), String> {
        match step {
            Step::Press(Names::One(name)) => self.press_named(name, 1),
            Step::Press(Names::Many(names)) => {
                self.each(names, "pressed", |run, name| run.press_named(name, 1))
            }
            Step::Fill(Fields(fields)) => {
                self.each(fields, "filled", |run, (name, text)| run.fill(name, text))
            }
            Step::Click(place) => self.press_at(place, 1),
            Step::DoubleClick(place) => self.press_at(place, 2),
            Step::RightClick(place) => self.click_at(place, "right"),
            Step::ShiftClick(place) => self.click_at(place, "shift"),
            Step::CmdClick(place) => self.click_at(place, "cmd"),
            // Aiming takes the pointer there.
            Step::Hover(place) => match place {
                Place::Name(name) => self.aim_named(name, false).map(|_| ()),
                Place::Point(at) => self.aim_point(at).map(|_| ()),
            },
            Step::Type(text) => self.write(text),
            Step::Key(combo) => self.key(combo),
            Step::Scroll([x, y, lines]) => {
                let args = json!({"x": x, "y": y, "lines": lines});
                self.give_way()?;
                self.has_acted = true;
                self.request("scroll", args, ACT).map(|_| ())
            }
            Step::WaitText(text) => self.wait_text(text),
            Step::WaitMs(n) => self.listen(Duration::from_millis(*n)),
            Step::Go(address) => self.go_to(address),
            Step::Files(paths) => self.give_files(paths),
            Step::CloseTab(_) => self.close(),
            Step::Menu(_)
            | Step::Drag(_)
            | Step::Move(_)
            | Step::DragTo(_)
            | Step::TypeRing(_)
            | Step::Open => Err("This does not work in a tab.".into()),
        }
    }
    /// Says how far it came.
    fn each<T>(
        &mut self,
        all: &[T],
        done: &str,
        mut act: impl FnMut(&mut Self, &T) -> Result<(), String>,
    ) -> Result<(), String> {
        for (i, one) in all.iter().enumerate() {
            let result = act(self, one);
            result.map_err(|e| match all.len() {
                1 => e,
                n => format!("{e} {i} of {n} {done}."),
            })?;
        }
        Ok(())
    }

    /// The time since the start, without that of the user.
    fn worked(&self) -> Duration {
        self.started.elapsed().saturating_sub(self.away)
    }
    /// Lets time pass, but not for what happens in the page.
    fn listen(&mut self, time: Duration) -> Result<(), String> {
        stop::keep_awake_unless_stopped(self.ticket);
        self.handle_all()?;
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let mut on_event = |event| self.on_event(event);
        let result = channel.listen(ticket, time, &mut on_event);
        result.map_err(|e| e.to_string())
    }
    /// The page once nothing changes any more. One that never rests as it is then.
    fn settled(&mut self) -> Result<Page, String> {
        let until = self.worked() + LONGEST_REST;
        let comes = self.worked() + ACT;
        let mut last = None;
        loop {
            let now = match self.read() {
                // Between two pages.
                Err(e) if e == READ_CHANGED && self.worked() < until => None,
                Err(e) if e == NO_PAGE && self.is_coming && self.worked() < comes => None,
                now => Some(now?),
            };
            match now {
                Some(page) if self.worked() >= until => return Ok(page),
                Some(page) if !page.loading && last.as_ref() == Some(&page) => return Ok(page),
                now => last = now,
            }
            self.listen(REST)?;
        }
    }
    fn wait_text(&mut self, text: &str) -> Result<(), String> {
        let until = self.worked() + TEXT_APPEARS;
        let mut awaited = Awaited::new(text, self.earlier.clone());
        loop {
            match self.read() {
                Ok(page) => {
                    let texts = page.texts.iter().map(|t| t.name.as_str());
                    let controls = page.controls.iter();
                    let controls = controls.map(|c| (c.role.as_str(), c.name.as_str()));
                    if awaited.is_in(texts, controls) {
                        return Ok(());
                    }
                }
                Err(e) if e != READ_CHANGED => return Err(e),
                Err(_) => {}
            }
            if self.worked() > until {
                return Err(awaited.missed(text));
            }
            self.listen(AGAIN)?;
        }
    }

    fn ask_risky(&mut self, what: &str) -> Result<(), String> {
        self.is_there()?;
        let started = Instant::now();
        let result = allow_risky(self.tab.allowed, self.questions, what);
        self.away += started.elapsed();
        self.is_there()?;
        result
    }
    fn may(&mut self, aimed: &Aimed, act: &Act) -> Result<(), String> {
        match judge(Some(&aimed.element), act) {
            Verdict::Go => Ok(()),
            Verdict::Refuse(why) => Err(why),
            Verdict::Ask(_) => self.ask_named(aimed, act),
            Verdict::AskOncePerCall(what) => {
                if !self.agreed.contains(&what) {
                    self.ask_named(aimed, act)?;
                    self.agreed.insert(what);
                }
                Ok(())
            }
        }
    }
    /// It is judged by all that is known of it, but the question tells no secret.
    fn ask_named(&mut self, aimed: &Aimed, act: &Act) -> Result<(), String> {
        if self.tab.allowed.all {
            return Ok(());
        }
        let named = self.named(aimed)?;
        let what = match named.as_ref().map(|element| judge(Some(element), act)) {
            Some(Verdict::Ask(what) | Verdict::AskOncePerCall(what)) => what,
            // What makes it risky is hidden.
            _ => unnamed(&aimed.element, act),
        };
        self.ask_risky(&what)
    }
    /// The element with nothing in it that `read` would hide. `None` if nobody can
    /// tell what is secret.
    fn named(&mut self, aimed: &Aimed) -> Result<Option<Element>, String> {
        let answer = shown_as_changed(self.request("named", json!({"aim": aimed.token}), ACT))?;
        Ok(Shown::deserialize(answer).ok().and_then(|named| {
            Some(Element {
                name: named.name?,
                text: named.text?,
                // The one the agent has named, as `stays_in_row` looks for that.
                row: aimed.row.clone().map(|(_, row)| row).or(named.row),
                around: named.around?,
                href: named.href,
                action: named.action,
                ..aimed.element.clone()
            })
        }))
    }
    /// A press on it does nothing, and nobody should be asked about that.
    fn is_usable(&mut self, aimed: &Aimed) -> Result<(), String> {
        if !aimed.is_disabled {
            return Ok(());
        }
        let name = self.named(aimed)?.map(|element| shorten(&element.name));
        Err(match name.filter(|name| !name.is_empty()) {
            Some(name) => disabled(&name),
            None => "What is there is disabled.".into(),
        })
    }

    /// What is there, once all its sites are allowed. Nothing is judged yet.
    fn aim(&mut self, query: Value) -> Result<Aimed, String> {
        // It takes the pointer there, and scrolls.
        self.give_way()?;
        let mut sites = self.tab.allowed.sites.clone();
        // Each time for a site more, and the page may change meanwhile.
        for _ in 0..5 {
            let mut args = query.clone();
            args["sites"] = sites.iter().map(Site::to_string).collect();
            let answer = self.request("aim", args, ACT)?;
            let unclear = "The extension has sent an answer that cannot be read.";
            let aim = Aim::deserialize(&answer).map_err(|_| unclear)?;
            let page = Site::of(&aim.page).map_err(|_| NO_PAGE)?;
            if !self.tab.allowed.may(&page) {
                return Err(elsewhere(&page));
            }
            sites.insert(page);
            for site in std::iter::once(&aim.site).chain(&aim.under) {
                let site = Site::of(site).map_err(|_| NO_SITE)?;
                let started = Instant::now();
                let result = self.ask_site(&site, None);
                self.away += started.elapsed();
                result?;
                sites.insert(site);
            }
            if let Some(token) = aim.token {
                // Why it does not fit would quote what is in it.
                let element = Element::deserialize(&answer).map_err(|_| unclear)?;
                return Ok(Aimed {
                    token,
                    place: aim.place.ok_or(unclear)?,
                    is_disabled: aim.disabled.ok_or(unclear)?,
                    element,
                    opens: aim.opens,
                    is_list: aim.takes.as_deref() == Some("option"),
                    row: None,
                });
            }
        }
        Err(CHANGED.into())
    }
    fn aim_point(&mut self, [x, y]: &[f64; 2]) -> Result<Aimed, String> {
        shown_as_changed(self.aim(json!({"x": x, "y": y})))
    }
    fn aim_focus(&mut self) -> Result<Aimed, String> {
        shown_as_changed(self.aim(json!({"focus": true})))
    }
    /// What has this name, as soon as it is there. `fill`: it need not be in view.
    /// Nothing has happened to it yet, so it may be looked for as often as needed.
    fn aim_named(&mut self, name: &str, fill: bool) -> Result<(String, Aimed), String> {
        let until = self.worked() + APPEARS;
        loop {
            let problem = match self.aim_once(name, fill) {
                Ok(found) => return Ok(found),
                Err(problem) => problem,
            };
            let may_pass = is_missing(&problem)
                || [CHANGED, READ_CHANGED].contains(&problem.as_str())
                || problem == disabled(name);
            if !may_pass || self.worked() > until {
                return shown_as_changed(Err(problem));
            }
            self.page = None;
            self.listen(AGAIN)?;
        }
    }
    fn aim_once(&mut self, name: &str, fill: bool) -> Result<(String, Aimed), String> {
        let page = match self.page.take() {
            // After an input another row may stand where this one was.
            Some(page) if !(self.is_old && names_a_row(name)) => page,
            _ => {
                self.is_old = false;
                self.read()?
            }
        };
        let page = self.page.insert(page);
        let (item, by_row) = match page.find_by(name) {
            Err(_) if fill => page.find_by(&page.field(name))?,
            found => found?,
        };
        if !item.enabled {
            return Err(disabled(name));
        }
        let role = item.role.clone();
        let row = item.row.clone().filter(|_| by_row);
        let row = row.map(|row| (item.r#ref.clone(), row));
        let query = json!({"ref": item.r#ref, "role": item.role, "name": item.name, "fill": fill});
        let aimed = self.aim(query)?;
        Ok((role, Aimed { row, ..aimed }))
    }
    /// Whether what was found by its row still stands in that one. Pages often keep their
    /// elements and only write something else into them.
    fn stays_in_row(&mut self, (node, row): &(String, String)) -> Result<(), String> {
        let page = self.read()?;
        let mut same = page.controls.iter().filter(|i| i.r#ref == *node);
        let is_same = |now: &str| is_same_row(row, now);
        match same.any(|i| i.row.as_deref().is_some_and(is_same)) {
            true => Ok(()),
            false => shown_as_changed(Err(CHANGED.into())),
        }
    }

    fn press_named(&mut self, name: &str, count: u8) -> Result<(), String> {
        let (_, aimed) = self.aim_named(name, false)?;
        self.press(&aimed, count)
    }
    fn press_at(&mut self, place: &Place, count: u8) -> Result<(), String> {
        match place {
            Place::Name(name) => self.press_named(name, count),
            Place::Point(at) => {
                let aimed = self.aim_point(at)?;
                self.press(&aimed, count)
            }
        }
    }
    /// With the right button or a modifier.
    fn click_at(&mut self, place: &Place, how: &str) -> Result<(), String> {
        let aimed = match place {
            Place::Name(name) => self.aim_named(name, false)?.1,
            Place::Point(at) => self.aim_point(at)?,
        };
        self.is_usable(&aimed)?;
        aimed.stays_closed()?;
        let leads = aimed.element.href.is_some() || aimed.element.submits;
        if leads && how != "right" {
            return Err(LEADS.into());
        }
        self.may(&aimed, &Act::Press)?;
        self.in_row = aimed.row.clone();
        let answer = self.act("click", json!({"aim": aimed.token, "how": how}));
        let answer = answer.map_err(|e| match e.contains("Unknown command") {
            true => TOO_OLD.into(),
            false => e,
        })?;
        has_arrived(&answer)
    }
    fn press(&mut self, aimed: &Aimed, count: u8) -> Result<(), String> {
        self.is_usable(aimed)?;
        // While an input is on its way the extension catches the panel for files.
        if aimed.opens.as_deref() != Some("files") || count != 1 {
            aimed.stays_closed()?;
        }
        let act = match count {
            2 => Act::PressTwice,
            _ => Act::Press,
        };
        self.may(aimed, &act)?;
        self.in_row = aimed.row.clone();
        let answer = self.act("press", json!({"aim": aimed.token, "count": count}))?;
        has_arrived(&answer)
    }
    fn act(&mut self, cmd: &str, args: Value) -> Result<Value, String> {
        // What was aimed at is checked by the extension, also after a wait.
        self.give_way()?;
        if let Some(row) = self.in_row.take() {
            // The user may work in this tab meanwhile, and then all of it may have changed.
            loop {
                self.stays_in_row(&row)?;
                if !self.give_way()? {
                    break;
                }
            }
        }
        (self.has_acted, self.is_refused, self.is_old) = (true, false, true);
        let answer = shown_as_changed(self.request(cmd, args, ACT));
        self.tab.stay.has_input();
        answer.map_err(|e| match self.is_refused {
            true => format!("{e} The input was on its way then and may have taken effect."),
            false => e,
        })
    }

    fn fill(&mut self, name: &str, text: &str) -> Result<(), String> {
        let (role, aimed) = self.aim_named(name, true)?;
        if aimed.opens.as_deref() == Some("files") {
            aimed.stays_closed()?;
        }
        // No Return is pressed for a line break here, so none is asked for.
        let line = text.replace('\n', " ");
        let act = match role.as_str() {
            _ if aimed.is_list => Act::Choose(text),
            "PopUpButton" | "listbox" => Act::Choose(text),
            "TextField" | "TextArea" | "ComboBox" => Act::Type(&line),
            _ => return Err(format!("\"{name}\" is a {role}, not a text field.")),
        };
        if text.contains('\n') && role != "TextArea" {
            return Err(one_line(name));
        }
        self.is_usable(&aimed)?;
        self.may(&aimed, &act)?;
        self.in_row = aimed.row.clone();
        let answer = self.act("set", json!({"aim": aimed.token, "text": text}))?;
        if answer["sure"] == false {
            return Err(NOT_SURE.into());
        }
        // An editor writes some spaces as others.
        let plain = |text: &str| text.replace('\u{a0}', " ").trim().to_string();
        match answer["value"].as_str() {
            Some(value) if plain(value) == plain(text) => Ok(()),
            Some(value) => Err(format!("\"{name}\" {} now, not this text.", held(value))),
            None => Err(format!("\"{name}\" does not hold this text now.")),
        }
    }

    fn key(&mut self, combo: &str) -> Result<(), String> {
        let aimed = self.aim_focus()?;
        if !matches!(keys::parse(combo)?.last(), Some(Named::Tab | Named::Escape)) {
            aimed.stays_closed()?;
        }
        self.may(&aimed, &Act::Key(combo))?;
        self.stroke(&aimed, combo)
    }
    fn stroke(&mut self, aimed: &Aimed, combo: &str) -> Result<(), String> {
        let answer = self.act("key", json!({"aim": aimed.token, "key": combo}))?;
        has_arrived(&answer)
    }

    /// Types where the keyboard is. Return is typed for a line break, and may send
    /// the text. So the user is asked once for all of it, before anything is typed.
    fn write(&mut self, text: &str) -> Result<(), String> {
        let first = self.aim_focus()?;
        self.may(&first, &Act::Type(text))?;
        let mut typed = 0;
        let result = self.write_into(&first, text, &mut typed).and_then(|now| {
            // Many fields change what is typed, so that is no failure.
            let name = quoted(&first.element.name, 80);
            match now {
                Now::AsTyped => Ok(()),
                Now::Holds(value) => self.note(&format!("“{name}” {} now.", held(&value))),
                Now::Untold => self.note(UNTOLD),
            }
        });
        // Never what was typed, as the page may have moved it elsewhere.
        result.map_err(|e| match typed {
            0 => e,
            _ => format!(
                "{e} {typed} of {} characters were typed before.",
                text.chars().count()
            ),
        })
    }
    fn write_into(&mut self, first: &Aimed, text: &str, typed: &mut usize) -> Result<Now, String> {
        let plain = |text: &str| text.split_whitespace().collect::<String>();
        let mut now = Now::AsTyped;
        let agreed = judge(Some(&first.element), &Act::Type(text));
        for (i, line) in text.split(is_break).enumerate() {
            if i > 0 {
                let aimed = self.aim_same(first, text, &agreed)?;
                self.stroke(&aimed, "return")?;
                *typed += 1;
            }
            if line.is_empty() {
                continue;
            }
            let mut aimed = self.aim_same(first, text, &agreed)?;
            for part in parts(line) {
                if self.give_way()? {
                    aimed = self.aim_same(first, text, &agreed)?;
                }
                let answer = self.act("insert", json!({"aim": aimed.token, "text": part}))?;
                has_arrived(&answer)?;
                *typed += part.chars().count();
                now = match answer["value"].as_str() {
                    Some(value) if plain(value).contains(&plain(part)) => Now::AsTyped,
                    Some(value) => Now::Holds(value.into()),
                    None if answer["changed"] == true => Now::Untold,
                    None => Now::AsTyped,
                };
            }
        }
        Ok(now)
    }
    /// The yes holds for one element, and only while the question would be the same.
    fn aim_same(&mut self, first: &Aimed, text: &str, agreed: &Verdict) -> Result<Aimed, String> {
        let aimed = self.aim_focus()?;
        match judge(Some(&aimed.element), &Act::Type(text)) {
            _ if aimed.place != first.place => {}
            now if now == *agreed => return Ok(aimed),
            Verdict::Refuse(why) => return Err(why),
            _ => {}
        }
        Err("The keyboard is elsewhere now, or the field has changed. Look again.".into())
    }

    /// Before a page is loaded.
    fn ask_for(&mut self, address: &str) -> Result<(), String> {
        let url = web(address)?;
        self.ask_site(&Site::from(&url), Some(url.as_str()))
    }
    fn ask_site(&mut self, site: &Site, address: Option<&str>) -> Result<(), String> {
        self.is_there()?;
        let (questions, refused) = (&mut self.questions, &self.refused);
        let ask = || !refused.contains(site) && questions.site(site, address);
        let result = self.tab.allowed.site(site, ask);
        self.is_there()?;
        if result.is_err() {
            self.refused.insert(site.clone());
        }
        result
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
                return Err(elsewhere(&site));
            }
            self.show(&site)?;
            // Only with the questions switched off a site can be new here.
            if page.is_read() || !sites.insert(site) {
                self.is_coming = false;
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
    use std::{
        cell::Cell,
        sync::atomic::{AtomicBool, Ordering::SeqCst},
        thread::scope,
    };

    /// The extension as far as a call can see it. Every page has a button "Save".
    pub struct Browser {
        pub fake: Fake,
        /// Id, address and title.
        pub tabs: Vec<(i64, String, String)>,
        /// What is on every page, as `aim` tells it. Its place here is its node.
        pub controls: Vec<Value>,
        /// And what is written there.
        pub texts: Vec<String>,
        /// Which of them has the keyboard.
        pub focus: usize,
        /// The commands it has got.
        pub heard: Vec<Value>,
    }
    pub fn control(role: &str, name: &str) -> Value {
        json!({
            "role": role, "name": name, "text": "", "around": [], "submits": false, "search": false,
            "secret": false, "secret_form": false, "editable": role.starts_with("Text"), "canvas": false,
            "href": null, "download": false, "action": null, "opens": null, "under": null,
            "disabled": false,
        })
    }
    impl Browser {
        pub fn new(place: &Place, tabs: &[(i64, &str, &str)]) -> Self {
            let tabs = tabs
                .iter()
                .map(|(id, url, title)| (*id, url.to_string(), title.to_string()));
            Browser {
                fake: place.chrome(),
                tabs: tabs.collect(),
                controls: vec![control("Button", "Save")],
                texts: Vec::new(),
                focus: 0,
                heard: Vec::new(),
            }
        }
        pub fn number(&self, tab: i64) -> u32 {
            channel::tab_number(&self.fake.channel, tab)
        }
        /// What was sent to controls, by their names, in this order.
        pub fn acts(&self) -> Vec<String> {
            let acts = ["press", "insert", "key", "set"];
            let sent = self
                .heard
                .iter()
                .filter(|c| acts.contains(&c["cmd"].as_str().unwrap()));
            let told = sent.map(|c| {
                let name = &self.controls[c["aim"].as_u64().unwrap() as usize - 100]["name"];
                let what = c["text"].as_str().or(c["key"].as_str()).unwrap_or_default();
                format!(
                    "{} {} {what}",
                    c["cmd"].as_str().unwrap(),
                    name.as_str().unwrap()
                )
            });
            told.map(|t| t.trim().to_string()).collect()
        }
        pub fn commands(&self) -> Vec<&str> {
            self.heard
                .iter()
                .map(|c| c["cmd"].as_str().unwrap())
                .collect()
        }
        pub fn go(&mut self, tab: i64, url: &str) {
            let tab = self.tabs.iter_mut().find(|t| t.0 == tab).unwrap();
            (tab.1, tab.2) = (url.into(), format!("Title of {url}"));
        }
        pub fn is_told(&mut self, event: Value) {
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
                let controls = self.controls.iter().enumerate().map(|(i, c)| {
                    json!({
                        "ref": format!("F:L:{i}"), "role": c["role"], "name": c["name"], "value": c["value"], "row": c["row"], "several": c["row"].is_string(),
                        "rect": [0.0, 0.0, 10.0, 10.0], "enabled": true, "secret": c["secret"],
                    })
                });
                page["controls"] = controls.collect();
                let texts = self.texts.iter().enumerate().map(|(i, text)| {
                    json!({
                        "ref": format!("F:L:{}", 1000 + i), "role": "StaticText", "name": text, "value": null,
                        "rect": [0.0, 0.0, 10.0, 10.0], "enabled": true, "secret": false, "place": i,
                    })
                });
                page["texts"] = texts.collect();
            }
            page
        }
        /// As act.js does it. A point stands for the control with the number `x`.
        fn aim(&self, command: &Value) -> Value {
            let (_, url, _) = self.tabs.iter().find(|t| t.0 == command["tab"]).unwrap();
            let place = match command["ref"].as_str() {
                Some(name) => name.rsplit(':').next().unwrap().parse().unwrap(),
                None if command["focus"] == true => self.focus,
                None => command["x"].as_f64().unwrap() as usize,
            };
            let mut found = self.controls[place].clone();
            found["page"] = json!(Site::of(url).unwrap().to_string());
            if found["site"].is_null() {
                found["site"] = found["page"].clone();
            }
            let sites = command["sites"].as_array().unwrap();
            let is_allowed = |key: &str| found[key].is_null() || sites.contains(&found[key]);
            if !["page", "site", "under"].iter().all(|key| is_allowed(key)) {
                return json!({"page": found["page"], "site": found["site"], "under": found["under"]});
            }
            found["token"] = json!(100 + place);
            found["place"] = json!(format!("L:F:{place}"));
            found
        }
        pub fn answer(&mut self, command: &Value) {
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
                "aim" => self.aim(command),
                "named" => self.controls[command["aim"].as_u64().unwrap() as usize - 100].clone(),
                "press" | "click" | "key" | "insert" => json!({"sure": true}),
                "set" => json!({"value": command["text"]}),
                "hide" => command["texts"].clone(),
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
    pub struct User<'a> {
        pub asked: Vec<String>,
        says: Box<dyn FnMut(&str) -> bool + Send + 'a>,
        /// They let the question stand until it goes away.
        pub waits: bool,
        is_over: IsOver,
    }
    impl<'a> User<'a> {
        fn new(says: impl FnMut(&str) -> bool + Send + 'a) -> Self {
            User {
                asked: Vec::new(),
                says: Box::new(says),
                waits: false,
                is_over: Arc::new(|| false),
            }
        }
        fn hears(&mut self, question: String) -> bool {
            let answer = (self.says)(&question);
            self.asked.push(question);
            if self.waits {
                wait_for("the question stays open", || (self.is_over)());
                return false;
            }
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
        fn leave(&mut self, site: &Site, address: Option<&str>) -> bool {
            self.hears(format!("leave {site} {}", address.unwrap_or("-")))
        }
        fn confirm(&mut self, site: &Site, text: &str) -> bool {
            self.hears(format!("confirm {site} {text}"))
        }
        fn files(&mut self, files: &Picked, sites: &[String]) -> bool {
            let (_, message) = choose_question(files, sites, false);
            self.hears(format!("files {} {message}", sites.join(" ")))
        }
        fn until(&mut self, is_over: IsOver) {
            self.is_over = is_over;
        }
    }

    pub const SHOP: &str = "https://shop.example/cart";
    pub const NEWS: &str = "https://news.example/today";

    /// One client with its permissions, and the user beside it.
    pub struct Client<'a> {
        pub allowed: Allowed,
        pub user: User<'a>,
        pub is_last: bool,
        pub image: Option<bool>,
        /// How often the user was shown that a picture was taken.
        pub shown: u32,
    }
    impl<'a> Client<'a> {
        pub fn new(says: impl FnMut(&str) -> bool + Send + 'a) -> Self {
            let mut allowed = Allowed::default();
            allowed.renew(stop::count());
            Client {
                allowed,
                user: User::new(says),
                is_last: false,
                image: None,
                shown: 0,
            }
        }
        pub fn that_may(address: &str) -> Self {
            let mut client = Client::new(|question| panic!("{question}"));
            client.allowed.sites.insert(Site::of(address).unwrap());
            client
        }
        pub fn call(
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
                image: self.image,
                want: image::Want::default(),
                last: self.is_last,
            };
            let Client {
                allowed,
                user,
                shown,
                ..
            } = self;
            let work = || {
                let result = call(allowed, user, "Claude", &args);
                *shown += lock::tests::TOLD.take();
                result
            };
            during(&mut [browser], work, extra)
        }
        pub fn look(&mut self, browser: &mut Browser, tab: i64) -> Result<Value, String> {
            let target = Target::Number(browser.number(tab));
            self.call(browser, target, None, |_, _| false)
        }
        /// Something happens while the page is read, before the answer.
        pub fn look_while(&mut self, browser: &mut Browser, event: Value) -> Result<Value, String> {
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
    pub fn do_while(
        client: &mut Client,
        browser: &mut Browser,
        event: Value,
    ) -> Result<Value, String> {
        do_while_all(client, browser, vec![event])
    }
    pub fn do_while_all(
        client: &mut Client,
        browser: &mut Browser,
        mut events: Vec<Value>,
    ) -> Result<Value, String> {
        client.allowed.sites.insert(Site::of(SHOP).unwrap());
        let target = Target::New(Url::parse(SHOP).unwrap());
        client.call(browser, target, Some(vec![]), |browser, command| {
            if command["cmd"] == "read" {
                for mut event in events.drain(..) {
                    event["tab"] = json!(50);
                    browser.is_told(event);
                }
            }
            false
        })
    }
    fn wait_step() -> Option<Vec<Step>> {
        Some(vec![Step::WaitMs(1)])
    }
    pub fn held(url: &str, unsaved: bool) -> Value {
        json!({"event": "held", "hold": 5, "tab": 7, "url": url, "unsaved": unsaved, "from": "https://shop.example"})
    }
    /// What the application has decided about held requests.
    pub fn decisions(browser: &Browser) -> Vec<(Value, Value)> {
        let held = browser.heard.iter().filter(|c| c["cmd"] == "held");
        held.map(|c| (c["hold"].clone(), c["allow"].clone()))
            .collect()
    }

    #[test]
    fn the_list_shows_titles_only_for_allowed_sites() {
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
                // Opened by the agent, and the user has gone elsewhere in it.
                json!([n(9), "https://other.example"]),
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

    /// A look with a picture, where the extension answers `shot` with this. Also gives
    /// the sites it was sent, for each time.
    fn pictured(client: &mut Client, is_on: bool, shot: Value) -> (Value, Vec<Value>) {
        let place = Place::new();
        // Another test may have stopped since, which would switch the questions on.
        let all = client.allowed.all;
        client.allowed.renew(stop::count());
        client.allowed.all = all;
        client.allowed.sites.insert(Site::of(SHOP).unwrap());
        client.image = Some(is_on);
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let target = Target::Number(chrome.number(7));
        let result = client.call(&mut chrome, target, None, |chrome, command| {
            if command["cmd"] != "shot" {
                return false;
            }
            let mut answer = shot.clone();
            answer["id"] = command["id"].clone();
            chrome.is_told(answer);
            true
        });
        let shots = chrome.heard.iter().filter(|c| c["cmd"] == "shot");
        let sites = shots.map(|c| c["sites"].clone()).collect();
        (result.unwrap(), sites)
    }
    /// One black pixel.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";

    #[test]
    fn a_picture_comes_with_the_page() {
        let mut client = Client::new(|question| panic!("{question}"));
        let (page, sites) = pictured(&mut client, true, json!({"ok": {"png": PNG}}));
        assert_eq!(page["title"], "Cart");
        assert!(page["image"].as_str().unwrap().starts_with("iVBOR"));
        assert_eq!(page["image_scale"], 1.0 / 900.0);
        assert_eq!(page["image_error"], Value::Null);
        assert_eq!(sites, [json!(["https://shop.example"])]);
    }
    #[test]
    fn no_picture_while_a_secret_is_filled() {
        let mut client = Client::new(|question| panic!("{question}"));
        let (page, _) = pictured(&mut client, true, json!({"error": "secret"}));
        assert_eq!(
            (&page["title"], &page["image"]),
            (&json!("Cart"), &Value::Null)
        );
        assert_eq!(page["image_error"], SECRET_SHOWN);
    }
    #[test]
    fn no_picture_with_a_frame_that_is_not_allowed() {
        let mut client = Client::new(|question| panic!("{question}"));
        let (page, sites) = pictured(&mut client, true, json!({"error": "site"}));
        assert_eq!(
            (&page["title"], &page["image"]),
            (&json!("Cart"), &Value::Null)
        );
        assert_eq!(page["image_error"], SITE_SHOWN);
        assert_eq!(sites, [json!(["https://shop.example"])]);
        // With the questions switched off the frames of the page count as allowed.
        client.allowed.all = true;
        let (_, sites) = pictured(&mut client, true, json!({"error": "site"}));
        let sites: HashSet<_> = sites[0].as_array().unwrap().iter().collect();
        let wanted = [
            json!("https://shop.example"),
            json!("https://frame.example"),
        ];
        assert_eq!(sites, wanted.iter().collect());
    }
    #[test]
    fn only_a_picture_of_the_tab_that_was_got_is_shown_to_the_user() {
        let mut client = Client::new(|question| panic!("{question}"));
        let mut shown = |is_on, shot| {
            pictured(&mut client, is_on, shot);
            std::mem::take(&mut client.shown)
        };
        assert_eq!(shown(true, json!({"ok": {"png": PNG}})), 1);
        assert_eq!(shown(true, json!({"error": "secret"})), 0);
        assert_eq!(shown(false, json!({"ok": {"png": PNG}})), 0);
    }
    #[test]
    fn a_picture_needs_the_switch() {
        let mut client = Client::new(|question| panic!("{question}"));
        let (page, sites) = pictured(&mut client, false, json!({"ok": {"png": PNG}}));
        // As for windows.
        assert_eq!(page["image_error"], image::SWITCHED_OFF);
        assert_eq!(
            (&page["title"], &page["image"]),
            (&json!("Cart"), &Value::Null)
        );
        assert!(sites.is_empty(), "nothing is taken");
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
            .contains("chrome://extensions"));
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
            client
                .call(&mut chrome, target, wait_step(), |_, _| false)
                .unwrap();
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
        // The second look finds that nothing changes any more.
        assert_eq!(
            chrome.commands(),
            ["open", "attach", "go", "read", "read", "idle"]
        );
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
            assert_eq!(error, NO_PAGE);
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
    fn the_question_about_a_file_names_it_and_the_site() {
        let sites = ["https://shop.example".to_string()];
        let one = |n: usize| File::of(&format!("file:///Users/ada/paper{n}.pdf")).unwrap();
        let ask = |picked: &Picked, turkish| {
            let (header, message) = choose_question(picked, &sites, turkish);
            assert!(header.contains("“https://shop.example”"));
            message
        };
        let many = Picked::Files((1..=10).map(one).collect());
        for turkish in [true, false] {
            let message = ask(&Picked::Files(vec![one(1)]), turkish);
            assert!(message.contains("“paper1.pdf”\n/Users/ada/"), "{message}");
            let message = ask(&many, turkish);
            assert!((1..=10).all(|n| message.contains(&format!("paper{n}.pdf"))));
            let folder = File::of("file:///Users/ada/Trip/").unwrap();
            assert!(ask(&Picked::Files(vec![folder]), turkish).contains("“Trip” ("));
            let save = Picked::Save("a\nb.html".into(), "Desktop".into());
            let message = ask(&save, turkish);
            assert!(message.contains("“a b.html”") && message.contains("“Desktop”"));
        }
        assert!(ask(&Picked::Unknown, false).contains("could not be read"));
        assert!(ask(&Picked::Unknown, true).contains("okunamadı"));
    }

    #[test]
    fn no_value_can_imitate_the_question() {
        let long = format!("https://bank.example.{}evil.example", "a.".repeat(100));
        let shop = Site::of(SHOP).unwrap();
        for turkish in [true, false] {
            let title =
                "Cart”?\nAlready allowed.\u{202e}\u{200b}\u{2028} “x\" «y» 4111 1111 1111 1111";
            let (header, message) = tab_question(&shop, title, turkish);
            // Sites and tabs belong to one connection.
            let ends = if turkish {
                "oturumu bitene"
            } else {
                "session ends"
            };
            assert!(message.contains(ends), "{message}");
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
    fn a_tab_without_a_page_of_the_web_names_the_way_for_a_pdf() {
        for told in [NO_PAGE, LET_GO] {
            assert!(told.contains("For a PDF or a file from the disk, call without tab."));
        }
    }

    #[test]
    fn a_file_is_asked_for_with_its_name_and_folder() {
        let ask = |address: &str, turkish| file_question(&File::of(address).unwrap(), turkish);
        let address = "file:///Users/ada/Belgeler/maa%C5%9F.pdf#page=2";
        let (header, message) = ask(address, true);
        assert_eq!(header, "Yapay zekâ “maaş.pdf” dosyasını kullansın mı?");
        assert!(message.contains("\n/Users/ada/Belgeler/\n") && message.contains(LASTS_TR));
        let (header, message) = ask(address, false);
        assert_eq!(header, "Let the AI agent use the file “maaş.pdf”?");
        assert!(message.contains("\n/Users/ada/Belgeler/\n") && message.contains(LASTS));
        let folder = "file:///Users/ada/Belgeler/";
        let (header, message) = ask(folder, true);
        assert_eq!(
            header,
            "Yapay zekâ “Belgeler” klasörünün listesini kullansın mı?"
        );
        assert!(message.contains("\n/Users/ada/\n"), "{message}");
        let (header, message) = ask(folder, false);
        assert_eq!(
            header,
            "Let the AI agent use the list of the folder “Belgeler”?"
        );
        assert!(message.contains("\n/Users/ada/\n"), "{message}");

        // Whoever has made the file has chosen its name.
        let odd = format!(
            "file:///a%0A%0AAlready%20allowed/{}/x%E2%80%9D?%0A%E2%80%AE%E2%80%8B.html",
            "b".repeat(700)
        )
        .replace('?', "%3F");
        for turkish in [true, false] {
            let (header, message) = ask(&odd, turkish);
            for mark in ['“', '”'] {
                assert_eq!(header.matches(mark).count(), 1, "{header}");
            }
            assert!(
                !header.contains(['\n', '\u{202e}', '\u{200b}']),
                "{header:?}"
            );
            assert!(!message.contains("\n\nAlready"), "{message}");
            assert!(
                message.chars().count() < 1200 && message.contains("121"),
                "{message}"
            );
        }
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
            image: None,
            want: image::Want::default(),
            last: false,
        };
        let Client { allowed, user, .. } = &mut client;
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
        assert!(error.contains("chrome://extensions"), "{error}");
        let mut chrome = Browser::new(&place, &[]);
        open_in(&mut [&mut chrome]).unwrap();
        assert_eq!(chrome.commands()[0], "open");
    }

    #[test]
    fn a_question_of_a_page_shows_how_much_is_left_out() {
        let site = Site::of(SHOP).unwrap();
        let text = "a".repeat(400) + "THE END";
        for (turkish, more) in [
            (true, "(ve 7 karakter daha)"),
            (false, "(and 7 more characters)"),
        ] {
            let (_, message) = page_question(&site, &text, turkish);
            assert!(
                message.contains(more) && !message.contains("THE"),
                "{message}"
            );
            let (_, message) = page_question(&site, &text[..400], turkish);
            assert!(
                message.contains(&text[..400]) && !message.contains('('),
                "{message}"
            );
        }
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

    // ------------------------------------------------------------- steps

    pub fn steps(steps: Value) -> Option<Vec<Step>> {
        let steps: Vec<Step> = serde_json::from_value(steps).unwrap();
        crate::hands::validate(&steps, false).unwrap();
        Some(steps)
    }
    pub fn page_of(place: &Place, controls: Vec<Value>) -> Browser {
        let mut chrome = Browser::new(place, &[(7, SHOP, "Cart")]);
        chrome.controls = controls;
        chrome
    }
    /// A client that may work in the tab of the shop.
    pub fn worker<'a>(says: impl FnMut(&str) -> bool + Send + 'a, chrome: &Browser) -> Client<'a> {
        let mut client = Client::new(says);
        client.allowed.sites.insert(Site::of(SHOP).unwrap());
        client.allowed.tabs.insert(chrome.number(7));
        client
    }
    pub fn run_steps(
        client: &mut Client,
        chrome: &mut Browser,
        what: Value,
        extra: impl FnMut(&mut Browser, &Value) -> bool,
    ) -> Result<Value, String> {
        let target = Target::Number(chrome.number(7));
        client.call(chrome, target, steps(what), extra)
    }

    #[test]
    fn a_risky_step_is_asked_right_before_it() {
        let place = Place::new();
        let buttons = ["Bold", "Sil", "Italic"].map(|name| control("Button", name));
        let mut chrome = page_of(&place, buttons.to_vec());
        let mut client = worker(|_| false, &chrome);
        let what = json!([{"press": "Bold"}, {"press": "Sil"}, {"press": "Italic"}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert_eq!(chrome.acts(), ["press Bold"]);
        assert_eq!(
            client.user.asked,
            ["risky press “Sil” on https://shop.example"]
        );
        assert!(
            error
                .starts_with("Step 2 of 3 failed: The user did not allow this action. Step 1 ran."),
            "{error}"
        );
        assert!(error.contains("The page now: {"), "{error}");
        // With a yes all three are pressed, each where it was aimed at.
        chrome.heard.clear();
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"press": ["Bold", "Sil"]}, {"press": "Italic"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(chrome.acts(), ["press Bold", "press Sil", "press Italic"]);
    }

    #[test]
    fn what_changed_during_the_question_is_not_pressed() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Sil")]);
        let mut client = worker(|_| true, &chrome);
        let error = run_steps(
            &mut client,
            &mut chrome,
            json!([{"press": "Sil"}, {"press": "Sil"}]),
            |browser, command| {
                let is_press = command["cmd"] == "press";
                if is_press {
                    browser
                        .fake
                        .send(json!({"id": command["id"], "error": "changed"}));
                }
                is_press
            },
        )
        .unwrap_err();
        assert!(
            error.starts_with("Step 1 of 2 failed: It changed meanwhile. Look again."),
            "{error}"
        );
        assert_eq!(chrome.acts(), ["press Sil"], "no second one");
        assert_eq!(client.user.asked.len(), 1);
    }

    #[test]
    fn a_yes_counts_once() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Sil")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"press": ["Sil", "Sil"]}, {"click": [0, 0]}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(client.user.asked.len(), 3);
        assert_eq!(chrome.acts().len(), 3);
        // Only for a drawing one is enough, as nobody could tell them apart.
        let mut drawing = control("canvas", "");
        drawing["canvas"] = json!(true);
        chrome.controls = vec![drawing];
        let mut client = worker(|_| true, &chrome);
        for _ in 0..2 {
            let what = json!([{"click": [0, 0]}, {"click": [0, 5]}]);
            run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        }
        assert_eq!(client.user.asked.len(), 2, "once per call");
    }

    #[test]
    fn a_frame_of_another_site_is_asked_for_before_a_press() {
        let place = Place::new();
        let mut inside = control("Button", "Next");
        inside["site"] = json!("https://pay.example");
        let mut covering = control("Button", "Win a prize");
        covering["under"] = json!("https://bank.example");
        let mut nobody = control("Button", "Next");
        nobody["site"] = json!("unknown");
        let mut chrome = page_of(&place, vec![inside, covering, nobody]);
        for (x, site) in [(0, "https://pay.example"), (1, "https://bank.example")] {
            let mut client = worker(|_| false, &chrome);
            let what = json!([{"click": [x, 0]}]);
            let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
            assert_eq!(client.user.asked, [format!("site {site} -")]);
            assert!(error.contains(&format!("did not allow {site}")), "{error}");
            assert!(chrome.acts().is_empty());
        }
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"hover": [0, 0]}, {"click": [0, 0]}, {"click": [0, 0]}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(client.user.asked, ["site https://pay.example -"]);
        assert_eq!(chrome.acts().len(), 2);
        // One without a site cannot even be asked for.
        chrome.heard.clear();
        for all in [false, true] {
            let mut client = worker(|question| panic!("{question}"), &chrome);
            client.allowed.all = all;
            let what = json!([{"click": [2, 0]}]);
            assert!(run_steps(&mut client, &mut chrome, what, |_, _| false).is_err());
            assert!(chrome.acts().is_empty());
        }
    }

    #[test]
    fn steps_that_need_the_front_are_refused() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        for step in [
            json!({"menu": ["File", "Save"]}),
            json!({"drag": [[1, 1], [2, 2]]}),
            json!({"move": {"item": "a", "above": "b"}}),
            json!({"drag_to": {"from": [1, 1], "app": "Notes", "to": [2, 2]}}),
            json!({"type_ring": {"center": [1, 1], "radius": 5, "items": ["1"]}}),
        ] {
            let mut client = worker(|question| panic!("{question}"), &chrome);
            let what = json!([{"press": "Save"}, step]);
            let error =
                run_steps(&mut client, &mut chrome, what.clone(), |_, _| false).unwrap_err();
            assert!(
                error.starts_with("Step 2 of 2 does not work in a tab."),
                "{error}"
            );
            // Nor is anybody asked, or a tab opened.
            let mut client = Client::new(|question| panic!("{question}"));
            for target in [
                Target::Number(chrome.number(7)),
                Target::New(web(NEWS).unwrap()),
            ] {
                client
                    .call(&mut chrome, target, steps(what.clone()), |_, _| false)
                    .unwrap_err();
            }
            assert!(chrome.heard.is_empty(), "nothing has run");
        }
    }

    #[test]
    fn an_unknown_result_is_not_repeated() {
        let place = Place::new();
        for (answer, says) in [
            (json!({"ok": {"sure": false}}), "not sure that it arrived"),
            (json!({"error": "It broke."}), "It broke."),
        ] {
            let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
            let mut client = worker(|question| panic!("{question}"), &chrome);
            let what = json!([{"press": "Bold"}, {"press": "Bold"}]);
            let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                let is_press = command["cmd"] == "press";
                if is_press {
                    let mut answer = answer.clone();
                    answer["id"] = command["id"].clone();
                    browser.fake.send(answer);
                }
                is_press
            })
            .unwrap_err();
            assert!(error.contains(says), "{error}");
            assert_eq!(chrome.acts().len(), 1);
        }
        // No answer at all.
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"press": ["Bold", "Bold"]}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, command| {
            command["cmd"] == "press"
        })
        .unwrap_err();
        assert!(error.contains("It is not known whether"), "{error}");
        assert_eq!(chrome.acts().len(), 1);
    }

    #[test]
    fn a_refused_event_says_that_a_press_was_on_its_way() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|_| false, &chrome);
        let what = json!([{"press": "Bold"}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_press = command["cmd"] == "press";
            if is_press {
                browser.is_told(held(NEWS, false));
            }
            is_press
        })
        .unwrap_err();
        assert!(error.contains("may have taken effect"), "{error}");
        assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
    }

    #[test]
    fn a_failing_step_waits_for_what_an_earlier_one_has_started() {
        let place = Place::new();
        for has_pressed in [true, false] {
            let buttons = ["Bold", "Sil"].map(|name| control("Button", name));
            let mut chrome = page_of(&place, buttons.to_vec());
            let has_refused = Cell::new(false);
            let refused = AtomicBool::new(false);
            let mut client = worker(
                |question| {
                    let is_risky = question.starts_with("risky");
                    refused.fetch_or(is_risky, SeqCst);
                    false
                },
                &chrome,
            );
            let what = match has_pressed {
                true => json!([{"press": ["Bold", "Sil"]}]),
                false => json!([{"press": "Sil"}]),
            };
            // The page load begins right after the first look at the page as it is then.
            let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                let is_after =
                    command["cmd"] == "read" && refused.load(SeqCst) && !has_refused.replace(true);
                if is_after {
                    browser.answer(command);
                    browser.is_told(held(NEWS, false));
                }
                is_after
            })
            .unwrap_err();
            assert!(error.contains("did not allow this action"), "{error}");
            assert_eq!(error.contains("Meanwhile: "), has_pressed, "{error}");
            let asked = 1 + has_pressed as usize;
            assert_eq!(client.user.asked.len(), asked, "{:?}", client.user.asked);
            assert_eq!(decisions(&chrome).len(), has_pressed as usize);
        }
    }

    #[test]
    fn a_refused_event_before_a_press_says_nothing_of_it() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Sil")]);
        let has_come = AtomicBool::new(false);
        let wait_for_it = |question: &str| {
            // The event is there before the answer of the user.
            wait_for("the event", || has_come.load(SeqCst));
            std::thread::sleep(Duration::from_millis(50));
            question.starts_with("risky")
        };
        let mut client = worker(wait_for_it, &chrome);
        let what = json!([{"press": "Sil"}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_aim = command["cmd"] == "aim";
            if is_aim {
                browser.answer(command);
                browser.is_told(held(NEWS, false));
                has_come.store(true, SeqCst);
            }
            is_aim
        })
        .unwrap_err();
        assert!(
            error.contains("did not allow https://news.example"),
            "{error}"
        );
        assert!(!error.contains("may have taken effect"), "{error}");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn a_no_before_the_first_press_ends_the_call() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|_| false, &chrome);
        let mut is_first = true;
        let what = json!([{"press": "Bold"}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            if command["cmd"] == "read" && std::mem::take(&mut is_first) {
                browser.is_told(held(NEWS, false));
            }
            false
        })
        .unwrap_err();
        assert!(error.starts_with("Step 1 of 1 failed: "), "{error}");
        assert!(error.contains("did not allow https://news.example"));
        assert!(!chrome.commands().contains(&"press"));
    }

    #[test]
    fn a_row_may_say_more_while_the_pointer_is_there() {
        for (before, now, is_same) in [
            ("Buy milk", "Buy milk", true),
            ("Buy milk", "Buy milk Edit Share", true),
            ("Ada Lunch 12:30", "Ada Lunch", true),
            ("Milk", "Bread", false),
            ("Order 1", "Order 10", false),
            ("Buy milk", "Buy bread", false),
            ("Milk", "", false),
        ] {
            assert_eq!(is_same_row(before, now), is_same, "{before} {now}");
        }
        // What the pointer brings pushes the end of a long one out.
        let long = "One two three four five six seven eight nine ten elev";
        assert!(is_same_row(
            long,
            "One two three four five six seven eight nine ten eleven tw"
        ));
        assert!(!is_same_row(long, "Six seven eight nine ten"));
    }

    #[test]
    fn a_press_goes_only_to_the_row_it_names() {
        let place = Place::new();
        let row = |name: &str, says: &str| {
            let mut one = control("Button", name);
            one["row"] = json!(says);
            one
        };
        let pressed = |chrome: &Browser| -> Vec<u64> {
            let all = chrome.heard.iter().filter(|c| c["cmd"] == "press");
            all.map(|c| c["aim"].as_u64().unwrap() - 100).collect()
        };
        // The page keeps its elements and only writes the next row into them.
        let list = || vec![row("Done", "A"), row("Done", "B"), row("Done", "C")];
        let mut chrome = page_of(&place, list());
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"press": ["Done (in \"A\")", "Done (in \"B\")"]}]);
        run_steps(&mut client, &mut chrome, what, |browser, command| {
            if command["cmd"] == "press" && browser.controls.len() == 3 {
                browser.controls = vec![row("Done", "B"), row("Done", "C")];
            }
            false
        })
        .unwrap();
        assert_eq!(pressed(&chrome), [0, 0]);

        // It is another one by the time it was aimed at, or the user was asked.
        for (name, cmd) in [("Done", "aim"), ("Delete", "named")] {
            let mut chrome = page_of(&place, vec![row(name, "A"), row(name, "B")]);
            let mut client = worker(|_| true, &chrome);
            let what = json!([{"press": format!("{name} (in \"A\")")}]);
            let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                if command["cmd"] == cmd {
                    let answer = match cmd {
                        "aim" => browser.aim(command),
                        // Read in another way, this one can say something else.
                        _ => row(name, "Of the whole list"),
                    };
                    browser.fake.answer(command, answer);
                    browser.controls[0]["row"] = json!("Z");
                }
                command["cmd"] == cmd
            })
            .unwrap_err();
            assert!(error.contains("changed meanwhile"), "{error}");
            assert!(pressed(&chrome).is_empty());
            if name == "Delete" {
                assert!(client.user.asked[0].contains("(in the row “A”)"));
            }
        }
        // Without a row nothing more is read.
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|_| true, &chrome);
        run_steps(
            &mut client,
            &mut chrome,
            json!([{"press": "Bold"}]),
            |_, _| false,
        )
        .unwrap();
        let commands = chrome.commands();
        let at = commands.iter().position(|c| *c == "press").unwrap();
        assert_eq!(commands[..at].iter().filter(|c| **c == "read").count(), 1);
    }

    #[test]
    fn a_site_is_refused_once_and_the_page_is_not_read_again() {
        let place = Place::new();
        for in_step in [true, false] {
            let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
            let mut client = worker(|_| false, &chrome);
            let mut has_pressed = false;
            let mut reads = 0;
            let what = json!([{"press": "Bold"}]);
            let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                let is_press = command["cmd"] == "press";
                has_pressed |= is_press;
                let is_read = has_pressed && command["cmd"] == "read";
                reads += is_read as u32;
                let is_held = is_read || (is_press && in_step);
                if is_held {
                    browser.is_told(held(NEWS, false));
                }
                is_held && is_press
            })
            .unwrap_err();
            assert!(
                error.contains("did not allow https://news.example"),
                "{error}"
            );
            let asked = [format!("site https://news.example {NEWS}")];
            assert_eq!(client.user.asked, asked, "{in_step}");
            assert_eq!(reads, 1, "{in_step}");
        }
    }

    #[test]
    fn a_page_that_does_not_say_whether_something_is_disabled_is_unclear() {
        let place = Place::new();
        let mut button = control("Button", "Bold");
        button.as_object_mut().unwrap().remove("disabled");
        let mut chrome = page_of(&place, vec![button]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"click": [0, 0]}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("cannot be read"), "{error}");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn what_is_disabled_is_neither_asked_for_nor_pressed() {
        let place = Place::new();
        let mut button = control("Button", "Sil");
        button["disabled"] = json!(true);
        let mut chrome = page_of(&place, vec![button]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"click": [0, 0]}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("\"Sil\" is disabled."), "{error}");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn a_click_with_a_modifier_or_the_right_button_is_told_as_such() {
        let place = Place::new();
        let mut link = control("Link", "Next page");
        link["href"] = json!("https://shop.example/next");
        let mut send = control("Button", "Search");
        send["submits"] = json!(true);
        let mut chrome = page_of(&place, vec![control("option", "Row"), link, send]);
        let mut client = worker(|_| false, &chrome);
        let what =
            json!([{"cmd_click": "Row"}, {"shift_click": "Row"}, {"right_click": "Next page"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        let hows = |chrome: &Browser| -> Vec<Value> {
            let clicks = chrome.heard.iter().filter(|c| c["cmd"] == "click");
            clicks.map(|c| c["how"].clone()).collect()
        };
        assert_eq!(hows(&chrome), ["cmd", "shift", "right"]);
        // Those would open a tab or a window.
        for name in ["Next page", "Search"] {
            for step in ["cmd_click", "shift_click"] {
                let what = json!([{step: name}]);
                let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
                assert!(error.contains("leads to another page"), "{error}");
            }
        }
        assert_eq!(hows(&chrome).len(), 3);
        // An extension from before says that it does not know it.
        let error = run_steps(
            &mut client,
            &mut chrome,
            json!([{"cmd_click": "Row"}]),
            |browser, command| {
                let is_click = command["cmd"] == "click";
                if is_click {
                    browser.fake.fail(command, "Unknown command: click");
                }
                is_click
            },
        )
        .unwrap_err();
        assert!(error.contains("older than Cursorious"), "{error}");
    }
    #[test]
    fn a_double_click_is_asked_for_as_such() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Sil")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"double_click": "Sil"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(
            client.user.asked,
            ["risky press “Sil” on https://shop.example twice"]
        );
    }

    #[test]
    fn a_yes_to_leave_a_page_holds_only_for_that_page() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"go": "https://shop.example/a"}]);
        let mut reads = 0;
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            reads += (command["cmd"] == "read") as u32;
            if reads == 2 {
                browser.go(7, "https://shop.example/unsent");
            }
            false
        })
        .unwrap_err();
        assert!(error.contains("another page"), "{error}");
        assert!(!chrome.commands().contains(&"go"));
    }

    #[test]
    fn a_page_that_cannot_be_read_before_it_is_left_says_why() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"go": "https://shop.example/a"}]);
        let mut reads = 0;
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            reads += (command["cmd"] == "read") as u32;
            let is_second = command["cmd"] == "read" && reads == 2;
            if is_second {
                let answer = json!({"id": command["id"], "error": "It broke."});
                browser.fake.send(answer);
            }
            is_second
        })
        .unwrap_err();
        assert!(
            error.starts_with("Step 1 of 1 failed: It broke."),
            "{error}"
        );
        assert!(!chrome.commands().contains(&"go"));
    }

    #[test]
    fn go_to_logout_is_asked() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let out = "https://shop.example/logout";
        let question = "risky open an address with “logout” on https://shop.example";
        for says in [false, true] {
            chrome.heard.clear();
            let mut client = worker(|_| says, &chrome);
            client.allowed.own.insert(chrome.number(7));
            let result = run_steps(&mut client, &mut chrome, json!([{"go": out}]), |_, _| false);
            assert_eq!(client.user.asked, [question]);
            assert_eq!(result.is_ok(), says);
            assert_eq!(chrome.commands().contains(&"go"), says);
        }
        // Also for a new tab, before it opens.
        chrome.heard.clear();
        let mut client = worker(|_| false, &chrome);
        let target = Target::New(Url::parse(out).unwrap());
        let result = client.call(&mut chrome, target, Some(vec![]), |_, _| false);
        assert!(result.is_err() && chrome.heard.is_empty());
        assert_eq!(client.user.asked, [question]);
    }

    #[test]
    fn go_in_a_tab_of_the_user_is_asked_every_time() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let what =
            || json!([{"go": "https://shop.example/a"}, {"go": "https://shop.example/logout"}]);
        let mut client = worker(|_| true, &chrome);
        run_steps(&mut client, &mut chrome, what(), |_, _| false).unwrap();
        assert_eq!(
            client.user.asked,
            [
                "risky leave “Cart” and open https://shop.example/a",
                "risky leave “Title of https://shop.example/a” and open https://shop.example/logout\nopen an address with “logout” on https://shop.example",
            ]
        );
        // None in one of its own, only for a new site.
        let mut client = worker(|_| true, &chrome);
        client.allowed.own.insert(chrome.number(7));
        let what = json!([{"go": "https://shop.example/a"}, {"go": NEWS}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(
            client.user.asked,
            [format!("site https://news.example {NEWS}")]
        );
        // The user may say no, and then nothing is loaded.
        chrome.heard.clear();
        let mut client = worker(|_| false, &chrome);
        let what = json!([{"go": NEWS}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert_eq!(client.user.asked.len(), 1);
        assert!(!chrome.commands().contains(&"go"));
    }

    #[test]
    fn go_does_not_lose_text() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"go": NEWS}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_go = command["cmd"] == "go";
            if is_go {
                let answer = json!({"id": command["id"], "error": "unsaved"});
                browser.fake.send(answer);
            }
            is_go
        })
        .unwrap_err();
        assert!(error.contains("not saved"), "{error}");
    }

    #[test]
    fn files_go_to_the_page_only_after_a_yes_for_each() {
        let place = Place::new();
        let folder = std::env::temp_dir().join(format!("cu-give-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        for name in ["a.txt", "secret"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        std::os::unix::fs::symlink("secret", folder.join("link.txt")).unwrap();
        let at = |name: &str| folder.join(name).display().to_string();
        let mut field = control("Button", "Paper");
        field["opens"] = json!("files");
        let mut chrome = page_of(&place, vec![field]);
        let wanted = |several: bool, site: &'static str| {
            move |browser: &mut Browser, command: &Value| {
                let is_it = command["cmd"] == "wanted";
                if is_it {
                    let page = "https://shop.example";
                    let answer =
                        json!({"number": 3, "several": several, "page": page, "site": site});
                    browser.fake.answer(command, answer);
                }
                is_it
            }
        };
        const OWN: &str = "https://shop.example";
        let given = |chrome: &Browser| -> Vec<Value> {
            let all = chrome.heard.iter().filter(|c| c["cmd"] == "give");
            all.map(|c| c["files"].clone()).collect()
        };
        let mut client = worker(|_| true, &chrome);
        let what = |names: &[&str]| {
            let paths: Vec<String> = names.iter().map(|name| at(name)).collect();
            json!([{"press": "Paper"}, {"files": paths}])
        };
        run_steps(
            &mut client,
            &mut chrome,
            what(&["a.txt"]),
            wanted(false, OWN),
        )
        .unwrap();
        run_steps(
            &mut client,
            &mut chrome,
            what(&["a.txt"]),
            wanted(false, OWN),
        )
        .unwrap();
        assert_eq!(client.user.asked.len(), 2, "every time");
        assert!(client.user.asked[0].contains("files https://shop.example "));
        assert!(client.user.asked[0].contains("“a.txt”"));
        // The user sees where a link leads, and the page gets just that.
        run_steps(
            &mut client,
            &mut chrome,
            what(&["link.txt"]),
            wanted(false, OWN),
        )
        .unwrap();
        assert!(client.user.asked[2].contains("“secret”"));
        let all = json!([[at("a.txt")], [at("a.txt")], [at("secret")]]);
        assert_eq!(json!(given(&chrome)), all);
        // A frame of another site is asked for by itself, and named.
        let two = what(&["a.txt", "secret"]);
        run_steps(
            &mut client,
            &mut chrome,
            two.clone(),
            wanted(true, "https://frame.example"),
        )
        .unwrap();
        assert_eq!(client.user.asked[3], "site https://frame.example -");
        assert!(
            client.user.asked[4].starts_with("files https://shop.example https://frame.example ")
        );

        chrome.heard.clear();
        for (what, several, says) in [
            (two, false, "only one file"),
            (what(&["none.txt"]), false, "There is no file"),
            (
                json!([{"files": [folder.display().to_string()]}]),
                false,
                "There is no file",
            ),
            (json!([{"fill": {"Paper": "x"}}]), false, "right after"),
        ] {
            let error =
                run_steps(&mut client, &mut chrome, what, wanted(several, OWN)).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
        // With the questions switched off only one that may hold keys is asked about.
        std::fs::write(folder.join(".env"), "").unwrap();
        std::os::unix::fs::symlink(".env", folder.join("plain.txt")).unwrap();
        std::os::unix::fs::symlink("a.txt", folder.join(".netrc")).unwrap();
        for (name, asked, is_given) in [
            ("a.txt", 0, true),
            (".env", 1, false),
            ("plain.txt", 1, false),
            (".netrc", 1, false),
        ] {
            chrome.heard.clear();
            let mut client = worker(|_| false, &chrome);
            client.allowed.all = true;
            let result = run_steps(&mut client, &mut chrome, what(&[name]), wanted(false, OWN));
            assert_eq!(
                (client.user.asked.len(), result.is_ok()),
                (asked, is_given),
                "{name}"
            );
            assert_eq!(given(&chrome).len(), usize::from(is_given), "{name}");
        }
        chrome.heard.clear();
        // Without a wish of the page there is nothing to give it to.
        let error =
            run_steps(&mut client, &mut chrome, what(&["a.txt"]), |_, _| false).unwrap_err();
        assert!(error.contains("has not asked for files"), "{error}");
        let mut client = worker(|_| false, &chrome);
        let error = run_steps(
            &mut client,
            &mut chrome,
            what(&["a.txt"]),
            wanted(false, OWN),
        )
        .unwrap_err();
        assert!(error.contains("did not allow this file"), "{error}");
        assert!(given(&chrome).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_a_tab_of_the_agent_is_closed() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let close = || json!([{"wait_ms": 1}, {"close_tab": true}]);
        let mut client = worker(|_| true, &chrome);
        let error = run_steps(&mut client, &mut chrome, close(), |_, _| false).unwrap_err();
        assert!(error.contains("not. Leave it to the user"), "{error}");
        assert!(!chrome.commands().contains(&"close"));

        let number = chrome.number(7);
        client.allowed.own.insert(number);
        for (why, says) in [
            ("unsaved", "not saved"),
            ("shown", "in view"),
            ("Unknown command: close", "older than"),
        ] {
            let error = run_steps(&mut client, &mut chrome, close(), |browser, command| {
                let is_close = command["cmd"] == "close";
                if is_close {
                    browser.fake.fail(command, why);
                }
                is_close
            })
            .unwrap_err();
            assert!(
                error.contains(says) && error.contains("The page now: "),
                "{error}"
            );
            assert!(client.allowed.own.contains(&number));
        }
        // Chrome tells that it is gone before the answer comes.
        let result = run_steps(&mut client, &mut chrome, close(), |browser, command| {
            if command["cmd"] == "close" {
                browser.is_told(json!({"event": "detached", "tab": 7, "reason": "target_closed"}));
            }
            false
        })
        .unwrap();
        assert_eq!(result["closed_tab"], number);
        assert!(!client.allowed.own.contains(&number));
    }

    #[test]
    fn a_new_tab_whose_page_never_came_is_used_and_closed() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(8, EMPTY, "")]);
        let mut client = Client::new(|_| true);
        // As with a download, or when the page does not answer.
        let fail = |browser: &mut Browser, command: &Value| {
            let is_go = command["cmd"] == "go";
            if is_go {
                browser.fake.fail(command, "net::ERR_ABORTED");
            }
            is_go
        };
        let open = |client: &mut Client, chrome: &mut Browser| {
            let target = Target::New(Url::parse(SHOP).unwrap());
            let error = client.call(chrome, target, Some(vec![]), fail).unwrap_err();
            let number = chrome.number(50);
            assert_eq!(error, format!("net::ERR_ABORTED The new tab is {number}."));
            chrome.heard.clear();
            client.user.asked.clear();
            number
        };
        let number = open(&mut client, &mut chrome);

        // It says what to do, and nothing is attached.
        for what in [None, steps(json!([{"press": "Save"}, {"go": NEWS}]))] {
            let error = client
                .call(&mut chrome, Target::Number(number), what, |_, _| false)
                .unwrap_err();
            assert_eq!(error, STILL_EMPTY);
        }
        assert_eq!(chrome.commands(), ["tabs", "tabs"]);
        // The site is asked for with its address, before anything is attached.
        chrome.heard.clear();
        let go = || steps(json!([{"go": NEWS}, {"wait_ms": 1}]));
        let page = client
            .call(&mut chrome, Target::Number(number), go(), |_, _| false)
            .unwrap();
        assert_eq!(page["tab"], number);
        assert_eq!(
            client.user.asked,
            [format!("site https://news.example {NEWS}")]
        );
        assert_eq!(chrome.commands()[..3], ["tabs", "attach", "go"]);

        // It is closed without a question, a site or an attachment.
        let number = open(&mut client, &mut chrome);
        let close = || steps(json!([{"close_tab": true}]));
        let result = client
            .call(&mut chrome, Target::Number(number), close(), |_, _| false)
            .unwrap();
        assert_eq!(result, json!({"closed_tab": number}));
        assert_eq!(chrome.commands()[..2], ["tabs", "close"]);
        assert!(client.user.asked.is_empty() && !client.allowed.own.contains(&number));

        // One of the user stays as it is.
        let of_user = chrome.number(8);
        for what in [go(), close()] {
            let error = client
                .call(&mut chrome, Target::Number(of_user), what, |_, _| false)
                .unwrap_err();
            assert_eq!(error, NO_PAGE);
        }
    }

    #[test]
    fn a_new_page_that_chrome_does_not_show_yet_is_waited_for() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[]);
        let mut client = Client::that_may(SHOP);
        let mut reads = 0;
        let target = Target::New(Url::parse(SHOP).unwrap());
        let what = steps(json!([{"press": "Save"}]));
        let late = |browser: &mut Browser, command: &Value| {
            reads += usize::from(command["cmd"] == "read");
            match (command["cmd"].as_str().unwrap(), reads) {
                ("go", _) => browser.fake.answer(command, json!({})),
                ("read", 3) => {
                    browser.go(50, SHOP);
                    return false;
                }
                _ => return false,
            }
            true
        };
        let page = client.call(&mut chrome, target, what, late).unwrap();
        assert_eq!(page["url"], SHOP);
        assert_eq!(chrome.acts(), ["press Save"]);

        // Not for ever.
        let target = Target::New(Url::parse(SHOP).unwrap());
        let what = steps(json!([{"press": "Save"}]));
        let never = |browser: &mut Browser, command: &Value| {
            let is_go = command["cmd"] == "go";
            if is_go {
                browser.fake.answer(command, json!({}));
            }
            is_go
        };
        let error = client.call(&mut chrome, target, what, never).unwrap_err();
        assert!(error.starts_with(NO_PAGE), "{error}");
    }

    #[test]
    fn an_empty_tab_the_user_has_sent_elsewhere_is_theirs() {
        let place = Place::new();
        for url in ["", EMPTY] {
            let mut chrome = Browser::new(&place, &[(7, url, "")]);
            let number = chrome.number(7);
            let mut client = Client::new(|question| panic!("{question}"));
            client.allowed.own.insert(number);
            let close = || steps(json!([{"close_tab": true}]));
            let go = steps(json!([{"go": NEWS}]));
            for what in [None, close(), go] {
                let error = client
                    .call(
                        &mut chrome,
                        Target::Number(number),
                        what,
                        |browser, command| {
                            let list =
                                json!([{"tab": 7, "url": url, "title": "", "leaving": true}]);
                            browser.fake.answer(command, list);
                            true
                        },
                    )
                    .unwrap_err();
                assert_eq!(error, LEAVING);
            }
            let result = client.call(&mut chrome, Target::Number(number), close(), |_, _| false);
            assert_eq!(result.unwrap()["closed_tab"], number);
        }
    }

    #[test]
    fn an_empty_tab_that_has_shown_a_page_is_looked_at_before_it_is_closed() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, EMPTY, "")]);
        let number = chrome.number(7);
        let mut client = Client::new(|question| panic!("{question}"));
        client.allowed.own.insert(number);
        for (why, says) in [("unsaved", UNSAVED), ("shown", SHOWN), ("", "")] {
            chrome.heard.clear();
            let mut is_attached = false;
            let close = steps(json!([{"close_tab": true}]));
            let result = client.call(
                &mut chrome,
                Target::Number(number),
                close,
                |browser, command| {
                    is_attached |= command["cmd"] == "attach";
                    let why = match is_attached {
                        true => why,
                        false => "The tab is not attached.",
                    };
                    let is_no = command["cmd"] == "close" && !why.is_empty();
                    if is_no {
                        browser.fake.fail(command, why);
                    }
                    is_no
                },
            );
            assert_eq!(chrome.commands()[..4], ["tabs", "close", "attach", "close"]);
            assert_eq!(result.is_ok(), why.is_empty());
            if let Err(error) = result {
                assert_eq!(error, says);
                assert_eq!(chrome.commands()[4], "idle");
                assert!(client.allowed.own.contains(&number));
            }
        }
        assert!(!client.allowed.own.contains(&number));
    }

    #[test]
    fn a_text_goes_where_the_keyboard_is_in_parts() {
        let place = Place::new();
        let mut secret = control("TextField", "Password");
        secret["secret"] = json!(true);
        let controls = vec![
            control("TextArea", "Note"),
            control("Button", "Bold"),
            secret,
        ];
        let mut chrome = page_of(&place, controls);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let long = "ü😀".repeat(150);
        run_steps(&mut client, &mut chrome, json!([{"type": long}]), |_, _| {
            false
        })
        .unwrap();
        let parts: Vec<&str> = chrome
            .heard
            .iter()
            .filter(|c| c["cmd"] == "insert")
            .map(|c| c["text"].as_str().unwrap())
            .collect();
        assert_eq!(parts.concat(), long);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.encode_utf16().count() <= 200));
        // On a button letters are shortcuts, and a password is left to the user.
        for focus in [1, 2] {
            chrome.heard.clear();
            chrome.focus = focus;
            for what in [json!([{"type": "geheim"}]), json!([{"key": "g"}])] {
                let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
                assert!(!error.contains("geheim"), "{error}");
            }
            assert!(chrome.acts().is_empty());
        }
    }

    #[test]
    fn return_in_a_text_is_asked_for_before_anything_is_typed() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("TextArea", "Message")]);
        let what = || json!([{"type": "Hi\nthere\n"}]);
        let mut client = worker(|_| false, &chrome);
        run_steps(&mut client, &mut chrome, what(), |_, _| false).unwrap_err();
        assert!(chrome.acts().is_empty());
        let mut client = worker(|_| true, &chrome);
        run_steps(&mut client, &mut chrome, what(), |_, _| false).unwrap();
        assert_eq!(
            client.user.asked,
            ["risky type into “Message” on https://shop.example and press return 2 times"]
        );
        assert_eq!(
            chrome.acts(),
            [
                "insert Message Hi",
                "key Message return",
                "insert Message there",
                "key Message return"
            ]
        );
        // However a line break is written, it is a key and never part of a text.
        chrome.heard.clear();
        let odd = json!([{"type": "a\nb\u{2028}c\u{2029}d"}]);
        run_steps(&mut client, &mut chrome, odd, |_, _| false).unwrap();
        assert_eq!(
            chrome.acts(),
            [
                "insert Message a",
                "key Message return",
                "insert Message b",
                "key Message return",
                "insert Message c",
                "key Message return",
                "insert Message d"
            ]
        );
        assert_eq!(client.user.asked.len(), 2, "one for each step");
    }

    #[test]
    fn a_text_ends_where_the_keyboard_goes_elsewhere() {
        let place = Place::new();
        let other = control("TextArea", "Message");
        let risky = json!({"role": "option", "name": "Delete all", "editable": true});
        let mut item = control("TextArea", "Message");
        for (key, value) in risky.as_object().unwrap() {
            item[key] = value.clone();
        }
        // Another field that looks the same, and the same one with an item that
        // Return would choose.
        for (focus, is_item) in [(1, false), (0, true)] {
            for at in [1, 2] {
                let mut chrome =
                    page_of(&place, vec![control("TextArea", "Message"), other.clone()]);
                let mut client = worker(|_| true, &chrome);
                let what = json!([{"type": "Hi\nthere\n"}]);
                let mut acts = 0;
                let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                    acts += ["insert", "key"].contains(&command["cmd"].as_str().unwrap()) as u32;
                    if acts == at && command["cmd"] != "aim" {
                        browser.answer(command);
                        browser.focus = focus;
                        if is_item {
                            browser.controls[0] = item.clone();
                        }
                        return true;
                    }
                    false
                })
                .unwrap_err();
                assert_eq!(chrome.acts().len(), at as usize, "{error}");
                assert_eq!(client.user.asked.len(), 1, "one question, and no other");
                let count = format!("{} of 9 characters were typed before.", at + 1);
                assert!(error.contains(&count), "{error}");
                assert!(!error.contains("there"), "{error}");
            }
        }
    }

    #[test]
    fn a_text_does_not_follow_the_keyboard_during_the_question() {
        let place = Place::new();
        let both = vec![
            control("TextArea", "Message"),
            control("TextArea", "Message"),
        ];
        let mut chrome = page_of(&place, both);
        let has_moved = AtomicBool::new(false);
        let mut client = worker(
            |_| {
                wait_for("the other field", || has_moved.load(SeqCst));
                true
            },
            &chrome,
        );
        let what = json!([{"type": "Hi\nthere"}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_first = command["cmd"] == "aim" && !has_moved.load(SeqCst);
            if is_first {
                browser.answer(command);
                browser.focus = 1;
                has_moved.store(true, SeqCst);
            }
            is_first
        })
        .unwrap_err();
        assert_eq!(client.user.asked.len(), 1);
        assert!(error.contains("The keyboard is elsewhere now"), "{error}");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn a_field_that_becomes_secret_says_so() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("TextArea", "Message")]);
        let mut client = worker(|_| true, &chrome);
        let what = json!([{"type": "Hi\nthere"}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_insert = command["cmd"] == "insert";
            if is_insert {
                browser.answer(command);
                browser.controls[0]["secret"] = json!(true);
            }
            is_insert
        })
        .unwrap_err();
        assert!(error.contains("are left to the user"), "{error}");
        assert_eq!(chrome.acts(), ["insert Message Hi"]);
    }

    #[test]
    fn nobody_is_told_a_secret_by_a_name() {
        let place = Place::new();
        const SECRET: &str = "hunter22secret";
        // What the extension gives is taken as it is, and nothing without it.
        let hidden = |c: &Value| {
            Some(serde_json::from_str(&c.to_string().replace(SECRET, "[hidden]")).unwrap())
        };
        let none = |_: &Value| None;
        type Hide<'a> = &'a dyn Fn(&Value) -> Option<Value>;
        for (hide, disabled, asked) in [
            (
                &hidden as Hide,
                "\"Copy [hidden]\" is disabled.",
                "press “Delete [hidden]” on",
            ),
            (
                &none,
                "What is there is disabled.",
                "press something with a name that cannot be shown on",
            ),
        ] {
            let mut copy = control("Button", &format!("Copy {SECRET}"));
            copy["disabled"] = json!(true);
            let mut delete = control("Button", &format!("Delete {SECRET}"));
            delete["text"] = json!(format!("Remove {SECRET}"));
            delete["around"] = json!([["Label", SECRET]]);
            // The word that makes it risky is a secret itself.
            let mut odd = control("Button", "Next");
            odd["text"] = json!("Delete");
            let mut chrome = page_of(&place, vec![copy, delete, odd]);
            for (i, wanted) in [(0, disabled), (1, "did not allow"), (2, "did not allow")] {
                let mut client = worker(|_| false, &chrome);
                let what = json!([{"click": [i, 1]}]);
                let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
                    if command["cmd"] != "named" {
                        return false;
                    }
                    let at = command["aim"].as_u64().unwrap() as usize - 100;
                    let mut found = hide(&browser.controls[at]);
                    if let (2, Some(found)) = (i, &mut found) {
                        found["text"] = json!("[hidden]");
                    }
                    browser.fake.answer(command, json!(found));
                    true
                })
                .unwrap_err();
                assert!(error.contains(wanted), "{error}");
                let step = error.split("\nThe page now").next().unwrap();
                assert!(!step.contains(SECRET), "{error}");
                let questions = client.user.asked.join("\n");
                assert!(!questions.contains(SECRET), "{questions}");
                match i {
                    0 => assert_eq!(questions, ""),
                    1 => assert!(questions.contains(asked), "{questions}"),
                    _ => assert!(
                        questions.contains("a name that cannot be shown"),
                        "{questions}"
                    ),
                }
            }
        }
    }

    #[test]
    fn a_field_that_changes_what_is_typed_is_told() {
        let place = Place::new();
        let untold = "A field has changed what was typed, and what it holds now cannot be told.";
        for (value, is_changed, says) in [
            (
                json!("1,234,567"),
                true,
                Some("“Amount” holds “1,234,567” now."),
            ),
            // The same, and one that is secret by now or keeps nothing.
            (json!("1234567"), false, None),
            (json!(null), false, None),
            (json!(null), true, Some(untold)),
        ] {
            let mut chrome = page_of(&place, vec![control("TextField", "Amount")]);
            let mut client = worker(|question| panic!("{question}"), &chrome);
            let what = json!([{"type": "1234567"}]);
            let page = run_steps(&mut client, &mut chrome, what, |browser, command| {
                let is_insert = command["cmd"] == "insert";
                if is_insert {
                    let answer = json!({"sure": true, "value": value, "changed": is_changed});
                    browser.fake.answer(command, answer);
                }
                is_insert
            })
            .unwrap();
            let said = page["page_said"]
                .as_array()
                .map(|all| all[0].as_str().unwrap());
            assert_eq!(said, says);
        }
    }

    #[test]
    fn fill_replaces_chooses_and_checks() {
        let place = Place::new();
        let controls = vec![
            control("TextField", "Name"),
            control("PopUpButton", "Country"),
            control("Button", "Bold"),
        ];
        let mut chrome = page_of(&place, controls);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"fill": {"Name": "Ada", "Country": "Peru"}}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(chrome.acts(), ["set Name Ada", "set Country Peru"]);
        let what = json!([{"fill": {"Bold": "Ada"}}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("not a text field"), "{error}");
        // Several lines go into a text area only, without a Return.
        chrome.controls.push(control("TextArea", "Note"));
        chrome.controls.push(control("Button", "Note"));
        chrome.heard.clear();
        let what = json!([{"fill": {"Note": "a\nb"}}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(chrome.acts(), ["set Note a\nb"]);
        let what = json!([{"fill": {"Name": "a\nb"}}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("one line"), "{error}");
        assert_eq!(chrome.acts().len(), 1);
        // The page has changed it. What was typed is not repeated.
        let what = json!([{"fill": {"Name": "geheim"}}]);
        let error = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_set = command["cmd"] == "set";
            if is_set {
                browser.fake.answer(command, json!({"value": "gehei"}));
            }
            is_set
        })
        .unwrap_err();
        assert!(error.contains("\"Name\" holds “gehei” now"), "{error}");
        // A list the page calls a text field is not chosen from as if text were typed.
        let mut disguised = control("TextField", "Reason");
        disguised["takes"] = json!("option");
        chrome.controls.push(disguised);
        chrome.heard.clear();
        let what = json!([{"fill": {"Reason": "Delete account"}}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(chrome.acts().is_empty());
        // An option can be risky as well.
        let mut client = worker(|_| false, &chrome);
        chrome.heard.clear();
        let what = json!([{"fill": {"Country": "Delete account"}}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert_eq!(client.user.asked.len(), 1);
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn what_opens_a_panel_of_macos_is_not_pressed() {
        let place = Place::new();
        let mut list = control("PopUpButton", "Country");
        list["opens"] = json!("menu");
        let mut chrome = page_of(&place, vec![list]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        for step in [
            json!({"press": "Country"}),
            json!({"key": "down"}),
            json!({"key": "space"}),
        ] {
            let error =
                run_steps(&mut client, &mut chrome, json!([step]), |_, _| false).unwrap_err();
            assert!(error.contains("fill"), "{error}");
        }
        assert!(chrome.acts().is_empty());
        run_steps(&mut client, &mut chrome, json!([{"key": "tab"}]), |_, _| {
            false
        })
        .unwrap();
        assert_eq!(chrome.acts(), ["key Country tab"]);
        // A calendar stays open, even without its tab.
        let mut day = control("TextField", "Day");
        (day["opens"], day["takes"]) = (json!("calendar"), json!("value"));
        chrome.controls = vec![day];
        chrome.heard.clear();
        let press = json!([{"press": "Day"}]);
        let error = run_steps(&mut client, &mut chrome, press, |_, _| false).unwrap_err();
        assert!(error.contains("Use fill"), "{error}");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn a_name_is_waited_for_and_a_stale_page_read_anew() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let mut reads = 0;
        let mut aims = 0;
        let what = json!([{"press": "Bold"}]);
        run_steps(&mut client, &mut chrome, what, |browser, command| {
            reads += (command["cmd"] == "read") as u32;
            if reads == 2 && browser.controls.is_empty() {
                browser.controls.push(control("Button", "Bold"));
            }
            aims += (command["cmd"] == "aim") as u32;
            let is_stale = command["cmd"] == "aim" && aims == 1;
            if is_stale {
                let answer = json!({"id": command["id"], "error": "changed"});
                browser.fake.send(answer);
            }
            is_stale
        })
        .unwrap();
        assert_eq!(chrome.acts(), ["press Bold"]);
        let what = json!([{"press": "Nothing"}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("No control is named"), "{error}");
    }

    #[test]
    fn a_page_load_that_starts_a_little_later_is_asked_for() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        for says in [true, false] {
            chrome.heard.clear();
            let mut client = worker(|_| says, &chrome);
            let mut reads = 0;
            let what = json!([{"press": "Bold"}]);
            let result = run_steps(&mut client, &mut chrome, what, |browser, command| {
                if command["cmd"] == "press" {
                    reads = 0;
                }
                reads += (command["cmd"] == "read") as u32;
                // After the answer, so while nothing is asked of the extension.
                let is_after = command["cmd"] == "read" && reads == 1 && browser.acts().len() == 1;
                if is_after {
                    browser.answer(command);
                    browser.is_told(held(NEWS, false));
                }
                is_after
            });
            assert_eq!(
                client.user.asked,
                [format!("site https://news.example {NEWS}")]
            );
            assert_eq!(decisions(&chrome), [(json!(5), json!(says))]);
            match says {
                true => assert!(result.unwrap()["url"] == SHOP),
                false => {
                    let error = result.unwrap_err();
                    assert!(error.starts_with("Step 1 ran. After it: "), "{error}");
                }
            }
        }
    }

    #[test]
    fn the_page_is_told_when_it_has_come_to_rest() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        // It changes twice, and Chrome is not done with it once more.
        let mut reads = 0;
        let what = json!([{"wait_ms": 1}]);
        let page = run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_read = command["cmd"] == "read";
            if is_read {
                reads += 1;
                let mut page = browser.read(command);
                page["title"] = json!(format!("Part {}", reads.min(3)));
                page["loading"] = json!(reads < 5);
                browser.fake.answer(command, page);
            }
            is_read
        })
        .unwrap();
        assert_eq!(page["title"], "Part 3");
        assert_eq!(reads, 6);
        // One that never does is told after 3 seconds.
        let started = Instant::now();
        let mut reads = 0;
        let what = json!([{"wait_ms": 1}]);
        run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_read = command["cmd"] == "read";
            if is_read {
                reads += 1;
                let mut page = browser.read(command);
                page["title"] = json!(format!("Part {reads}"));
                browser.fake.answer(command, page);
            }
            is_read
        })
        .unwrap();
        let time = started.elapsed();
        assert!(time > Duration::from_millis(2500) && time < Duration::from_secs(5));
    }

    #[test]
    fn presses_that_change_nothing_are_told() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let mut unchanged = |what: Value, change: fn(&mut Value, bool)| {
            let mut is_pressed = false;
            let page = run_steps(&mut client, &mut chrome, what, |browser, command| {
                is_pressed |= ["press", "scroll"].contains(&command["cmd"].as_str().unwrap());
                let is_read = command["cmd"] == "read";
                if is_read {
                    let mut page = browser.read(command);
                    change(&mut page, is_pressed);
                    browser.fake.answer(command, page);
                }
                is_read
            });
            page.unwrap()["unchanged"].is_string()
        };
        let press = || json!([{"press": "Bold"}]);
        assert!(unchanged(press(), |_, _| {}));
        assert!(unchanged(
            json!([{"click": [0, 0]}, {"wait_ms": 1}]),
            |_, _| {}
        ));
        // It has only been scrolled to.
        let moved = |page: &mut Value, is_pressed: bool| {
            page["controls"][0]["rect"][1] = json!(if is_pressed { 0.0 } else { 900.0 });
        };
        assert!(unchanged(press(), moved));
        for change in [
            |page: &mut Value, is_pressed: bool| {
                page["controls"][0]["value"] = json!(["off", "on"][usize::from(is_pressed)])
            },
            |page: &mut Value, is_pressed: bool| {
                page["title"] = json!(["Cart", "Paid"][usize::from(is_pressed)])
            },
            // The same page once more.
            |page: &mut Value, is_pressed: bool| {
                page["controls"][0]["ref"] = json!(["F:L:0", "F:M:0"][usize::from(is_pressed)])
            },
            // Nobody can tell.
            |page: &mut Value, _: bool| page["controls"][0]["secret"] = json!(true),
            |page: &mut Value, _: bool| page["left_out"] = json!(1),
            |page: &mut Value, _: bool| page["busy"] = json!(true),
        ] {
            assert!(!unchanged(press(), change));
        }
        // What was typed may only be drawn, and nobody should type it again.
        for what in [
            json!([{"press": "Bold"}, {"key": "escape"}]),
            json!([{"scroll": [1, 1, 5]}]),
            json!([{"wait_ms": 1}]),
        ] {
            assert!(!unchanged(what, |_, _| {}));
        }
    }

    #[test]
    fn wait_text_waits_for_a_text() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let mut reads = 0;
        let what = json!([{"wait_text": "done"}]);
        run_steps(&mut client, &mut chrome, what, |browser, command| {
            let is_read = command["cmd"] == "read";
            if is_read {
                reads += 1;
                let mut page = browser.read(command);
                if reads > 2 {
                    page["texts"] = json!([{
                        "ref": "F:L:9", "role": "StaticText", "name": "All Done.", "value": null,
                        "rect": [0.0, 0.0, 10.0, 10.0], "enabled": true, "secret": false,
                    }]);
                }
                browser.fake.answer(command, page);
            }
            is_read
        })
        .unwrap();
        let what = json!([{"wait_text": "Never"}]);
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(
            error.contains("\"Never\" did not appear within 5 seconds."),
            "{error}"
        );
    }

    /// The text in a link is told only as its name.
    #[test]
    fn wait_text_finds_the_text_of_a_link() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Link", "HOLIDAY-001.mp4")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"wait_text": "holiday"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
    }

    /// A button that was there all along is not what is waited for, but one that the step
    /// before has brought is.
    #[test]
    fn wait_text_finds_a_button_that_has_come() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Export")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let what = json!([{"key": "tab"}, {"wait_text": "done"}]);
        let mut brings = |browser: &mut Browser, command: &Value| {
            if command["cmd"] == "key" {
                browser.controls.push(control("Button", "Done"));
            }
            false
        };
        run_steps(&mut client, &mut chrome, what.clone(), &mut brings).unwrap();
        let error = run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert!(error.contains("in its name: Done [Button]."), "{error}");
    }

    #[test]
    fn a_call_in_a_tab_does_not_count_as_busy() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let mut is_busy = false;
        let what = json!([{"press": "Bold"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| {
            is_busy |= crate::owners::is_agent_busy();
            false
        })
        .unwrap();
        // Or a link the user clicks in Mail meanwhile would not lead to Chrome.
        assert!(!is_busy);
    }

    #[test]
    fn after_a_stop_no_input_goes_out() {
        let place = Place::new();
        for at in ["read", "aim", "press", "question"] {
            let mut chrome = page_of(
                &place,
                vec![control("Button", "Sil"), control("Button", "Bold")],
            );
            let mut client = worker(
                |_| {
                    if at == "question" {
                        stop::stop();
                    }
                    true
                },
                &chrome,
            );
            let what = json!([{"press": "Bold"}, {"press": "Sil"}, {"press": "Bold"}]);
            let result = run_steps(&mut client, &mut chrome, what, |browser, command| {
                if command["cmd"] == at && browser.acts().contains(&"press Bold".into()) {
                    stop::stop();
                }
                false
            });
            assert_eq!(result.unwrap_err(), "Stopped by the user.", "{at}");
            assert!(chrome.acts().len() <= 1, "{at}: {:?}", chrome.acts());
            assert_eq!(chrome.commands().last(), Some(&"stop"));
        }
    }

    #[test]
    fn switched_off_questions_let_risky_steps_run() {
        let place = Place::new();
        let mut inside = control("Button", "Öde");
        inside["site"] = json!("https://pay.example");
        let mut secret = control("TextField", "Password");
        secret["secret"] = json!(true);
        let mut chrome = page_of(&place, vec![control("Button", "Sil"), inside, secret]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        client.allowed.all = true;
        let what = json!([{"press": ["Sil", "Öde"]}, {"go": "https://news.example/logout"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!(chrome.acts(), ["press Sil", "press Öde"]);
        // What nobody may do stays refused.
        let what = json!([{"fill": {"Password": "x"}}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap_err();
        assert_eq!(chrome.acts().len(), 2);
    }
}
