//! Chrome through its window, for calls without `tab`. The same sites are asked
//! for as in a tab, or an agent would only have to leave that field out.
use super::{
    run::{
        action_question, address_question, choose_question, return_question, search_question, Ask,
        Dialogs, Questions,
    },
    sites::{site_shown, web, Allowed, File, Site},
};
use crate::{
    ax::Rect,
    hands::{pick_index, Pages, Step},
    keys::{self, Named},
    policy, turkish,
};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    thread::sleep,
    time::{Duration, Instant},
};
use url::Url;

// The bubble after a download counts as one too. Measured: it was still open after 40 s.
pub const QUESTION: &str = "Chrome shows something that only the user can answer or close, such as a question of the page or the list of the last downloads.";
pub const NO_ADDRESS: &str = "The page in this window does not tell its address, so its site cannot be checked and nothing is shown. It may still be loading.";
pub const NO_PAGE: &str = "This window shows no page of the web, no file and no new tab, so it cannot be used. Send \"tab\": \"new\" with \"url\", or ask the user to open a web page in it.";
/// It has a search box of its own, and shows what the user often visits.
pub const NEW_TAB: &str = "This is a new tab, whose page is neither read nor used here. To open a page, fill the address bar and send Return in the same call, or send \"tab\": \"new\" with \"url\".";
pub const FRAME: &str = "That is in a frame of a site or file that the user has not been asked about, so nothing was sent. Such frames are listed under frames_not_read.";
pub const SUGGESTION: &str = "Suggestions of the address bar cannot be used. Type the whole address or the words, then send Return.";
pub const PRIVATE_MENU: &str = "This menu lists private titles. Name the whole path of the item.";
pub const BAR: &str = "Nothing was sent. While the address bar has the keyboard, only Return, Escape, Left, Right, Home, End, Backspace, Delete and cmd+a go there, and no text that begins with @. Fill it with the whole address or the words to search for, then send Return.";
pub const FILL_FIRST: &str = "Nothing was sent. Fill the address first, in the same call.";
pub const NOT_FILLED: &str = "The address bar did not take exactly this text, so it cannot be opened. Fill it again, with the whole address or the words to search for.";
const TOO_LARGE: &str =
    "This page is too large to look through for frames of other sites, so nothing was dragged.";
pub const DRAG: &str = "Nothing was sent. In Chrome a drag has to begin, stay and end in the same page, as Chrome opens what is dropped on its tabs and bars.";
pub const OUT_OF_SIGHT: &str = "This window is hidden or minimized and does not tell which page it shows, so the user could not be asked about it. Ask the user to show the window, then call again.";
const MESSAGE: &str =
    "That belongs to a message of Chrome itself, which is left to the user, so nothing was sent.";
const FRAME_IN_PICTURE: &str = "The window shows a frame of a site or file that the user has not been asked about, so no picture was made.";
pub const CHANGED: &str = "The page in the window has changed, so no picture was made.";
const UNDECIDED: &str = "It could not be checked in time whether something in the page is a frame of another site, so no picture was made.";
const UNKNOWN: &str =
    "It could not be checked which page that belongs to, so nothing was sent. Press a control by name.";
const MOVED_FOCUS: &str = "The keyboard has gone to something else meanwhile, so the key was not sent. Look again before going on.";
const NO_TAKER: &str = "It could not be found out which site this window for files belongs to, so nothing was sent. It is left to the user.";
pub const OTHER_FILES: &str = "Something else is chosen now than what the user was asked about, so nothing was sent. Look again before going on.";
const TOO_MANY: &str = "More than 10 files are chosen, which is more than the user can be asked about at once. Nothing was sent. Choose at most 10 at a time.";
const NO_BREAK: &str = "Nothing was typed. In a window for files, fill the field without a line break and send Return on its own.";
/// What a page does with a letter is told some 10 ms later.
pub const LETTER: Duration = Duration::from_millis(10);
const OLD_BARS: &str = "Nothing was sent, as the bars of Chrome still belong to another page than the one in this window, which may not have finished loading. Go on in the page itself, or wait and send this again.";
const LEFT_TEXT: &str = "The page has moved the keyboard on while this was typed, so only the beginning of the text was sent. Look again before going on.";
/// What stands in the place of the title of another page.
pub const HIDDEN: &str = "(tab)";
/// The same for a name in the bookmarks bar.
pub const BOOKMARK: &str = "(bookmark)";
/// A page that has just been opened has no address for a moment.
const LOADS: Duration = Duration::from_millis(1500);

/// Chrome and the web applications it has installed. Bundle identifiers are not
/// always written in the same case.
pub fn is_chrome(bundle: &str) -> bool {
    let bundle = bundle.to_lowercase();
    let app = bundle.strip_prefix("com.google.chrome.app.");
    bundle == "com.google.chrome" || app.is_some_and(|id| !id.is_empty())
}

/// Whether a menu lists pages of the user: History, Bookmarks, Tab and Window. Only
/// the places are the same in every language. `count`: with the Apple menu.
pub fn is_private_menu(index: usize, count: usize) -> bool {
    match count {
        11 => matches!(index, 5 | 6 | 8 | 9),
        // Such as an installed application, which has fewer. Behind View any of
        // them may be one.
        _ => index >= 5,
    }
}

/// The titles of windows with those of other pages left out. They can be sent back.
pub fn titles(all: &[String], own: Option<usize>) -> Vec<String> {
    let shown = |(i, title): (usize, &String)| match own == Some(i) {
        true => title.clone(),
        false if all.len() == 1 => HIDDEN.into(),
        false => format!("{HIDDEN}#{}", i + 1),
    };
    all.iter().enumerate().map(shown).collect()
}
/// The window with this title, or with the number that `titles` has given it.
pub fn window_index(all: &[String], name: &str) -> Result<usize, String> {
    let name = name.trim();
    if let Some(number) = name.strip_prefix(HIDDEN) {
        let number = number.strip_prefix('#').and_then(|n| n.parse().ok());
        let index = number.and_then(|n: usize| n.checked_sub(1));
        let index = index.or((name == HIDDEN && all.len() == 1).then_some(0));
        if let Some(index) = index.filter(|i| *i < all.len()) {
            return Ok(index);
        }
    }
    let names: Vec<&str> = all.iter().map(String::as_str).collect();
    pick_index(&names, name).map_err(|e| {
        let e = e.replace("controls are", "windows are");
        let e = e.replace("control is", "window is");
        format!("{e} Look without \"window\" lists them.")
    })
}

// --------------------------------------------------------------------- sites

/// What the user is asked about before a page is used.
#[derive(Debug, PartialEq)]
enum Source {
    Site(Site),
    File(File),
}
/// What an address is, of a page or of what looks like one.
enum Shown {
    /// A new tab.
    Empty,
    /// The suggestions of the address bar, which newer versions draw as a page.
    Suggestions,
    Page(Source),
    Other,
}
fn shown(address: &str) -> Shown {
    let url = Url::parse(address).ok();
    if url.as_ref().is_some_and(is_new_tab_of_google) {
        return Shown::Empty;
    }
    // What a site has made itself, such as an invoice, has the address of the site in it.
    let made = url.as_ref().filter(|url| url.scheme() == "blob");
    if let Ok(site) = Site::of(made.map_or(address, Url::path)) {
        return Shown::Page(Source::Site(site));
    }
    if let Some(file) = File::of(address) {
        return Shown::Page(Source::File(file));
    }
    let url = url.filter(|u| u.scheme() == "chrome");
    match url.as_ref().and_then(Url::host_str) {
        // Measured: a new tab calls itself new-tab-page. The last one is there when
        // another search engine is set (chrome/common/webui_url_constants.h).
        Some("newtab" | "new-tab-page" | "new-tab-page-third-party") => Shown::Empty,
        Some("omnibox-popup.top-chrome") => Shown::Suggestions,
        _ => Shown::Other,
    }
}
/// Some profiles get the new tab from Google, under an address of its search
/// (chrome/browser/search/search.cc, not measured).
fn is_new_tab_of_google(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    // Google has one for every country, such as google.de, google.com.tr and google.co.uk.
    let is_country = |end: &str| end.len() == 2 && end.bytes().all(|b| b.is_ascii_lowercase());
    let is_google = host.strip_prefix("www.google.").is_some_and(|end| {
        let second = end.strip_prefix("com.").or(end.strip_prefix("co."));
        end == "com" || is_country(second.unwrap_or(end))
    });
    let is_web = url.scheme() == "https" && url.port().is_none();
    is_web && is_google && url.path() == "/_/chrome/newtab"
}
/// The page of a new tab. The window can be used, but not that page.
pub fn is_new_tab(address: Option<&str>) -> bool {
    matches!(address.map(shown), Some(Shown::Empty))
}

/// The sites and files that have to be allowed for these pages. Other applications need
/// none.
fn needed(bundle: &str, addresses: &[Option<String>]) -> Result<Vec<Source>, String> {
    if !is_chrome(bundle) {
        return Ok(vec![]);
    }
    if addresses.is_empty() {
        return Err(NO_ADDRESS.into());
    }
    let mut sources = Vec::new();
    for address in addresses {
        match shown(address.as_deref().ok_or(NO_ADDRESS)?) {
            Shown::Page(source) if !sources.contains(&source) => sources.push(source),
            Shown::Page(_) | Shown::Empty => {}
            Shown::Suggestions | Shown::Other => return Err(NO_PAGE.into()),
        }
    }
    Ok(sources)
}
/// Asks for the sites and files of a window. `allowed` has to be renewed for this call.
fn allow_sites(
    allowed: &mut Allowed,
    ask: &Ask,
    bundle: &str,
    addresses: &[Option<String>],
) -> Result<(), String> {
    let ticket = allowed.ticket;
    for source in needed(bundle, addresses)? {
        let mut dialogs = Dialogs::new(ask.clone(), ticket);
        match source {
            Source::Site(site) => allowed.site(&site, || dialogs.site(&site, None))?,
            Source::File(file) => allowed.file(&file, || dialogs.file(&file))?,
        }
    }
    Ok(())
}
pub fn may(allowed: &Allowed, address: Option<&str>) -> bool {
    match address.map(shown) {
        Some(Shown::Page(Source::Site(site))) => allowed.may(&site),
        Some(Shown::Page(Source::File(file))) => allowed.may_file(&file),
        _ => false,
    }
}
/// Why such a page cannot be used now.
fn refusal(address: Option<&str>) -> String {
    match address.map(shown) {
        Some(Shown::Page(Source::Site(site))) => {
            format!("The page is now on {site}. Call again, so that the user can be asked.")
        }
        Some(Shown::Page(Source::File(file))) => {
            let kind = file.kind();
            format!("The page is now a {kind} that the user has not been asked about. Call again, so that they can be.")
        }
        Some(Shown::Empty) => NEW_TAB.into(),
        Some(_) => NO_PAGE.into(),
        None => NO_ADDRESS.into(),
    }
}

/// Where something of a window is, on the way from outside to inside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Within {
    /// In no page.
    #[default]
    Chrome,
    /// In a page or a frame of a site or a file that may be used.
    Page,
    /// In Chrome's viewer for a PDF, which lies in the page with the address of the PDF.
    Viewer,
    /// In the PDF itself, which lies in the viewer and tells no address. It can have no
    /// frame in it.
    Paper,
}
impl Within {
    /// What a page or a frame with this address is there. `None`: it may not be used.
    ///
    /// Measured: a PDF is the same from a site, from the disk and in a frame. The viewer
    /// counts for nothing itself, only right inside of a page that may be used.
    fn enter(self, address: Option<&str>, pages: Pages) -> Option<Self> {
        match (self, address.unwrap_or_default()) {
            _ if pages(address) => Some(Self::Page),
            (Self::Page, address) if is_pdf_viewer(address) => Some(Self::Viewer),
            (Self::Viewer, "") => Some(Self::Paper),
            _ => None,
        }
    }
    pub fn is_page(self) -> bool {
        self != Self::Chrome
    }
}
/// The part of Chrome that shows a PDF, which is an extension of its own.
fn is_pdf_viewer(address: &str) -> bool {
    let url = Url::parse(address).ok();
    url.is_some_and(|url| {
        let host = url.host_str() == Some("mhjfbmdgcfjbbpaeojofohoefgiehjai");
        url.scheme() == "chrome-extension" && host
    })
}
/// The address of a page. That of the source of a file is the one of the file itself, and
/// only `outer` tells the difference: the group that holds the whole window, see `Around`.
fn address_in<N: Node>(page: &N, outer: Option<&str>) -> Option<String> {
    const SOURCE: &str = "view-source:";
    let address = page.address();
    let is_source = outer.is_some_and(|outer| outer.starts_with(SOURCE));
    match address {
        Some(file) if is_source && File::of(&file).is_some() => Some(format!("{SOURCE}{file}")),
        address => address,
    }
}
/// Whether something in these pages and frames may be used, from inside to outside.
fn may_reach(around: &[Option<String>], pages: Pages) -> bool {
    let mut around = around.iter().rev();
    let inside = |at: Within, address: &Option<String>| at.enter(address.as_deref(), pages);
    around.try_fold(Within::Chrome, inside).is_some()
}

// ----------------------------------------------------------- the address bar

#[derive(Debug, PartialEq)]
enum Typed {
    Address(Url),
    Search(String),
}
/// What Chrome makes of a text in its address bar. When in doubt it is an address,
/// as that is asked for with its site.
fn typed(text: &str) -> Result<Typed, String> {
    const REFUSED: &str = "Return was not sent, as the address bar holds something else than an http or https address or words to search for.";
    let text = text.trim();
    // Chrome drops such characters, and java\tscript: is a script then.
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(REFUSED.into());
    }
    if text.starts_with('?') {
        return Ok(Typed::Search(text.into()));
    }
    // Behind an @ stands the keyword of a part of Chrome or of an extension.
    if text.starts_with(['/', '\\', '~', '@']) {
        return Err(REFUSED.into());
    }
    let end = text.find(['/', '\\', '?', '#']).unwrap_or(text.len());
    let (host, rest) = text.split_at(end);
    let is_dot = |c| matches!(c, '.' | '\u{3002}' | '\u{ff0e}' | '\u{ff61}');
    let is_named = |host: &str| {
        let host = host.to_lowercase();
        host.contains(is_dot) || host.contains("%2e") || host == "localhost"
    };
    if let Some((scheme, after)) = host.split_once(':').filter(|_| !host.starts_with('[')) {
        let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        let is_port = !after.is_empty() && after.bytes().all(|b| b.is_ascii_digit());
        if ["http", "https"].contains(&&*scheme.to_lowercase()) {
            return web(text).map(Typed::Address);
        }
        if is_scheme && !(is_port && is_named(scheme)) {
            return Err(REFUSED.into());
        }
    }
    let is_address = is_named(host.split(':').next().unwrap_or_default())
        || host.starts_with('[')
        || host.contains('@')
        || !rest.is_empty() && !rest.starts_with(['?', '#']);
    if !is_address || host.contains(char::is_whitespace) {
        return Ok(Typed::Search(text.into()));
    }
    let url = web(&format!("https://{text}"))?;
    let is_local = !matches!(url.host(), Some(url::Host::Domain(name)) if name.contains('.'));
    match is_local || host.contains(':') {
        true => web(&format!("http://{text}")).map(Typed::Address),
        false => Ok(Typed::Address(url)),
    }
}

// ------------------------------------------------------------------- reading

/// Something that Accessibility describes. Roles and subroles are those of macOS.
pub trait Node: Clone {
    fn role(&self) -> String;
    fn subrole(&self) -> String;
    /// What the application itself calls it, in every language.
    fn identifier(&self) -> String;
    /// Of a page or a frame.
    fn address(&self) -> Option<String>;
    fn inner(&self) -> Vec<Self>;
    /// Where it is on the screen.
    fn place(&self) -> Option<Rect>;
    fn name(&self) -> String;
    /// What a text or a field holds.
    fn text(&self) -> String;
    /// What it is in.
    fn outer(&self) -> Option<Self>;
    /// The same. `None`: it did not answer, which is not the same as having none.
    fn told_identifier(&self) -> Option<String>;
    /// Whether Return presses it in this window.
    fn is_default_in(&self, window: &Self) -> bool;
}

const DIALOG: &str = "AXApplicationDialog";
const ALERT: &str = "AXApplicationAlertDialog";
/// Questions of a page and of Chrome about it, such as `confirm()` or the one for
/// notifications. What a page draws itself is inside of it. Measured, but infobars and
/// other messages look the same, see `is_infobars` and `only_tells`.
pub fn is_question(node: &impl Node, role: &str) -> bool {
    matches!(role, "AXGroup" | "AXWindow" | "AXUnknown")
        && [DIALOG, ALERT].contains(&&*node.subrole())
}

/// What may hold the infobars, such as the one that an extension is debugging the
/// browser. They wait for no answer. Measured: a group of Chrome with nothing in it but
/// alert dialogs and, for the shadow below them, an empty group. No question stands in
/// one. See also `are_above`.
fn is_infobars<N: Node>(node: &N, role: &str) -> bool {
    let is_bar = |n: &N| n.role() == "AXGroup" && n.subrole() == ALERT;
    let is_shadow = |n: &N| n.role() == "AXGroup" && n.subrole().is_empty() && n.inner().is_empty();
    role == "AXGroup" && node.subrole() == "AXApplicationGroup" && {
        let inner = node.inner();
        inner.iter().any(is_bar) && inner.iter().all(|n| is_bar(n) || is_shadow(n))
    }
}
/// Infobars are as wide as a page and end where it begins. Questions lie over it.
fn are_above<N: Node>(bars: &N, pages: &[N]) -> bool {
    const NEAR: f64 = 2.0;
    let Some(bars) = bars.place() else {
        return false;
    };
    let end = bars.y + bars.h;
    let pages: Vec<Rect> = pages.iter().filter_map(Node::place).collect();
    let is_next = |p: &Rect| {
        (p.y - end).abs() <= NEAR && bars.x <= p.x + NEAR && bars.x + bars.w >= p.x + p.w - NEAR
    };
    let inner = Rect {
        h: bars.h - NEAR,
        ..bars
    };
    pages.iter().any(is_next) && !pages.iter().any(|p| p.overlaps(&inner))
}
/// Whether one of those is a question after all. Without any page that is not known, but
/// then the window is refused as one that does not tell its address.
fn asks_something<N: Node>(infobars: &[N], pages: &[N]) -> bool {
    !pages.is_empty() && infobars.iter().any(|bars| !are_above(bars, pages))
}
/// Whether a dialog of Chrome waits for no answer, such as the bubble after a download.
/// Whatever is not known to be only text or a picture counts as something to answer, and
/// so does one that has not said anything yet.
fn only_tells(dialog: &impl Node) -> bool {
    if dialog.subrole() != DIALOG {
        return false;
    }
    let mut queue = std::collections::VecDeque::from(dialog.inner());
    let (mut seen, mut tells) = (0, false);
    while let Some(node) = queue.pop_front() {
        let role = node.role();
        seen += 1;
        tells |= role == "AXStaticText";
        let is_plain = matches!(
            &*role,
            "AXGroup" | "AXStaticText" | "AXHeading" | "AXImage" | "AXProgressIndicator"
        );
        if !is_plain || seen >= MOST || is_question(&node, &role) {
            return false;
        }
        queue.extend(node.inner());
    }
    tells
}

/// What a window shows, without anything of the pages themselves.
#[derive(Default, Clone, Debug)]
pub struct View {
    /// The address of every page. `None`: it does not tell it.
    pub pages: Vec<Option<String>>,
    /// A question for the user is open.
    pub asks: bool,
    /// A panel for files or a sheet of it is in front, see `Part`.
    pub panel: bool,
    /// That panel is a sheet of the window with these pages, so it is one of theirs.
    pub is_theirs: bool,
}

/// What of a panel for files something is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// Here the files are chosen.
    Itself,
    /// Such as the one that goes to a folder. Return there chooses nothing.
    Sheet,
}

const STANDARD: &str = "AXStandardWindow";
/// Panels for files are of macOS and ask nothing for a page. Measured: both have these
/// names, and are standard windows when they are no sheet.
pub fn is_panel(window: &impl Node) -> bool {
    ["open-panel", "save-panel"].contains(&&*window.identifier())
}
/// The same for a window with what lies over it, such as the field for the name of a new
/// folder. A sheet that only has buttons asks something. `parent`: its window if it is
/// a sheet.
pub fn part_of_panel<N: Node>(window: &N, parent: Option<&N>) -> Option<Part> {
    // A sheet of a page would be inside of that.
    if !parent.is_none_or(|p| ["AXWindow", "AXSheet"].contains(&&*p.role())) {
        return None;
    }
    if is_panel(window) {
        return Some(Part::Itself);
    }
    // No page can give its window an identifier. How the sheet for a folder is attached
    // depends on macOS; its name was only found in AppKit, not measured.
    let is_sheet = parent.is_some_and(is_panel) || window.identifier() == "GoToWindow";
    (is_sheet && has_field(window)).then_some(Part::Sheet)
}
fn has_field(window: &impl Node) -> bool {
    let mut queue = std::collections::VecDeque::from([window.clone()]);
    for _ in 0..MOST {
        let Some(node) = queue.pop_front() else {
            return false;
        };
        if is_field(&node.role()) {
            return true;
        }
        queue.extend(node.inner());
    }
    false
}
/// Whether a window without a page is only still loading.
pub fn needs_page(window: &impl Node) -> bool {
    window.subrole() == STANDARD && !is_panel(window)
}

/// What the window in front shows. `parent`: its window if it is a sheet. `behind`:
/// the window that a dialog belongs to.
pub fn view_of<N: Node>(
    front: N,
    parent: Option<N>,
    others: Vec<N>,
    behind: impl FnOnce() -> Option<N>,
) -> View {
    let part = part_of_panel(&front, parent.as_ref());
    let is_panel = part.is_some();
    let is_plain = parent.is_none() && front.subrole() == STANDARD;
    let is_sheet = parent.is_some();
    let first = parent.unwrap_or(front);
    let mut view = survey(std::iter::once(first).chain(others).collect());
    // Whatever else Chrome opens is a question, whether or not it says so.
    view.asks |= !is_panel && (is_sheet || !is_plain && view.pages.is_empty());
    if view.pages.is_empty() && (view.asks || is_panel) {
        if let Some(behind) = behind() {
            view.pages = survey(vec![behind]).pages;
        }
    }
    view.panel = is_panel;
    view.is_theirs = is_sheet && part == Some(Part::Itself);
    view
}

/// How much of a window is looked through. Of the window itself Chrome has a few dozen.
const MOST: usize = 600;

/// Looks at the first window, and at the others only for questions. It does not go
/// into pages, bars and tabs, so it stays quick however large they are.
fn survey<N: Node>(windows: Vec<N>) -> View {
    let (mut view, mut pages) = (View::default(), Vec::new());
    let mut infobars = Vec::new();
    for (i, window) in windows.into_iter().enumerate() {
        // A question inside of another browser window is one of the page there.
        let deepest = match i > 0 && window.subrole() == STANDARD {
            true => 1,
            false => usize::MAX,
        };
        let mut queue = std::collections::VecDeque::from([(window, 0)]);
        let mut seen = 0;
        let mut outer = None;
        while let Some((node, depth)) = queue.pop_front() {
            let role = node.role();
            seen += 1;
            if seen > MOST {
                // There may be one more.
                view.pages.push(None);
                break;
            }
            if i == 0 && outer.is_none() && role == "AXGroup" {
                outer = node.address();
            }
            if role == "AXWebArea" {
                pages.push((address_in(&node, outer.as_deref()), node));
            } else if is_question(&node, &role) {
                view.asks |= !only_tells(&node);
            } else if i == 0 && is_infobars(&node, &role) {
                infobars.push(node);
            } else if role == "AXSheet" && is_panel(&node) {
                // It lists the files of a folder, which may be many.
            } else if !matches!(&*role, "AXToolbar" | "AXTabGroup" | "AXList") && depth < deepest {
                queue.extend(node.inner().into_iter().map(|n| (n, depth + 1)));
            }
        }
        if i == 0 {
            pages.retain(|(address, _)| {
                !matches!(address.as_deref().map(shown), Some(Shown::Suggestions))
            });
            let all: Vec<N> = pages.iter().map(|(_, page)| page.clone()).collect();
            view.asks |= asks_something(&infobars, &all);
            for (address, page) in pages.drain(..) {
                // One that changes meanwhile counts as unknown.
                let same = address_in(&page, outer.as_deref()) == address;
                view.pages.push(address.filter(|_| same));
            }
        }
        pages.clear();
    }
    view
}

/// Whether a field of Chrome itself is another one than the address bar. Any that is
/// not known counts as that one, as Return there opens whatever it holds.
///
/// Not measured: chrome/browser/ui/views/find_bar_view.cc makes the field that finds
/// words in the page a search field. If it were none, Return there would be refused.
pub fn is_other_field(subrole: &str, in_toolbar: bool, in_panel: bool) -> bool {
    in_panel || subrole == "AXSearchField" && !in_toolbar
}
/// What a reading tells of a field of Chrome itself. The address bar completes what is
/// typed from the history, so what it holds stays untold.
pub fn told(value: Option<String>, role: &str, is_other: impl FnOnce() -> bool) -> Option<String> {
    value.filter(|_| !is_field(role) || is_other())
}
pub fn is_field(role: &str) -> bool {
    matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox")
}
/// Whether a toolbar of Chrome itself is another one than that of the address bar,
/// which is the one with the bookmarks. Its name depends on the language.
///
/// Not measured: chrome/browser/ui/views/bookmarks/bookmark_bar_view.cc makes it a
/// toolbar. If it were none, the names of bookmarks would be told.
pub fn holds_bookmarks(toolbar: &impl Node) -> bool {
    let mut level = toolbar.inner();
    for _ in 0..3 {
        if level.iter().any(|n| is_field(&n.role())) {
            return false;
        }
        level = level.iter().flat_map(Node::inner).collect();
    }
    true
}

/// Keeps out of a reading what the user has not allowed.
pub struct Filter<'a, N> {
    pages: Pages<'a>,
    /// The addresses of those that may not be.
    refused: Vec<Option<String>>,
    /// Their site, or that it is a file, and themselves.
    pub frames: Vec<(String, N)>,
    asks: bool,
    /// See `needs_page`.
    pub needs_page: bool,
    /// The window is a panel for files, whose lists are no suggestions.
    pub in_panel: bool,
    /// What may be the infobars. Whether it is, is only known with all pages.
    infobars: Vec<N>,
    /// All pages, also those that may not be read.
    shown: Vec<N>,
    /// The pages themselves, without frames.
    pub tops: Vec<N>,
    /// What may be the suggestions of the address bar.
    pub lists: Vec<N>,
    /// The page of a new tab was left out.
    pub new_tab: bool,
    /// With where each of them is.
    read: Vec<(N, Within)>,
    /// See `address_in`.
    outer: Option<String>,
}
impl<'a, N: Node> Filter<'a, N> {
    pub fn new(pages: Pages<'a>) -> Self {
        Filter {
            pages,
            refused: vec![],
            frames: vec![],
            asks: false,
            needs_page: true,
            in_panel: false,
            infobars: vec![],
            shown: vec![],
            tops: vec![],
            lists: vec![],
            new_tab: false,
            read: vec![],
            outer: None,
        }
    }
    /// Where that is which is in it. `at`: where it is itself. `Err`: it is left out.
    pub fn enter(&mut self, node: N, role: &str, at: Within) -> Result<(N, Within), ()> {
        let in_page = at.is_page();
        if !in_page && self.outer.is_none() && role == "AXGroup" {
            self.outer = node.address();
        }
        let address = match role {
            "AXWebArea" if in_page => Some(node.address()),
            "AXWebArea" => Some(address_in(&node, self.outer.as_deref())),
            // Measured: a frame with the role "presentation" or "none".
            "AXGroup" if in_page => node.address().map(Some),
            _ => None,
        };
        let Some(address) = address else {
            // The suggestions are the only list Chrome itself shows in the window
            // (omnibox_popup_view_views.cc, not measured).
            if !in_page && role == "AXList" && !self.in_panel {
                self.lists.push(node);
                return Err(());
            }
            if !in_page && is_question(&node, role) {
                self.asks |= !only_tells(&node);
                return Err(());
            }
            if !in_page && is_infobars(&node, role) {
                self.infobars.push(node);
                return Err(());
            }
            return Ok((node, at));
        };
        let kind = address.as_deref().map(shown);
        if !in_page && !matches!(kind, Some(Shown::Suggestions)) {
            self.shown.push(node.clone());
        }
        if let Some(inside) = at.enter(address.as_deref(), self.pages) {
            if !in_page {
                self.tops.push(node.clone());
            }
            self.read.push((node.clone(), at));
            return Ok((node, inside));
        }
        match kind {
            Some(Shown::Page(Source::Site(site))) if in_page => {
                self.frames.push((site.to_string(), node));
            }
            Some(Shown::Page(Source::File(file))) if in_page => {
                self.frames.push((file.kind().into(), node));
            }
            _ if in_page => self.frames.push(("unknown".into(), node)),
            Some(Shown::Suggestions) => self.lists.push(node),
            Some(Shown::Empty) => self.new_tab = true,
            _ => self.refused.push(address),
        }
        Err(())
    }
    /// Why nothing of this reading may be told. The pages may have changed since.
    pub fn problem(&self) -> Option<String> {
        if let Some(address) = self.refused.first() {
            return Some(refusal(address.as_deref()));
        }
        self.read.iter().find_map(|(node, at)| {
            let address = node.address();
            let left = at.enter(address.as_deref(), self.pages).is_none();
            left.then(|| refusal(address.as_deref()))
        })
    }
    /// Whether a question is open. Once everything was entered.
    pub fn asks(&self) -> bool {
        // As in `view_of`, a window of its own asks something without a page.
        let is_own = !self.needs_page && self.shown.is_empty() && !self.infobars.is_empty();
        self.asks || is_own || asks_something(&self.infobars, &self.shown)
    }
    /// The texts of the infobars. Once everything was entered. Their buttons are for the
    /// user, as one of them ends the debugging.
    pub fn told(&self) -> Vec<N> {
        let mut texts = Vec::new();
        if self.asks() || self.shown.is_empty() {
            return texts;
        }
        let mut queue: std::collections::VecDeque<N> =
            self.infobars.iter().flat_map(Node::inner).collect();
        for _ in 0..MOST {
            let Some(node) = queue.pop_front() else {
                break;
            };
            match &*node.role() {
                "AXStaticText" => texts.push(node),
                "AXGroup" => queue.extend(node.inner()),
                _ => {}
            }
        }
        texts
    }
    /// A PDF has not described all of itself yet. Once everything was entered. Measured:
    /// first its page only holds an empty group, then the viewer comes, and last the paper
    /// with its sheets. All of that stops where it is while other windows cover this one.
    /// `is_cut`: not everything was, so a paper may be missing here only.
    pub fn is_unfinished(&self, is_cut: bool) -> bool {
        let of = |place: Within| {
            let read = self.read.iter().filter(move |(node, at)| {
                at.enter(node.address().as_deref(), self.pages) == Some(place)
            });
            read.map(|(node, _)| node)
        };
        self.tops.iter().any(holds_nothing_yet)
            || !is_cut && of(Within::Viewer).count() > of(Within::Paper).count()
            || of(Within::Paper).any(|paper| !has_sheet(paper))
    }
    /// No page at all, which is so for a moment while another one opens.
    pub fn is_empty(&self) -> bool {
        self.tops.is_empty() && !self.new_tab
    }
}
/// Whether a page only has a place for something that fills it, such as the viewer of a
/// PDF. Chrome gives groups that stay empty a subrole.
fn holds_nothing_yet<N: Node>(page: &N) -> bool {
    const NEAR: f64 = 2.0;
    let Some(whole) = page.place() else {
        return false;
    };
    let mut waits = false;
    let mut queue = std::collections::VecDeque::from(page.inner());
    for _ in 0..MOST {
        let Some(node) = queue.pop_front() else {
            return waits;
        };
        if node.role() != "AXGroup" || node.address().is_some() {
            return false;
        }
        let inner = node.inner();
        waits |= inner.is_empty()
            && node.subrole().is_empty()
            && node
                .place()
                .is_some_and(|p| (p.w - whole.w).abs() <= NEAR && (p.h - whole.h).abs() <= NEAR);
        queue.extend(inner);
    }
    false
}
/// Whether something of the sheet in view of a PDF is there.
fn has_sheet<N: Node>(paper: &N) -> bool {
    let mut queue = std::collections::VecDeque::from([paper.clone()]);
    for _ in 0..MOST {
        let Some(node) = queue.pop_front() else {
            return false;
        };
        let inner = node.inner();
        if let Some(sheets) = Sheets::of(&node.name(), &inner) {
            return match sheets.in_view {
                // One that others follow has come to its end, and may be blank.
                Some(i) => i + 1 < sheets.first + sheets.count || !inner[i].inner().is_empty(),
                // It is one of those still to come.
                None if sheets.count < sheets.total && paper.place().is_some() => false,
                // The whole PDF is out of view, such as in a frame further down.
                None => inner[sheets.first..][..sheets.count]
                    .iter()
                    .any(|n| !n.inner().is_empty()),
            };
        }
        queue.extend(inner);
    }
    true
}
/// The sheets of a PDF, as far as Chrome has described them. Measured: it does so one after
/// the other, between five and twenty in a second, so a long PDF takes a while.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheets {
    /// The place of the first one among what is beside it.
    pub first: usize,
    /// How many there are by now.
    pub count: usize,
    /// How many the PDF has.
    pub total: usize,
    /// The place of the first one that is to be seen.
    pub in_view: Option<usize>,
}
impl Sheets {
    /// With more than these not everything is read, so it begins with the one in view.
    const FEW: usize = 10;
    /// `name` and `inner`: of the group that may hold them. Its name has the number of all
    /// in it, in every language.
    pub fn of<N: Node>(name: &str, inner: &[N]) -> Option<Self> {
        let is_sheet = |n: &N| n.role() == "AXGroup" && n.subrole() == "AXLandmarkRegion";
        let first = inner.iter().position(is_sheet)?;
        let count = inner[first..].iter().take_while(|n| is_sheet(n)).count();
        let sheets = &inner[first..first + count];
        // Measured: those above the view have a height of 1 and those below it none, and
        // `place` gives nothing for either.
        let is_seen = |n: &N| n.place().is_some();
        let digits: String = name.chars().filter(char::is_ascii_digit).collect();
        Some(Sheets {
            first,
            count,
            total: digits.parse().unwrap_or(0).max(count),
            in_view: sheets.iter().position(is_seen).map(|i| first + i),
        })
    }
    /// Those before the one in view, if they are read last.
    pub fn later(&self) -> std::ops::Range<usize> {
        match self.in_view {
            Some(seen) if self.total > Self::FEW => self.first..seen,
            _ => 0..0,
        }
    }
}
/// Whether a text of Chrome itself tells the title of a tab. Tabs add to it what
/// they do, and a preview cuts it.
pub fn is_of_tab(text: &str, tab: &str) -> bool {
    let text = text.trim().trim_end_matches('…');
    !text.is_empty() && (tab.starts_with(text) || text.contains(tab.trim()))
}

/// Where the pages of a window are on the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Areas {
    pub pages: Vec<Rect>,
    /// The frames in them that may not be used, as far as they are to be seen.
    pub frames: Vec<Rect>,
    /// There are no more of those.
    pub is_all: bool,
    /// Suggestions of the address bar are open.
    pub suggests: bool,
    /// There is a new tab, whose page is not one of `pages`.
    pub new_tab: bool,
    /// What may be a frame that is not told as one. `None`: it was not looked for.
    pub closed: Option<Vec<Closed>>,
}
/// Something of a page that has nothing in it. Measured: a frame with the role "button"
/// is told as a button only, but a point in it reaches its page. So may be one with a role
/// that is told as a text or a group, such as "option" or "math", which is not measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    role: String,
    place: Rect,
}
impl Closed {
    /// Every one takes a moment, and a page has many icons and short labels. So those are
    /// left out where hardly more than a few words fit, whatever their shape is.
    const SMALL: f64 = 4000.0;
    fn of<N: Node>(node: &N, role: &str) -> Option<Self> {
        let place = node.place()?;
        (place.w * place.h > Self::SMALL).then(|| Closed {
            role: role.into(),
            place,
        })
    }
    /// Why there is no picture with it.
    fn undecided(&self) -> String {
        let (role, Rect { w, h, .. }) = (self.role.trim_start_matches("AX"), self.place);
        format!("Something in the page could not be told from a frame of another site, as a point in its middle reached something else: {role}, {w:.0} x {h:.0} points. So no picture was made.")
    }
}
/// Looks into those by a point, before and after a picture shows them. `at`: what the
/// window has there.
fn look_into(
    closed: &[(Closed, Rect)],
    pages: Pages,
    at: &dyn Fn((f64, f64)) -> Option<Element>,
    until: Instant,
) -> Result<(), String> {
    for (closed, in_sight) in closed {
        if Instant::now() >= until {
            return Err(UNDECIDED.into());
        }
        let look = || {
            let now = at(in_sight.center());
            let around = now.as_ref().map_or(&[][..], |now| &now.around);
            match may_reach(around, pages) {
                true => Ok(now),
                false => Err(FRAME_IN_PICTURE.to_string()),
            }
        };
        // The middle of a text is often a gap between two lines or a link in it.
        if closed.role == "AXStaticText" {
            look()?;
            continue;
        }
        // As in `Web::hit`: the first answer may be an old one, so two have to agree.
        let (mut last, mut is_firm) = (None, false);
        for _ in 0..5 {
            if Instant::now() >= until {
                break;
            }
            let now = look()?.ok_or_else(|| closed.undecided())?;
            is_firm = last.as_ref() == Some(&now);
            last = Some(now);
            if is_firm {
                break;
            }
            sleep(Duration::from_millis(30));
        }
        // Something else may lie over the middle of a frame.
        let is_itself = last.is_some_and(|l| {
            let is_same = l.role == closed.role && l.place == Some(closed.place);
            is_same && l.is_whole && !l.around.is_empty()
        });
        if !is_firm || !is_itself {
            return Err(closed.undecided());
        }
    }
    Ok(())
}

/// What a picture of a window would show.
#[derive(Debug, PartialEq)]
pub struct Sight {
    window: Rect,
    /// The parts of it that may be shown.
    shown: Vec<Rect>,
    /// See `Areas::closed_in_sight`.
    closed: Vec<(Closed, Rect)>,
}
impl Sight {
    /// `asks`: a question is open there.
    pub fn of(areas: &Areas, asks: bool, window: Rect) -> Result<Self, String> {
        Ok(Sight {
            window,
            shown: areas.for_picture(asks, &window)?,
            closed: areas.closed_in_sight(&window),
        })
    }
}
/// Takes a picture if nothing in it belongs to a page that may not be used. That may
/// change meanwhile, so everything is looked at once more behind it.
///
/// Measured: a few seconds after the last work in a tab the bar about the debugging glides
/// away, and the page with it. So with a change all of this is done anew for a moment, and
/// only a picture without one is given.
pub fn picture<T>(
    pages: Pages,
    at: &dyn Fn((f64, f64)) -> Option<Element>,
    sight: impl Fn() -> Result<Sight, String>,
    take: impl Fn(&[Rect]) -> Result<T, String>,
) -> Result<T, String> {
    const MOST: Duration = Duration::from_millis(1500);
    const AGAIN: Duration = Duration::from_millis(1000);
    let until = Instant::now() + AGAIN;
    loop {
        let before = sight()?;
        let look = || look_into(&before.closed, pages, at, Instant::now() + MOST);
        let picture = look().and_then(|()| {
            let picture = take(&before.shown)?;
            look().map(|()| picture)
        });
        let is_same = match (sight(), &picture) {
            (Ok(now), _) => now == before,
            // What was wrong first is told.
            (Err(_), Err(_)) => true,
            (Err(why), Ok(_)) => return Err(why),
        };
        match picture {
            result if is_same => return result,
            result if Instant::now() >= until => return result.and(Err(CHANGED.into())),
            _ => sleep(Duration::from_millis(60)),
        }
    }
}

impl Areas {
    /// Looks through a window. It reads nothing else, so it gets further in a large page
    /// than a whole reading. `closed`: also for those. `most`: the time for it, and once
    /// more for the places of the texts, which are most of a page.
    pub fn of<N: Node>(
        window: N,
        pages: Pages,
        closed: bool,
        most: Duration,
    ) -> Result<Self, String> {
        let until = Instant::now() + most;
        let mut texts = Vec::new();
        let mut filter = Filter::new(pages);
        let mut queue = std::collections::VecDeque::from([(window, Within::Chrome)]);
        let mut areas = Areas {
            is_all: true,
            closed: closed.then(Vec::new),
            ..Areas::default()
        };
        let mut visited = 0;
        while let Some((node, at)) = queue.pop_front() {
            visited += 1;
            if visited > 20_000 || Instant::now() >= until {
                areas.is_all = false;
                break;
            }
            let role = node.role();
            let Ok((node, at)) = filter.enter(node, &role, at) else {
                continue;
            };
            // In a PDF there is nothing to look for, and what covers it hides its middle.
            let may_hide = at.is_page() && at != Within::Paper;
            if role == "AXStaticText" {
                texts.extend(may_hide.then_some(node));
                continue;
            }
            let inner = node.inner();
            if let Some(closed) = areas
                .closed
                .as_mut()
                .filter(|_| may_hide && inner.is_empty())
            {
                closed.extend(Closed::of(&node, &role));
            }
            queue.extend(inner.into_iter().map(|n| (n, at)));
        }
        if let Some(closed) = &mut areas.closed {
            let until = Instant::now() + most;
            for text in texts {
                if Instant::now() >= until {
                    areas.is_all = false;
                    break;
                }
                closed.extend(Closed::of(&text, "AXStaticText"));
            }
        }
        if let Some(problem) = filter.problem() {
            return Err(problem);
        }
        areas.pages = filter.tops.iter().filter_map(Node::place).collect();
        let frames = filter.frames.iter();
        areas.frames = frames.filter_map(|(_, f)| f.place()).collect();
        // Not measured: Chrome keeps them ready, so they count only with a size.
        let mut lists = filter.lists.iter().filter_map(Node::place);
        areas.suggests = lists.any(|r| r.w > 1.0 && r.h > 1.0);
        areas.new_tab = filter.new_tab;
        Ok(areas)
    }
    /// Those that a picture of the window would show, with the parts of them in sight.
    fn closed_in_sight(&self, window: &Rect) -> Vec<(Closed, Rect)> {
        let seen = self.pages.iter().filter_map(|p| p.common(window));
        let seen: Vec<Rect> = seen.collect();
        let parts = |c: &Closed| {
            let parts = seen.iter().filter_map(|s| c.place.common(s));
            parts.map(|p| (c.clone(), p)).collect::<Vec<_>>()
        };
        self.closed.iter().flatten().flat_map(parts).collect()
    }
    /// The parts of the window that a picture of it may show.
    fn for_picture(&self, asks: bool, window: &Rect) -> Result<Vec<Rect>, String> {
        let in_view = |all: &[Rect]| -> Vec<Rect> {
            all.iter().filter(|r| r.overlaps(window)).copied().collect()
        };
        let pages = in_view(&self.pages);
        if asks {
            return Err(QUESTION.into());
        }
        if self.suggests {
            return Err("Suggestions of the address bar are open, so no picture was made. Escape closes them.".into());
        }
        if !in_view(&self.frames).is_empty() {
            return Err(FRAME_IN_PICTURE.into());
        }
        if self.closed.is_none() {
            return Err(UNDECIDED.into());
        }
        if !self.is_all {
            return Err("This page is too large to look through for frames of other sites, so no picture was made.".into());
        }
        match pages.is_empty() {
            true if self.new_tab => Err(NEW_TAB.into()),
            true => Err("The window shows no page, so no picture was made.".into()),
            false => Ok(pages),
        }
    }
}

// --------------------------------------------------------------------- steps

/// What is at a point or has the keyboard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub role: String,
    pub name: String,
    /// What a text field holds.
    pub text: Option<String>,
    /// The addresses of the frames and the page it is in, from inside to outside.
    pub around: Vec<Option<String>>,
    /// The address that Chrome gives to what holds the page and the bars. While a page
    /// loads it is still the one before (browser_view.cc), so it only counts for the bars.
    pub outside: Vec<Option<String>>,
    /// Where it and its page are on the screen. Only told for a point.
    pub place: Option<Rect>,
    pub page: Option<Rect>,
    /// In a list of Chrome itself.
    pub in_list: bool,
    /// In a message or a question of Chrome itself.
    pub in_dialog: bool,
    /// A field of Chrome itself that is not the address bar, see `is_other_field`.
    pub is_other: bool,
    /// The name is that of a bookmark.
    pub is_bookmark: bool,
    /// Everything around it is known, up to the window.
    pub is_whole: bool,
    /// It is in a panel for files.
    pub panel: Option<Part>,
    /// It is the button there that gives the files to the page.
    pub chooses: bool,
    /// The address of the file or folder in the row at that point.
    pub item: Option<String>,
}

/// What is chosen in a panel for files.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    Files(Vec<File>),
    /// The name to save as, and the folder as the panel calls it.
    Save(String, String),
    /// It could not be read.
    Unknown,
}
impl Picked {
    /// `addresses`: of every chosen row. `None`: one that does not tell it.
    pub fn of(addresses: &[Option<String>]) -> Self {
        let files = addresses
            .iter()
            .map(|a| File::of(a.as_deref()?).map(File::followed));
        match files.collect::<Option<Vec<_>>>() {
            Some(mut files) if !files.is_empty() => {
                // Beside a file, columns also have the folders it is in chosen.
                let all = files.clone();
                files.retain(|f| !all.iter().any(|other| f.holds(other)));
                Picked::Files(files)
            }
            _ => Picked::Unknown,
        }
    }
    /// The user is asked about these also with the questions switched off.
    pub(super) fn needs_a_yes(&self) -> bool {
        matches!(self, Picked::Files(files) if files.iter().any(File::may_be_hidden))
    }
}

/// Collects the addresses around something, from inside to outside.
#[derive(Default)]
pub struct Around {
    all: Vec<Option<String>>,
    /// How many of them are in a page or are one.
    in_pages: usize,
}
impl Around {
    pub fn add(&mut self, role: &str, address: impl FnOnce() -> Option<String>) {
        match role {
            "AXWebArea" => {
                self.all.push(address());
                self.in_pages = self.all.len();
            }
            // A frame can be one, see `Filter::enter`. Measured: so is what holds the
            // whole window, its bars as well, and that tells the address of the page.
            "AXGroup" => self.all.extend(address().map(Some)),
            _ => {}
        }
    }
    /// It is in no page.
    pub fn is_empty(&self) -> bool {
        self.in_pages == 0
    }
    /// Those up to the page itself, and those further out.
    pub fn addresses(mut self) -> (Vec<Option<String>>, Vec<Option<String>>) {
        let outside = self.all.split_off(self.in_pages);
        (self.all, outside)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Return,
    Space,
    Other,
}
/// When the question before the steps has been about this Return, see `policy`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Covered {
    Always,
    /// When something was typed before it, or a text had the focus.
    AfterText,
    Never,
}
/// What a key or a text does to a control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pressed {
    does: Does,
    /// It may go to the address bar.
    in_bar: bool,
    /// The focus may go elsewhere.
    leaves: bool,
    /// In a panel for files it may give what is chosen to the page.
    chooses: bool,
    covered: Covered,
}
impl Pressed {
    pub fn of_text(text: &str) -> Self {
        let spaced = text.contains(|c: char| c.is_whitespace() && !matches!(c, '\n' | '\t'));
        Pressed {
            does: match text {
                t if t.contains('\n') => Does::Return,
                _ if spaced => Does::Space,
                _ => Does::Other,
            },
            // A tab goes to a button of the suggestions, and an @ begins a keyword.
            in_bar: !text.contains('\t') && !text.trim_start().starts_with('@'),
            leaves: text.contains(['\n', '\t']),
            // In a list a space is a key.
            chooses: text.contains('\n') || spaced,
            covered: Covered::Always,
        }
    }
    pub fn of_keys(keys: &[Named]) -> Self {
        use Named::*;
        let (does, covered) = match keys.last() {
            Some(Return) if keys.len() > 1 => (Does::Return, Covered::Always),
            Some(Return) => (Does::Return, Covered::AfterText),
            Some(Space) => (Does::Space, Covered::Never),
            // macOS makes a Return of these (StandardKeyBinding.dict).
            Some(Char('m' | 'j' | 'o')) if keys.contains(&Control) => {
                (Does::Return, Covered::Never)
            }
            _ => (Does::Other, Covered::Never),
        };
        Pressed {
            does,
            // Others choose a suggestion, press its buttons, delete it or complete the
            // address (chrome/browser/ui/views/omnibox/omnibox_view_views.cc).
            in_bar: matches!(
                keys,
                [Return | Escape | Left | Right | Home | End | Backspace | Delete]
                    | [Command, Char('a')]
            ),
            leaves: true,
            chooses: does != Does::Other
                || keys.contains(&Command) && matches!(keys.last(), Some(Char('o') | Down)),
            covered,
        }
    }
}
/// How much of a text is sent at once. No part begins with an @, which only counts
/// at the beginning of the whole text.
pub fn cut(text: &str) -> usize {
    const MOST: usize = 20;
    let ends = text.char_indices().skip(1).take(MOST);
    let ends = ends.filter(|(_, next)| *next != '@').map(|(i, _)| i);
    match text.chars().count() > MOST {
        true => ends.last().unwrap_or(text.len()),
        false => text.len(),
    }
}
/// A text with every line break and tab on its own, as those are decided about
/// separately.
pub fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    for line in text.split_inclusive(['\n', '\t']) {
        let plain = line.trim_end_matches(['\n', '\t']);
        pieces.extend([plain, &line[plain.len()..]]);
    }
    pieces.retain(|p| !p.is_empty());
    pieces
}
impl Element {
    pub fn is_address_bar(&self) -> bool {
        self.around.is_empty() && self.text.is_some() && !self.is_other
    }
    /// Two clicks only go into it. One with a dot may be a document that is a folder.
    fn is_plain_folder(&self) -> bool {
        let folder = self.item.as_deref().and_then(File::of);
        folder.is_some_and(|f| f.parts().2 && !f.parts().1.contains('.'))
    }
    /// It is a tab or a bookmark, whose name is not told.
    fn is_private(&self) -> bool {
        self.around.is_empty() && (self.role == "AXRadioButton" || self.is_bookmark)
    }
    /// The same control. What a field holds only matters in the address bar, and the page
    /// behind that may go on meanwhile.
    fn is(&self, other: &Element) -> bool {
        let plain = |e: &Element| Element {
            text: match self.is_address_bar() {
                true => e.text.clone(),
                false => e.text.as_ref().map(|_| String::new()),
            },
            outside: vec![],
            ..e.clone()
        };
        plain(self) == plain(other)
    }
}

/// A point that may be used. Whatever sends something to a point takes one, so that
/// none can be sent without the check.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    at: (f64, f64),
    is_private: bool,
}
impl Spot {
    /// In another application than Chrome.
    pub fn elsewhere(at: (f64, f64)) -> Self {
        Spot {
            at,
            is_private: false,
        }
    }
    pub fn at(&self) -> (f64, f64) {
        self.at
    }
    /// It is on a tab or a bookmark, whose name is not told.
    pub fn is_private(&self) -> bool {
        self.is_private
    }
}

/// A click that may be done, once the user has said yes to `wish`.
pub struct Aim {
    pub spot: Spot,
    element: Element,
    pub wish: Option<Wish>,
    twice: bool,
}

impl Aim {
    /// What is in the row there.
    pub fn named(&self) -> Picked {
        Picked::of(std::slice::from_ref(&self.element.item))
    }
    pub fn is_in_panel(&self) -> bool {
        self.element.panel == Some(Part::Itself)
    }
}

/// What needs a yes in the middle of the steps.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Return with this text in the address bar. `behind`: of a window that is not
    /// the one in front.
    Open { text: String, behind: bool },
    /// Return in the field with this name.
    Return(String),
    /// A key that presses the control with this name.
    Press(String),
    /// Whatever gives the files of a panel to the page, and to which sites.
    Choose(Picked, Vec<String>),
}
pub type Asks<'a> = &'a dyn Fn(&Wish) -> Result<(), String>;

pub fn grant(allowed: &mut Allowed, ask: &Ask, app: &str, wish: &Wish) -> Result<(), String> {
    let ticket = allowed.ticket;
    let ((header, message), refused) = match wish {
        Wish::Open { text, behind } => match typed(text)? {
            Typed::Address(url) => {
                let site = Site::from(&url);
                // What stands before a space may be a keyword. Behind other windows one
                // may have been left in the bar: not measured that the keys which
                // `Web::fill_bar` sends against that arrive there.
                let may_differ = *behind || text.trim().contains(char::is_whitespace);
                if !allowed.may(&site) {
                    let plain = ask.clone();
                    let ask: Ask =
                        Arc::new(move |header, message, ticket, is_over| match may_differ {
                            true => {
                                let (header, message) =
                                    with_keyword((header.into(), message.into()), true, turkish());
                                plain(&header, &message, ticket, is_over)
                            }
                            false => plain(header, message, ticket, is_over),
                        });
                    let mut dialogs = Dialogs::new(ask, ticket);
                    return allowed.site(&site, || dialogs.site(&site, Some(url.as_str())));
                }
                // The question before the steps leaves this one out, see `Step::Open`.
                let question = address_question(url.as_str(), turkish());
                let question = match may_differ {
                    true => with_keyword(question, true, turkish()),
                    false => question,
                };
                (question, "The user did not allow this address.")
            }
            Typed::Search(words) => (
                with_keyword(search_question(&words, turkish()), false, turkish()),
                "The user did not allow this search.",
            ),
        },
        Wish::Return(name) => (
            return_question(app, name, turkish()),
            "The user did not allow this action.",
        ),
        Wish::Press(name) => (
            action_question(app, name, turkish()),
            "The user did not allow this action.",
        ),
        Wish::Choose(chosen, sites) => (
            choose_question(chosen, sites, turkish()),
            "The user did not allow this file. The window for files is still open.",
        ),
    };
    let is_hidden = matches!(wish, Wish::Choose(chosen, _) if chosen.needs_a_yes());
    if (allowed.all && !is_hidden) || allowed.hears(|| ask(&header, &message, ticket, &|| false))? {
        return Ok(());
    }
    Err(refused.into())
}

/// A keyword of a site or an extension at the beginning takes the rest of the text.
fn with_keyword(question: (String, String), is_address: bool, turkish: bool) -> (String, String) {
    let (header, message) = question;
    let more = match (is_address, turkish) {
        (true, true) => "Adres çubuğunda önünde bir sitenin ya da eklentinin anahtar kelimesi varsa bu metin oraya gider.",
        (true, false) => "If the keyword of a site or an extension stands before it in the address bar, the text goes there instead.",
        (false, true) => "Önlerinde bir sitenin ya da eklentinin anahtar kelimesi varsa oraya gider.",
        (false, false) => "If the keyword of a site or an extension stands before them, they go there instead.",
    };
    (header, format!("{message}\n\n{more}"))
}

/// Every Return that comes right behind the filling of one field, and the name of that.
/// If it is the address bar, the user is only asked when the Return comes, with the
/// address or the words.
fn opens(steps: &[Step]) -> Vec<(usize, &str)> {
    let (mut found, mut filled) = (Vec::new(), None);
    for (i, step) in steps.iter().enumerate() {
        match step {
            Step::Fill(fields) => {
                filled = match &fields.0[..] {
                    [(name, _)] => Some(&**name),
                    _ => None,
                }
            }
            // As in `Web::before`.
            Step::WaitText(_) | Step::WaitMs(_) => {}
            Step::Key(k) if keys::parse(k).is_ok_and(|k| k == [Named::Return]) => {
                found.extend(filled.take().map(|name| (i, name)));
            }
            _ => filled = None,
        }
    }
    found
}
/// Whether a name surely means the address bar. `fields`: the names of those that are in
/// no page, and whether it is that one.
pub fn means_bar(fields: &[(String, bool)], name: &str) -> bool {
    let names: Vec<&str> = fields.iter().map(|(name, _)| &**name).collect();
    pick_index(&names, name).is_ok_and(|i| fields[i].1)
}
/// While a question is open, steps can only wait for the answer. Anything else is refused
/// before the user is asked about it.
fn is_refused_now(view: &View, steps: Option<&[Step]>) -> bool {
    let waits = |step: &Step| matches!(step, Step::WaitText(_) | Step::WaitMs(_));
    let first = steps.and_then(<[Step]>::first);
    view.asks && (view.pages.is_empty() || first.is_some_and(|step| !waits(step)))
}
/// Comes before anything is done in a window, and before the question about the steps.
/// The answer is the steps, with those marked that this leaves out. `is_bar`: whether a
/// name surely means the address bar.
pub fn allow(
    allowed: &mut Allowed,
    ask: &Ask,
    bundle: &str,
    view: &View,
    mut steps: Option<Vec<Step>>,
    is_bar: impl Fn(&str) -> bool,
) -> Result<Option<Vec<Step>>, String> {
    if is_refused_now(view, steps.as_deref()) {
        return Err(QUESTION.into());
    }
    allow_sites(allowed, ask, bundle, &view.pages)?;
    if let Some(steps) = &mut steps {
        let opens = opens(steps).into_iter();
        let opens = opens.filter(|(_, name)| is_bar(name)).map(|(i, _)| i);
        for i in opens.collect::<Vec<_>>() {
            steps[i] = Step::Open;
        }
        if view.panel {
            // What Return does there is only known when it comes.
            for step in steps.iter_mut() {
                let is_return = |k: &str| keys::parse(k).is_ok_and(|k| k == [Named::Return]);
                if matches!(step, Step::Key(k) if is_return(k)) {
                    *step = Step::Open;
                }
            }
        }
    }
    Ok(steps)
}

/// What this call has filled into the address bar, as long as nothing else was done.
#[derive(Default)]
pub struct Filled {
    text: RefCell<Option<String>>,
    /// The step that is running is a Return right behind it.
    opens: RefCell<Option<String>>,
}
/// What `Web::fill_bar` sends.
pub enum Input<'a> {
    Key(&'a str),
    Text(&'a str),
}

/// The window of Chrome that a call works with.
pub struct Web<'a> {
    pub pages: Pages<'a>,
    pub asks: Asks<'a>,
    pub view: &'a dyn Fn() -> View,
    pub focus: &'a dyn Fn() -> Option<Element>,
    /// What the window has at a point of the screen.
    pub at: &'a dyn Fn((f64, f64)) -> Option<Element>,
    pub areas: &'a dyn Fn() -> Result<Areas, String>,
    /// The window is not the one in front, so keys are sent right to it.
    pub behind: Cell<bool>,
    /// Something was typed, or a text had the focus from the beginning.
    pub typed: Cell<bool>,
    /// The question before the steps has left out the one that is running.
    pub unasked: Cell<bool>,
    pub filled: Filled,
    /// The focus may still be moving.
    pub moves: Cell<bool>,
    /// What had the keyboard when it was last decided about a key or a text.
    pub begun: RefCell<Option<Element>>,
    /// What is chosen in the panel for files.
    pub chosen: &'a dyn Fn() -> Picked,
    /// What the user is asked about a panel for files with the present key.
    pub choice: RefCell<Option<Wish>>,
    /// The last click in a panel for files. Two quick ones may count as a double click.
    pub clicked: Cell<Option<Instant>>,
}
impl Web<'_> {
    /// Whether the window shows what the user has allowed. `true`: a question is open
    /// there. An error tells whether it may only be there while a page is loading.
    fn now(&self) -> Result<bool, (String, bool)> {
        let view = (self.view)();
        // Nothing goes to the page of a new tab, see `may_use`, but the address bar of
        // that window can be filled.
        let is_fine = |a: Option<&str>| is_new_tab(a) || (self.pages)(a);
        let left = view.pages.iter().find(|a| !is_fine(a.as_deref()));
        let problem = match left {
            Some(address) => refusal(address.as_deref()),
            // The question may be a window of its own.
            None if view.pages.is_empty() && view.asks => return Ok(true),
            None if view.pages.is_empty() => NO_ADDRESS.into(),
            None => return Ok(view.asks),
        };
        let loads = matches!(left, None | Some(None))
            || left.is_some_and(|a| a.as_deref() == Some("about:blank"));
        Err((problem, loads))
    }
    /// A reading has failed only because a page is still loading.
    pub fn loads(&self) -> bool {
        !matches!(self.now(), Err((_, false)))
    }
    /// Whether the window still shows what the user has allowed. `true`: a question
    /// is open there.
    pub fn page(&self) -> Result<bool, String> {
        let until = Instant::now() + LOADS;
        loop {
            match self.now() {
                Ok(asks) => return Ok(asks),
                Err((problem, loads)) if !loads || Instant::now() > until => return Err(problem),
                Err(_) => sleep(Duration::from_millis(40)),
            }
        }
    }
    /// The same before something is sent.
    pub fn free(&self) -> Result<(), String> {
        match self.page()? {
            true => Err(QUESTION.into()),
            false => Ok(()),
        }
    }
    /// Comes before every step.
    pub fn before(&self, step: &Step) -> Result<(), String> {
        self.moves.set(true);
        let filled = self.filled.text.take();
        self.filled.opens.replace(None);
        self.unasked.set(matches!(step, Step::Open));
        match step {
            Step::WaitText(_) | Step::WaitMs(_) => drop(self.filled.text.replace(filled)),
            Step::Open => drop(self.filled.opens.replace(filled)),
            Step::Key(k) if keys::parse(k).is_ok_and(|k| k == [Named::Return]) => {
                self.filled.opens.replace(filled);
            }
            _ => {}
        }
        match step {
            // It waits for the page itself, and longer.
            Step::WaitText(_) => match self.now() {
                Err((problem, false)) => return Err(problem),
                _ => return Ok(()),
            },
            Step::WaitMs(_) => return self.page().map(|_| ()),
            _ => self.free()?,
        }
        if matches!(step, Step::Type(_) | Step::TypeRing(_) | Step::Fill(_)) {
            self.typed.set(true);
        }
        Ok(())
    }

    fn may_use(&self, element: &Element) -> Result<(), String> {
        if element.in_dialog {
            return Err(MESSAGE.into());
        }
        let is_popup =
            |a: &Option<String>| matches!(a.as_deref().map(shown), Some(Shown::Suggestions));
        if element.in_list && element.around.is_empty() || element.around.iter().any(is_popup) {
            return Err(SUGGESTION.into());
        }
        if element
            .around
            .last()
            .is_some_and(|a| is_new_tab(a.as_deref()))
        {
            return Err(NEW_TAB.into());
        }
        if !may_reach(&element.around, self.pages) {
            return Err(FRAME.into());
        }
        let is_fine = |a: Option<&str>| is_new_tab(a) || (self.pages)(a);
        if element.around.is_empty() && !element.outside.iter().all(|a| is_fine(a.as_deref())) {
            return Err(OLD_BARS.into());
        }
        match element.is_whole {
            true => Ok(()),
            false => Err(UNKNOWN.into()),
        }
    }
    /// What `get` finds, if that may be used. The bars get a moment while a page loads.
    fn usable(&self, get: impl Fn() -> Option<Element>) -> Result<Option<Element>, String> {
        let until = Instant::now() + LOADS;
        loop {
            self.free()?;
            let Some(element) = get() else {
                return Ok(None);
            };
            match self.may_use(&element) {
                Err(e) if e == OLD_BARS && Instant::now() < until => {
                    sleep(Duration::from_millis(40));
                }
                result => return result.map(|()| Some(element)),
            }
        }
    }
    /// What is at a point, if that may be used.
    fn hit(&self, at: (f64, f64), areas: &Areas) -> Result<Element, String> {
        if areas.frames.iter().any(|r| r.contains(at)) {
            return Err(FRAME.into());
        }
        // Chrome answers at once from what it knows, and asks the page only then. Where
        // not all frames are known, only this answer counts, so it has to be a firm one.
        let look = || self.usable(|| (self.at)(at))?.ok_or(UNKNOWN.to_string());
        let mut last = look()?;
        for _ in 0..5 {
            sleep(Duration::from_millis(30));
            let now = look()?;
            let is_firm = now == last;
            last = now;
            if areas.is_all || is_firm {
                return Ok(last);
            }
        }
        Err(UNKNOWN.into())
    }
    pub fn point(&self, at: (f64, f64)) -> Result<Spot, String> {
        self.look_at(at).map(|(spot, _)| spot)
    }
    fn look_at(&self, at: (f64, f64)) -> Result<(Spot, Element), String> {
        let element = self.hit(at, &(self.areas)()?)?;
        let is_private = element.is_private();
        Ok((Spot { at, is_private }, element))
    }
    /// Whether a click may count as the second one of a double click.
    pub fn is_twice(&self, count: i64) -> bool {
        const QUICK: Duration = Duration::from_secs(1);
        let last = self.clicked.replace(Some(Instant::now()));
        count > 1 || last.is_some_and(|last| last.elapsed() < QUICK)
    }
    /// The same before a click, with what the user has to be asked before.
    pub fn aim(&self, at: (f64, f64), twice: bool) -> Result<Aim, String> {
        let (spot, element) = self.look_at(at)?;
        self.is_placed(&element)?;
        let wish = match (element.panel, element.chooses) {
            (Some(Part::Itself), true) => Some(self.choose(None)?),
            (Some(Part::Itself), false) if twice && !element.is_plain_folder() => {
                Some(self.choose(Some(&element))?)
            }
            _ => None,
        };
        Ok(Aim {
            spot,
            element,
            wish,
            twice,
        })
    }
    /// Right before press `n` of that click.
    pub fn is_still(&self, aim: &Aim, n: i64) -> Result<(), String> {
        let at = aim.spot.at;
        if aim.element.panel != Some(Part::Itself) {
            return self.point(at).map(drop);
        }
        if n == 1 {
            return self.same(&aim.wish, &self.aim(at, aim.twice)?.wish);
        }
        // The first press has changed what is chosen, and a longer look would make two
        // single clicks of it.
        let now = self.usable(|| (self.at)(at))?.ok_or(UNKNOWN)?;
        let is_it = now.item == aim.element.item && now.chooses == aim.element.chooses;
        is_it.then_some(()).ok_or_else(|| OTHER_FILES.into())
    }
    /// What the user is asked before the files of a panel go to the page. `item`: the
    /// row that is clicked twice.
    fn choose(&self, item: Option<&Element>) -> Result<Wish, String> {
        let view = (self.view)();
        let site = |address: &Option<String>| {
            let address = address.as_deref().filter(|a| (self.pages)(Some(a)))?;
            match shown(address) {
                Shown::Page(Source::Site(site)) => Some(site_shown(&site)),
                Shown::Page(Source::File(file)) => Some(file.parts().1.to_string()),
                _ => None,
            }
        };
        let sites: Option<Vec<String>> = view.pages.iter().map(site).collect();
        let sites = sites.filter(|sites| view.is_theirs && !sites.is_empty());
        let sites = sites.ok_or(NO_TAKER)?;
        let chosen = (self.chosen)();
        let chosen = match (item, chosen) {
            (None, chosen) => chosen,
            // There only that row is chosen and opened, see `ax::act_in_panel`.
            (Some(item), _) if self.behind.get() => Picked::of(std::slice::from_ref(&item.item)),
            // Two clicks on one of several open all of them.
            (Some(item), chosen) => match (Picked::of(std::slice::from_ref(&item.item)), chosen) {
                (Picked::Files(one), Picked::Files(all)) if all.contains(&one[0]) => {
                    Picked::Files(all)
                }
                (_, Picked::Save(..)) => Picked::Unknown,
                (one, _) => one,
            },
        };
        if matches!(&chosen, Picked::Files(files) if files.len() > 10) {
            return Err(TOO_MANY.into());
        }
        Ok(Wish::Choose(chosen, sites))
    }
    /// While a panel for files is in front, whatever is in no page is in the panel. One
    /// that does not tell so did not answer, and it may be the button.
    fn is_placed(&self, element: &Element) -> Result<(), String> {
        let is_known = element.panel.is_some() || !element.around.is_empty();
        match is_known || !(self.view)().panel {
            true => Ok(()),
            false => Err(UNKNOWN.into()),
        }
    }
    /// Before a control is pressed without a click.
    pub fn press(&self, element: &Element) -> Result<Option<Wish>, String> {
        self.is_placed(element)?;
        let chooses = element.panel == Some(Part::Itself) && element.chooses;
        chooses.then(|| self.choose(None)).transpose()
    }
    /// Before anything is sent after a yes. `wish`: what the question would be now.
    pub fn same(&self, agreed: &Option<Wish>, wish: &Option<Wish>) -> Result<(), String> {
        match wish == agreed {
            true => Ok(()),
            false => Err(OTHER_FILES.into()),
        }
    }
    /// The same for all points of a stroke. Asking for what is there takes long, so
    /// that is done only where the button is pressed and released. `stays`: it is
    /// released in Chrome.
    pub fn path(&self, path: &[(f64, f64)], stays: bool) -> Result<Vec<Spot>, String> {
        let (Some(first), Some(last), true) = (path.first(), path.last(), stays) else {
            return Err(DRAG.into());
        };
        // On the way nothing but the frames is known, so all of them have to be.
        let areas = (self.areas)()?;
        if !areas.is_all {
            return Err(TOO_LARGE.into());
        }
        let inside = |at: &&(f64, f64)| areas.frames.iter().any(|r| r.contains(**at));
        if path.iter().any(|at| inside(&at)) {
            return Err(FRAME.into());
        }
        let (from, to) = (self.hit(*first, &areas)?, self.hit(*last, &areas)?);
        let page = from.page.filter(|_| from.page == to.page);
        // Two pages side by side may have the same address, but not the same place.
        let page = page.filter(|_| from.around.last() == to.around.last());
        let page = page.ok_or(DRAG)?;
        // Resting on a tab on the way would show another page.
        if !path.iter().all(|at| page.contains(*at)) {
            return Err(DRAG.into());
        }
        Ok(path.iter().copied().map(Spot::elsewhere).collect())
    }

    fn focused(&self) -> Result<Element, String> {
        self.usable(self.focus)?.ok_or(UNKNOWN.into())
    }
    fn may_take(&self, element: &Element, key: Pressed) -> Result<(), String> {
        match element.is_address_bar() && !key.in_bar {
            true => Err(BAR.into()),
            false => Ok(()),
        }
    }
    /// The address bar, while it has the keyboard.
    fn bar(&self) -> Result<Option<String>, String> {
        let bar = self.usable(|| (self.focus)().filter(Element::is_address_bar))?;
        Ok(bar.and_then(|bar| bar.text))
    }
    /// What it holds once that has stayed the same for a moment.
    fn bar_holds(&self, done: impl Fn(&str) -> bool) -> Result<String, String> {
        let mut last = None;
        for _ in 0..10 {
            let now = self.bar()?;
            if now.is_some() && now == last && now.as_deref().is_some_and(&done) {
                break;
            }
            last = now;
            sleep(Duration::from_millis(40));
        }
        last.ok_or_else(|| MOVED_FOCUS.into())
    }
    /// Whether this call has just filled the address bar.
    pub fn has_filled(&self) -> bool {
        self.filled.text.borrow().is_some()
    }
    /// Fills the address bar, which has the keyboard. Only then Return may open what it
    /// holds. `send` checks and sends one thing.
    pub fn fill_bar(
        &self,
        text: &str,
        mut send: impl FnMut(Input) -> Result<(), String>,
    ) -> Result<(), String> {
        if !Pressed::of_text(text).in_bar {
            return Err(BAR.into());
        }
        // The user or an earlier call may have left a keyword there, which would take
        // the text and is not told. The first Escape closes the suggestions, the second
        // one brings back the address of the page (omnibox_edit_model.cc). Each may also
        // give the keyboard to the page, which is not to get the next one.
        for _ in 0..2 {
            if self.bar()?.is_some() {
                send(Input::Key("escape"))?;
                sleep(Duration::from_millis(40));
            }
        }
        send(Input::Key("cmd+l"))?;
        self.bar_holds(|_| true)?;
        send(Input::Key("cmd+a"))?;
        match text.is_empty() {
            true => send(Input::Key("backspace"))?,
            false => send(Input::Text(text))?,
        }
        let wanted = text.trim();
        for _ in 0..3 {
            let now = self.bar_holds(|now| now.trim() == wanted)?;
            if now.trim() == wanted {
                self.filled.text.replace(Some(wanted.into()));
                return Ok(());
            }
            if !now.trim_start().starts_with(wanted) {
                break;
            }
            // Chrome has completed it, and that part is selected.
            send(Input::Key("delete"))?;
        }
        Err(NOT_FILLED.into())
    }
    /// Decides about a key for what has the keyboard. The answer is what that is, and
    /// what the user has to be asked before.
    pub fn judge(&self, key: Pressed) -> Result<(Element, Option<Wish>), String> {
        let (element, wish) = self.decide(key)?;
        self.begun.replace(Some(element.clone()));
        Ok((element, wish))
    }
    fn decide(&self, key: Pressed) -> Result<(Element, Option<Wish>), String> {
        self.filled.text.take();
        self.choice.take();
        let mut element = self.focused()?;
        self.may_take(&element, key)?;
        if element.panel.is_some() {
            return self.decide_in_panel(element, key);
        }
        // The panel may have the keyboard although the page is told to have it.
        if key.chooses && (self.view)().panel {
            return Err(MOVED_FOCUS.into());
        }
        if key.does == Does::Other {
            self.moves.set(self.moves.get() || key.leaves);
            return Ok((element, None));
        }
        // A key before this one may still be moving the focus, and the address bar
        // completes what is typed a moment later. Within a text neither happens.
        let is_writing = |e: &Element| key.does == Does::Space && e.text.is_some();
        if self.moves.get() || !is_writing(&element) {
            let mut is_still = false;
            for _ in 0..10 {
                sleep(Duration::from_millis(40));
                let now = self.focused()?;
                is_still = now.is(&element);
                element = now;
                if is_still {
                    break;
                }
            }
            if !is_still {
                return Err(MOVED_FOCUS.into());
            }
            self.may_take(&element, key)?;
        }
        self.moves.set(key.leaves);
        if is_writing(&element) {
            return Ok((element, None));
        }
        let name = element.name.trim().to_string();
        let wish = if element.is_address_bar() {
            let text = element.text.clone().unwrap_or_default();
            if self.filled.opens.borrow().as_deref() != Some(text.trim()) {
                return Err(FILL_FIRST.into());
            }
            let behind = self.behind.get();
            Some(Wish::Open { text, behind })
        } else if self.unasked.get() && key.does == Does::Return {
            // It was taken for one in the address bar, so nobody was asked about it.
            Some(match element.text {
                Some(_) => Wish::Return(name),
                None => Wish::Press(name),
            })
        } else if element.text.is_some() {
            let is_covered = match key.covered {
                Covered::Always => true,
                Covered::AfterText => self.typed.get(),
                Covered::Never => false,
            };
            (!is_covered).then_some(Wish::Return(name))
        } else if element.role != "AXWebArea" && (name.is_empty() || policy::is_risky_name(&name)) {
            Some(Wish::Press(name))
        } else {
            None
        };
        Ok((element, wish))
    }
    /// The same in a panel for files.
    fn decide_in_panel(
        &self,
        element: Element,
        key: Pressed,
    ) -> Result<(Element, Option<Wish>), String> {
        self.moves.set(true);
        let writes = key.does == Does::Space && element.text.is_some();
        if !key.chooses || writes {
            return Ok((element, None));
        }
        // A sheet has the keyboard for a moment longer than it takes keys, and then
        // Return would go to the panel.
        for _ in 0..10 {
            sleep(Duration::from_millis(40));
            if !self.focused()?.is(&element) {
                return Err(MOVED_FOCUS.into());
            }
        }
        if element.panel == Some(Part::Sheet) {
            return Ok((element, None));
        }
        let wish = self.choose(None)?;
        self.choice.replace(Some(wish.clone()));
        Ok((element, Some(wish)))
    }
    /// Whether this text goes on into a field.
    pub fn writes(&self, text: &str) -> Result<(), String> {
        self.filled.text.take();
        let element = self.focused()?;
        if element.panel.is_some() && text.contains('\n') {
            return Err(NO_BREAK.into());
        }
        if element.text.is_none() {
            return Err(MOVED_FOCUS.into());
        }
        self.may_take(&element, Pressed::of_text(text))?;
        self.begun.replace(Some(element));
        Ok(())
    }
    /// Between two letters of a text, as a page may move the focus after any of them,
    /// also into a frame of another site. The window was looked at when it was decided
    /// about that part of the text.
    pub fn goes_on(&self) -> Result<(), String> {
        let begun = self.begun.borrow();
        let now = (self.focus)().filter(|now| self.may_use(now).is_ok());
        let is_fine = begun.is_some()
            && now.is_some_and(|now| {
                let was_bar = begun.as_ref().is_some_and(Element::is_address_bar);
                // A code often has a field for every digit.
                let may_write = now.text.is_some() || begun.as_ref().is_some_and(|b| now.is(b));
                now.is_address_bar() == was_bar && may_write
            });
        is_fine.then_some(()).ok_or_else(|| LEFT_TEXT.into())
    }
    /// Right before the key is sent. The answer of the user was for `expected`.
    pub fn still(&self, expected: &Element) -> Result<(), String> {
        if !self.focused()?.is(expected) {
            return Err(MOVED_FOCUS.into());
        }
        match self.choice.take() {
            agreed @ Some(_) => self.same(&agreed, &Some(self.choose(None)?)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ax::{describe, item_at, Item},
        stop,
    };
    use serde_json::json;
    use std::{
        cell::{Cell, RefCell},
        sync::{Arc, Mutex, MutexGuard},
    };

    const CHROME: &str = "com.google.Chrome";
    const SHOP: &str = "https://shop.example/cart";
    const BANK: &str = "https://bank.example/";
    const PAPER: &str = "file:///Users/ada/My%20files/paper.pdf";
    const PDF_VIEWER: &str = "chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai/index.html";

    fn some(addresses: &[&str]) -> Vec<Option<String>> {
        addresses.iter().map(|a| Some(a.to_string())).collect()
    }

    /// The permissions of one client, and what the user was asked.
    struct User {
        allowed: RefCell<Allowed>,
        ask: Ask,
        asked: Arc<Mutex<Vec<String>>>,
        _alone: MutexGuard<'static, ()>,
    }
    impl User {
        fn new(says: impl Fn() -> bool + Send + Sync + 'static) -> Self {
            let alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let heard = asked.clone();
            let mut allowed = Allowed::default();
            allowed.renew(stop::count());
            User {
                allowed: RefCell::new(allowed),
                ask: Arc::new(move |header, message, _, _| {
                    heard.lock().unwrap().push(format!("{header} {message}"));
                    says()
                }),
                asked,
                _alone: alone,
            }
        }
        fn that_may(address: &str) -> Self {
            let user = User::new(|| true);
            let site = Site::of(address).unwrap();
            user.allowed.borrow_mut().sites.insert(site);
            user
        }
        fn that_may_file(address: &str) -> Self {
            let user = User::new(|| true);
            let file = File::of(address).unwrap();
            user.allowed.borrow_mut().files.insert(file);
            user
        }
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
        fn grant(&self, wish: &Wish) -> Result<(), String> {
            grant(
                &mut self.allowed.borrow_mut(),
                &self.ask,
                "Google Chrome",
                wish,
            )
        }
        fn may(&self, address: Option<&str>) -> bool {
            may(&self.allowed.borrow(), address)
        }
        /// Runs something in a window that shows `view` and has the focus there, which
        /// is also what is at every point.
        fn with<T>(&self, view: &View, focus: &Element, run: impl FnOnce(&Web) -> T) -> T {
            self.within(&|| view.clone(), &|| Some(focus.clone()), &all(), run)
        }
        fn within<T>(
            &self,
            view: &dyn Fn() -> View,
            focus: &dyn Fn() -> Option<Element>,
            areas: &Areas,
            run: impl FnOnce(&Web) -> T,
        ) -> T {
            run(&Web {
                pages: &|address| self.may(address),
                asks: &|wish| self.grant(wish),
                view,
                focus,
                at: &|_| focus(),
                areas: &|| Ok(areas.clone()),
                chosen: &|| CHOSEN.with_borrow(Clone::clone),
                choice: RefCell::default(),
                clicked: Cell::default(),
                behind: Cell::new(false),
                typed: Cell::new(false),
                unasked: Cell::new(false),
                filled: Filled::default(),
                moves: Cell::new(true),
                begun: RefCell::default(),
            })
        }
    }
    fn showing(address: &str) -> View {
        View {
            pages: some(&[address]),
            ..View::default()
        }
    }
    /// A page that was looked through.
    fn all() -> Areas {
        Areas {
            is_all: true,
            closed: Some(vec![]),
            ..Areas::default()
        }
    }
    fn key(combo: &str) -> Pressed {
        Pressed::of_keys(&crate::keys::parse(combo).unwrap())
    }
    /// Sends a key as `hands` does.
    fn send(web: &Web, key: Pressed) -> Result<(), String> {
        let (element, wish) = web.judge(key)?;
        let Some(wish) = wish else {
            return Ok(());
        };
        (web.asks)(&wish)?;
        web.still(&element)
    }
    fn open(text: &str) -> Wish {
        Wish::Open {
            text: text.into(),
            behind: false,
        }
    }
    fn step(value: serde_json::Value) -> Step {
        serde_json::from_value(value).unwrap()
    }
    /// As if the call had filled the address bar and Return came next.
    fn fill(web: &Web, text: &str) {
        web.filled.text.replace(Some(text.into()));
        web.before(&Step::Open).unwrap();
    }
    fn control(role: &str, name: &str, around: &[&str]) -> Element {
        Element {
            role: role.into(),
            name: name.into(),
            around: some(around),
            is_whole: true,
            ..Element::default()
        }
    }
    /// The address bar, which is outside of every page.
    fn bar(text: &str) -> Element {
        Element {
            text: Some(text.into()),
            ..control("AXTextField", "Address and search bar", &[])
        }
    }

    /// Roles, subroles and addresses as measured in Chrome 159.
    #[derive(Clone, Default)]
    struct Fake {
        role: &'static str,
        subrole: &'static str,
        identifier: &'static str,
        address: Option<&'static str>,
        name: &'static str,
        text: &'static str,
        place: Option<Rect>,
        inner: Vec<Fake>,
        outer: Option<Box<Fake>>,
    }
    /// The identifier of what does not answer.
    const MUTE: &str = "?";
    thread_local! {
        /// In the panel for files.
        static CHOSEN: RefCell<Picked> = const { RefCell::new(Picked::Unknown) };
        /// Whose children and place were asked for.
        static ASKED: RefCell<Vec<(&'static str, &'static str)>> = const { RefCell::new(vec![]) };
    }
    impl Node for Fake {
        fn role(&self) -> String {
            self.role.into()
        }
        fn subrole(&self) -> String {
            self.subrole.into()
        }
        fn identifier(&self) -> String {
            self.identifier.into()
        }
        fn address(&self) -> Option<String> {
            self.address.map(String::from)
        }
        fn inner(&self) -> Vec<Self> {
            ASKED.with_borrow_mut(|a| a.push((self.role, "inner")));
            self.inner.clone()
        }
        fn place(&self) -> Option<Rect> {
            ASKED.with_borrow_mut(|a| a.push((self.role, "place")));
            sleep(Duration::from_millis(30 * u64::from(self.name == "slow")));
            self.place
        }
        fn name(&self) -> String {
            self.name.into()
        }
        fn text(&self) -> String {
            self.text.into()
        }
        fn outer(&self) -> Option<Self> {
            self.outer.as_deref().cloned()
        }
        fn told_identifier(&self) -> Option<String> {
            (self.identifier != MUTE).then(|| self.identifier.into())
        }
        fn is_default_in(&self, _: &Self) -> bool {
            false
        }
    }
    fn node(role: &'static str, name: &'static str, inner: Vec<Fake>) -> Fake {
        Fake {
            role,
            name,
            inner,
            ..Fake::default()
        }
    }
    fn page(address: &'static str, inner: Vec<Fake>) -> Fake {
        Fake {
            address: Some(address),
            ..node("AXWebArea", "", inner)
        }
    }
    fn dialog(subrole: &'static str) -> Fake {
        Fake {
            subrole,
            ..node(
                "AXGroup",
                "bank.example says",
                vec![node("AXButton", "OK", vec![])],
            )
        }
    }
    fn window(mut inside: Vec<Fake>) -> Fake {
        let tabs = vec![
            node("AXRadioButton", "Cart", vec![]),
            node("AXRadioButton", "My bank account", vec![]),
        ];
        let bar = node("AXTextField", "Address and search bar", vec![]);
        inside.push(node("AXToolbar", "", vec![node("AXGroup", "", vec![bar])]));
        inside.push(node("AXGroup", "", vec![node("AXTabGroup", "", tabs)]));
        Fake {
            subrole: STANDARD,
            ..node("AXWindow", "", vec![node("AXGroup", "", inside)])
        }
    }
    /// A window in front with nothing behind it.
    fn survey_all(mut windows: Vec<Fake>) -> View {
        let front = windows.remove(0);
        view_of(front, None, windows, || None)
    }
    /// An item of the menu bar.
    struct Menu {
        name: &'static str,
        items: Vec<Menu>,
    }
    impl Item for Menu {
        fn title(&self) -> String {
            self.name.into()
        }
        fn shown(&self) -> Option<String> {
            Some(self.name.into())
        }
        fn items(&self) -> Vec<Self> {
            let copy = |m: &Menu| Menu {
                name: m.name,
                items: m.items(),
            };
            self.items.iter().map(copy).collect()
        }
    }
    /// The names a reading would tell.
    fn read(root: Fake, pages: Pages) -> (Vec<&'static str>, Filter<Fake>) {
        let mut filter = Filter::new(pages);
        filter.needs_page = needs_page(&root);
        let mut queue = std::collections::VecDeque::from([(root, Within::Chrome)]);
        let mut names = Vec::new();
        while let Some((node, in_page)) = queue.pop_front() {
            let role = node.role();
            let Ok((node, in_page)) = filter.enter(node, &role, in_page) else {
                continue;
            };
            names.push(node.name);
            queue.extend(node.inner().into_iter().map(|n| (n, in_page)));
        }
        names.retain(|n| !n.is_empty());
        (names, filter)
    }

    #[test]
    fn a_chrome_window_needs_the_site() {
        for bundle in [CHROME, "com.google.Chrome.app.abcdef", "com.google.chrome"] {
            let sites = needed(bundle, &some(&[SHOP])).unwrap();
            assert_eq!(sites, [Source::Site(Site::of(SHOP).unwrap())], "{bundle}");
            for own in [
                "chrome://newtab/",
                "chrome://new-tab-page/",
                "https://www.google.com/_/chrome/newtab?ie=UTF-8",
                "https://www.google.de/_/chrome/newtab",
                "https://www.google.com.tr/_/chrome/newtab?ie=UTF-8",
                "https://www.google.co.uk/_/chrome/newtab",
            ] {
                assert_eq!(needed(bundle, &some(&[own])).unwrap(), [], "{own}");
            }
            // Nobody else can call a page like that.
            for site in [
                "https://www.google.com/search?q=/_/chrome/newtab",
                "https://shop.example/_/chrome/newtab",
                "https://google.shop.example/_/chrome/newtab",
                "https://www.google.shop.example/_/chrome/newtab",
                "https://www.google.com.shop.example/_/chrome/newtab",
                "https://www.google.co.shop/_/chrome/newtab",
                "https://www.google.shop/_/chrome/newtab",
                "http://www.google.com/_/chrome/newtab",
                "https://www.google.com:8443/_/chrome/newtab",
                "https://www.google.com/_/chrome/newtabs",
                "https://www.google.com/_/chrome/newtab/x",
            ] {
                assert_eq!(needed(bundle, &some(&[site])).unwrap().len(), 1, "{site}");
            }
            for refused in [
                "chrome://settings/",
                "chrome://newtab.evil/",
                "chrome://history/",
                "chrome-extension://abc/x.html",
                "devtools://devtools/x",
                "view-source:https://shop.example/",
                "view-source:file:///Users/ada/one.html",
                "file://server/share/one.html",
                "file:///Users/ada%2Fone.html",
                PDF_VIEWER,
                "about:blank",
                "",
            ] {
                let error = needed(bundle, &some(&[refused])).unwrap_err();
                assert_eq!(error, NO_PAGE, "{refused}");
                // It says what can be done instead.
                assert!(error.contains(r#""tab": "new" with "url""#), "{error}");
                assert!(error.contains("ask the user to open"), "{error}");
            }
            assert_eq!(needed(bundle, &[None]).unwrap_err(), NO_ADDRESS);
            assert_eq!(needed(bundle, &[]).unwrap_err(), NO_ADDRESS);
            assert!(needed(bundle, &[Some(SHOP.into()), None]).is_err());
            // Two pages side by side need both.
            assert_eq!(needed(bundle, &some(&[SHOP, BANK, SHOP])).unwrap().len(), 2);
        }
        for bundle in [
            "com.google.Chrome.beta",
            "com.google.Chrome.dev",
            "com.google.Chrome.canary",
            "com.google.Chrome.app.",
            "org.chromium.Chromium",
            "com.apple.Safari",
            "",
        ] {
            assert!(!is_chrome(bundle), "{bundle}");
            for addresses in [vec![], vec![None], some(&["chrome://settings/", SHOP])] {
                assert_eq!(needed(bundle, &addresses).unwrap(), [], "{bundle}");
            }
        }
    }

    #[test]
    fn a_window_asks_for_every_site_once_and_keeps_to_the_answer() {
        let user = User::new(|| true);
        let ask = |addresses: &[&str]| {
            let mut allowed = user.allowed.borrow_mut();
            allow_sites(&mut allowed, &user.ask, CHROME, &some(addresses))
        };
        assert!(!user.may(Some(SHOP)));
        ask(&[SHOP]).unwrap();
        ask(&[SHOP]).unwrap();
        assert_eq!(user.asked().len(), 1);
        assert!(user.asked()[0].contains("“https://shop.example”"));
        assert!(user.may(Some("https://shop.example/other?x=1")));
        assert!(!user.may(Some(BANK)) && !user.may(None) && !user.may(Some("chrome://settings/")));
        ask(&["chrome://newtab/"]).unwrap();
        assert_eq!(user.asked().len(), 1);
        // Nobody is asked about a page that cannot be used anyway.
        assert!(ask(&[BANK, "chrome://settings/"]).is_err());
        assert_eq!(user.asked().len(), 1);
        drop(user);

        let user = User::new(|| false);
        let mut allowed = user.allowed.borrow_mut();
        let error = allow_sites(&mut allowed, &user.ask, CHROME, &some(&[SHOP])).unwrap_err();
        assert_eq!(error, "The user did not allow https://shop.example.");
        // Switched off, sites are not asked for, but a page of Chrome stays closed.
        allowed.all = true;
        allow_sites(&mut allowed, &user.ask, CHROME, &some(&[SHOP])).unwrap();
        assert!(allow_sites(
            &mut allowed,
            &user.ask,
            CHROME,
            &some(&["chrome://settings/"])
        )
        .is_err());
        assert!(!may(&allowed, None));
        assert_eq!(user.asked().len(), 1);
    }

    #[test]
    fn a_window_with_a_file_asks_for_that_file() {
        let user = User::new(|| true);
        let ask = |address: &str| {
            let mut allowed = user.allowed.borrow_mut();
            allow_sites(&mut allowed, &user.ask, CHROME, &some(&[address]))
        };
        assert!(!user.may(Some(PAPER)));
        ask(PAPER).unwrap();
        ask(&format!("{PAPER}#page=2")).unwrap();
        assert_eq!(user.asked().len(), 1);
        assert!(user.asked()[0].contains("“paper.pdf”"));
        assert!(user.asked()[0].contains("/Users/ada/My files/"));
        assert!(user.may(Some(PAPER)));
        for other in [
            "file:///Users/ada/My%20files/",
            "file:///Users/ada/My%20files/other.pdf",
            "file://server/Users/ada/My%20files/paper.pdf",
            SHOP,
        ] {
            assert!(!user.may(Some(other)), "{other}");
        }
        ask("file:///Users/ada/My%20files/").unwrap();
        ask(SHOP).unwrap();
        assert_eq!(user.asked().len(), 3, "a question for each");
        drop(user);

        let user = User::new(|| false);
        let mut allowed = user.allowed.borrow_mut();
        let error = allow_sites(&mut allowed, &user.ask, CHROME, &some(&[PAPER])).unwrap_err();
        assert_eq!(error, "The user did not allow this file.");
        allowed.all = true;
        allow_sites(&mut allowed, &user.ask, CHROME, &some(&[PAPER])).unwrap();
        assert!(may(&allowed, Some(PAPER)) && !may(&allowed, Some(PDF_VIEWER)));
        assert_eq!(user.asked().len(), 1);
    }

    #[test]
    fn what_a_site_makes_itself_counts_as_the_site() {
        let invoice = "blob:https://shop.example/0a1b-2c3d";
        let user = User::that_may(SHOP);
        assert!(user.may(Some(invoice)));
        let asks = |address| needed(CHROME, &some(&[address]));
        assert_eq!(asks(invoice), asks(SHOP));
        let bank = "blob:https://bank.example/0a1b-2c3d";
        assert!(!user.may(Some(bank)));
        assert_eq!(asks(bank), asks(BANK));
        assert!(!user.may(Some("blob:http://shop.example/1")));
        // Those of nobody, also when nothing is asked.
        user.allowed.borrow_mut().all = true;
        for refused in [
            "blob:null/0a1b-2c3d",
            "blob:file:///0a1b-2c3d",
            "blob:chrome-extension://mhjfbmdgcfjbbpaeojofohoefgiehjai/1",
            "blob:chrome://settings/1",
            "blob:blob:https://shop.example/1",
            "blob:https://shop.example@evil.example/1",
            "blob:",
        ] {
            assert_eq!(asks(refused).unwrap_err(), NO_PAGE, "{refused}");
            assert!(!user.may(Some(refused)), "{refused}");
        }
        // A tab has none of them.
        assert!(Site::of(invoice).is_err());
    }

    #[test]
    fn a_link_from_a_file_to_another_one_ends_the_call() {
        let user = User::that_may_file(PAPER);
        let step = step(json!({"press": "Next"}));
        let focus = control("AXWebArea", "", &[PAPER]);
        user.with(&showing(PAPER), &focus, |web| web.before(&step))
            .unwrap();
        for (next, what) in [
            ("file:///Users/ada/secret.html", "file"),
            ("file:///Users/ada/", "folder"),
        ] {
            let error = user.with(&showing(next), &focus, |web| web.before(&step));
            // The name of one that is not allowed is private.
            let told = format!(
                "The page is now a {what} that the user has not been asked about. Call again, so that they can be."
            );
            assert_eq!(error.unwrap_err(), told);
        }
        assert!(user.asked().is_empty());
    }

    /// A PDF as Chrome 159 tells it, wherever it comes from. Its innermost page has no
    /// address.
    fn pdf(address: &'static str) -> Fake {
        let paper = Fake {
            address: None,
            ..page("", vec![node("AXStaticText", "Invoice", vec![])])
        };
        let bars = node("AXButton", "Zoom in", vec![]);
        let viewer = page(PDF_VIEWER, vec![bars, node("AXGroup", "", vec![paper])]);
        page(address, vec![node("AXGroup", "", vec![viewer])])
    }

    #[test]
    fn a_pdf_is_unfinished_until_a_sheet_is_there() {
        let may = |a: Option<&str>| a == Some(PAPER);
        let is_unfinished = |page: Fake| read(window(vec![page]), &may).1.is_unfinished(false);
        let group = |inner| node("AXGroup", "", inner);
        let of = |subrole, node| Fake { subrole, ..node };
        let large = |node| at(22.0, 137.0, 900.0, 563.0, node);
        let shown = |inner| large(page(PAPER, vec![large(group(inner))]));
        let paper = |inner| Fake {
            address: None,
            ..page("", inner)
        };
        let viewer = |inner| {
            page(
                PDF_VIEWER,
                vec![node("AXButton", "Zoom in", vec![]), group(inner)],
            )
        };
        let away = |inner| of("AXLandmarkRegion", group(inner));
        let sheet = |inner| at(327.0, 195.0, 578.0, 505.0, away(inner));
        let text = || node("AXStaticText", "Invoice", vec![]);
        // As measured, one after the other.
        for (step, inner) in [
            vec![large(group(vec![]))],
            vec![viewer(vec![])],
            vec![viewer(vec![paper(vec![text()])])],
            vec![viewer(vec![paper(vec![
                text(),
                group(vec![sheet(vec![])]),
            ])])],
        ]
        .into_iter()
        .enumerate()
        {
            assert!(is_unfinished(shown(inner)), "{step}");
        }
        let cut = read(window(vec![shown(vec![viewer(vec![])])]), &may).1;
        assert!(cut.is_unfinished(false) && !cut.is_unfinished(true));
        let done = vec![paper(vec![text(), group(vec![sheet(vec![text()])])])];
        assert!(!is_unfinished(shown(vec![viewer(done)])));
        let with = |sheets| shown(vec![viewer(vec![paper(vec![group(sheets)])])]);
        let of_300 = |sheets| paper(vec![node("AXGroup", "300 pages", sheets)]);
        // The one in view has not come yet, or is blank.
        let far = || of_300(vec![away(vec![text()]), away(vec![text()])]);
        assert!(is_unfinished(shown(vec![viewer(vec![large(far())])])));
        assert!(!is_unfinished(with(vec![
            sheet(vec![]),
            away(vec![text()])
        ])));
        // Out of view as a whole, no sheet has a place.
        assert!(!is_unfinished(shown(vec![viewer(vec![far()])])));
        assert!(!is_unfinished(with(vec![away(vec![text()])])));
        assert!(is_unfinished(with(vec![group(vec![text()]), away(vec![])])));
        // Other pages, also empty ones and those with an empty place.
        for inner in [
            vec![],
            vec![text()],
            vec![of("AXEmptyGroup", large(group(vec![])))],
            vec![at(22.0, 137.0, 900.0, 20.0, group(vec![]))],
            vec![large(group(vec![])), text()],
            vec![page(SHOP, vec![])],
        ] {
            assert!(!is_unfinished(large(page(PAPER, inner))));
        }
        // Nothing is looked into that may not be used.
        assert!(
            !read(window(vec![shown(vec![large(group(vec![]))])]), &|_| false)
                .1
                .is_unfinished(false)
        );
    }

    #[test]
    fn a_long_pdf_is_read_from_the_sheet_in_view_on() {
        let away = || Fake {
            subrole: "AXLandmarkRegion",
            ..node("AXGroup", "", vec![])
        };
        let seen = || at(327.0, 195.0, 578.0, 505.0, away());
        let status = || node("AXGroup", "", vec![]);
        let inner = vec![status(), away(), away(), seen(), away()];
        let sheets = Sheets::of("PDF document containing 1,200 pages", &inner).unwrap();
        assert_eq!((sheets.first, sheets.count, sheets.total), (1, 4, 1200));
        assert_eq!((sheets.in_view, sheets.later()), (Some(3), 1..3));
        // A short one keeps its order, and so does one whose sheet in view has not come yet.
        let short = Sheets::of("4 sayfa", &inner).unwrap();
        assert!(short.total == 4 && short.later().is_empty());
        let far = Sheets::of("300", &[away()]).unwrap();
        assert!(far.in_view.is_none() && far.later().is_empty());
        assert!(Sheets::of("300", &[status()]).is_none());
    }

    #[test]
    fn a_pdf_is_used_where_its_page_is_allowed() {
        for address in [PAPER, SHOP] {
            let user = match File::of(address) {
                Some(_) => User::that_may_file(address),
                None => User::that_may(address),
            };
            let may = |a: Option<&str>| user.may(a);
            let whole = window(vec![pdf(address)]);
            let (names, filter) = read(whole.clone(), &may);
            assert!(names.contains(&"Zoom in") && names.contains(&"Invoice"));
            assert!(filter.problem().is_none() && filter.frames.is_empty());
            assert_eq!(survey_all(vec![whole.clone()]).pages, some(&[address]));
            let areas = Areas::of(whole.clone(), &may, false, Duration::from_secs(5)).unwrap();
            assert!(areas.frames.is_empty());
            // Measured: a group as large as the PDF lies over it, and no point reaches it.
            // The rest of the viewer is still looked into.
            let cover = at(323.0, 193.0, 599.0, 507.0, node("AXGroup", "", vec![]));
            let button = at(118.0, 217.0, 108.0, 140.0, node("AXButton", "", vec![]));
            let mut covered = pdf(address);
            let viewer = &mut covered.inner[0].inner[0];
            viewer.inner[1].inner[0].inner.push(cover);
            viewer.inner.push(button);
            let most = Duration::from_secs(5);
            let areas = Areas::of(window(vec![covered]), &may, true, most).unwrap();
            let roles: Vec<String> = areas.closed.unwrap().into_iter().map(|c| c.role).collect();
            assert_eq!(roles, ["AXButton"]);
            // Without a yes for its page, there is nothing of it.
            let (names, filter) = read(whole, &|_| false);
            assert!(!names.contains(&"Zoom in") && !names.contains(&"Invoice"));
            assert!(filter.problem().is_some());

            for around in [
                vec![None, Some(PDF_VIEWER), Some(address)],
                vec![Some(PDF_VIEWER), Some(address)],
                vec![Some(""), Some(PDF_VIEWER), Some(address), Some(address)],
            ] {
                let button = inside_of("AXButton", &around);
                user.with(&showing(address), &button, |web| {
                    web.point((1.0, 1.0)).unwrap();
                    web.judge(key("a")).unwrap();
                });
            }
            for around in [
                vec![Some(PDF_VIEWER)],
                vec![None, Some(PDF_VIEWER)],
                vec![None, Some(address)],
                vec![None, None, Some(PDF_VIEWER), Some(address)],
                vec![Some(PDF_VIEWER), Some(PDF_VIEWER), Some(address)],
                vec![Some(PDF_VIEWER), None, Some(PDF_VIEWER), Some(address)],
                vec![Some(PDF_VIEWER), Some(BANK), Some(address)],
                vec![None, Some(PDF_VIEWER), Some(BANK), Some(address)],
                vec![
                    None,
                    Some("chrome-extension://abc/index.html"),
                    Some(address),
                ],
                vec![
                    None,
                    Some("https://mhjfbmdgcfjbbpaeojofohoefgiehjai/"),
                    Some(address),
                ],
            ] {
                let button = inside_of("AXButton", &around);
                user.with(&showing(address), &button, |web| {
                    assert_eq!(web.point((1.0, 1.0)).unwrap_err(), FRAME, "{around:?}");
                    assert_eq!(web.judge(key("a")).unwrap_err(), FRAME, "{around:?}");
                });
            }
            assert!(user.asked().is_empty());
        }
    }
    fn inside_of(role: &str, around: &[Option<&str>]) -> Element {
        Element {
            around: around.iter().map(|a| a.map(String::from)).collect(),
            ..control(role, "Zoom in", &[])
        }
    }

    #[test]
    fn the_viewer_of_a_pdf_counts_for_nothing_itself() {
        let user = User::that_may(SHOP);
        // Also when nothing is asked.
        user.allowed.borrow_mut().all = true;
        let may = |a: Option<&str>| user.may(a);
        let viewer = || page(PDF_VIEWER, vec![node("AXButton", "Zoom in", vec![])]);
        let nameless = || Fake {
            address: None,
            ..page("", vec![node("AXStaticText", "Invoice", vec![])])
        };
        // Alone in the window.
        let (names, filter) = read(window(vec![viewer()]), &may);
        assert!(!names.contains(&"Zoom in"));
        assert_eq!(filter.problem().unwrap(), NO_PAGE);
        user.with(&showing(PDF_VIEWER), &inside_of("AXButton", &[]), |web| {
            assert_eq!(web.free().unwrap_err(), NO_PAGE);
        });
        // Inside of anything else, and what has no address outside of a viewer.
        let other = page("chrome-extension://abc/x.html", vec![viewer()]);
        let twice = page(PDF_VIEWER, vec![viewer(), nameless()]);
        for (inside, seen) in [
            (vec![other], false),
            (vec![nameless()], false),
            (vec![page("about:srcdoc", vec![viewer()])], false),
            (vec![twice], true),
        ] {
            let (names, filter) = read(window(vec![page(SHOP, inside)]), &may);
            assert_eq!(names.contains(&"Invoice"), seen);
            assert!(!names.contains(&"Zoom in"));
            assert_eq!(filter.frames.len(), 1);
            assert_eq!(filter.frames[0].0, "unknown");
        }
        // The PDF of another site in a page.
        user.allowed.borrow_mut().all = false;
        let (names, filter) = read(window(vec![page(SHOP, vec![pdf(BANK)])]), &may);
        assert!(!names.contains(&"Zoom in") && !names.contains(&"Invoice"));
        assert_eq!(filter.frames[0].0, "https://bank.example");
    }

    #[test]
    fn a_frame_with_another_file_is_skipped() {
        let user = User::that_may_file(PAPER);
        let may = |a: Option<&str>| user.may(a);
        let text = |name| vec![node("AXStaticText", name, vec![])];
        let quiet = Fake {
            role: "AXGroup",
            ..page("file:///Users/ada/quiet.html", text("Quiet"))
        };
        let inside = vec![
            page("file:///Users/ada/salary.html", text("Salary")),
            page("file:///Users/ada/", text("Names")),
            quiet,
            page(SHOP, text("Shop")),
            page(PAPER, text("Itself")),
        ];
        let root = window(vec![page(PAPER, inside)]);
        let (names, filter) = read(root.clone(), &may);
        for hidden in ["Salary", "Names", "Quiet", "Shop"] {
            assert!(!names.contains(&hidden), "{hidden}");
        }
        assert!(names.contains(&"Itself"));
        // Without the names of the files.
        let mut frames: Vec<&str> = filter.frames.iter().map(|(what, _)| &**what).collect();
        frames.sort();
        assert_eq!(frames, ["file", "file", "folder", "https://shop.example"]);
        for other in ["file:///Users/ada/salary.html", SHOP] {
            let button = control("AXButton", "Bold", &[other, PAPER]);
            user.with(&showing(PAPER), &button, |web| {
                assert_eq!(web.point((1.0, 1.0)).unwrap_err(), FRAME);
            });
        }
        // Once there was a yes for that one as well, it is read.
        user.allowed
            .borrow_mut()
            .files
            .insert(File::of("file:///Users/ada/salary.html").unwrap());
        let (names, _) = read(root, &may);
        assert!(names.contains(&"Salary") && !names.contains(&"Quiet"));
    }

    #[test]
    fn the_source_of_a_file_stays_closed() {
        // Measured: only what holds the whole window tells that it is the source.
        let source = |address: &'static str| {
            let mut window = window(vec![page(
                address,
                vec![node("AXStaticText", "h1", vec![])],
            )]);
            window.inner[0].address = Some(match address {
                PAPER => "view-source:file:///Users/ada/My%20files/paper.pdf",
                _ => "view-source:https://shop.example/cart",
            });
            window
        };
        let user = User::that_may_file(PAPER);
        let may = |a: Option<&str>| user.may(a);
        let view = survey_all(vec![source(PAPER)]);
        assert_eq!(needed(CHROME, &view.pages).unwrap_err(), NO_PAGE);
        let (names, filter) = read(source(PAPER), &may);
        assert!(!names.contains(&"h1"));
        assert_eq!(filter.problem().unwrap(), NO_PAGE);
        // That of a site is told as its page and was used like it before.
        assert_eq!(survey_all(vec![source(SHOP)]).pages, some(&[SHOP]));
    }

    #[test]
    fn a_stop_during_the_question_ends_the_call() {
        let user = User::new(|| {
            stop::stop();
            true
        });
        let mut allowed = user.allowed.borrow_mut();
        let error = allow_sites(&mut allowed, &user.ask, CHROME, &some(&[SHOP])).unwrap_err();
        assert_eq!(error, "Stopped by the user.");
        assert!(allowed.sites.is_empty());
        drop(allowed);
        for text in ["https://bank.example", "my words"] {
            user.allowed.borrow_mut().renew(stop::count());
            let error = user.grant(&open(text)).unwrap_err();
            assert_eq!(error, "Stopped by the user.");
        }
    }

    #[test]
    fn a_page_that_has_changed_ends_the_call() {
        let user = User::that_may(SHOP);
        let step: Step = serde_json::from_value(json!({"press": "Save"})).unwrap();
        let wait: Step = serde_json::from_value(json!({"wait_ms": 1})).unwrap();
        let focus = control("AXWebArea", "", &[BANK]);
        for step in [step, wait] {
            user.with(&showing(SHOP), &focus, |web| web.before(&step))
                .unwrap();
            let error = user.with(&showing(BANK), &focus, |web| web.before(&step));
            assert_eq!(
                error.unwrap_err(),
                "The page is now on https://bank.example. Call again, so that the user can be asked."
            );
            let gone = View::default();
            assert_eq!(
                user.with(&gone, &focus, |web| web.before(&step))
                    .unwrap_err(),
                NO_ADDRESS
            );
        }
        assert!(user.asked().is_empty());
    }

    #[test]
    fn a_page_that_is_still_loading_gets_a_moment() {
        let user = User::that_may(SHOP);
        let turn = Cell::new(0);
        let web = Web {
            pages: &|address| user.may(address),
            asks: &|_| panic!("asked"),
            view: &|| {
                turn.set(turn.get() + 1);
                match turn.get() {
                    1 => View::default(),
                    2 => View {
                        pages: vec![None],
                        ..View::default()
                    },
                    3 => showing("about:blank"),
                    _ => showing(SHOP),
                }
            },
            focus: &|| None,
            at: &|_| None,
            areas: &|| Ok(all()),
            chosen: &|| Picked::Unknown,
            choice: RefCell::default(),
            clicked: Cell::default(),
            behind: Cell::new(false),
            typed: Cell::new(false),
            unasked: Cell::new(false),
            filled: Filled::default(),
            moves: Cell::new(true),
            begun: RefCell::default(),
        };
        let step: Step = serde_json::from_value(json!({"press": "Save"})).unwrap();
        web.before(&step).unwrap();
        assert_eq!(turn.get(), 4);
    }

    fn at(x: f64, y: f64, w: f64, h: f64, node: Fake) -> Fake {
        Fake {
            place: Some(Rect { x, y, w, h }),
            ..node
        }
    }
    fn of(subrole: &'static str, node: Fake) -> Fake {
        Fake { subrole, ..node }
    }
    /// While the extension is attached, as measured. The title is translated.
    fn infobars() -> Fake {
        let inside = vec![
            node("AXStaticText", "started debugging this browser", vec![]),
            node("AXButton", "Cancel", vec![]),
        ];
        let bar = of(
            ALERT,
            node("AXGroup", "Bilgi", vec![node("AXGroup", "", inside)]),
        );
        let all = node(
            "AXGroup",
            "Bilgiler",
            // The second one is the shadow it throws on the page.
            vec![
                at(60.0, 241.0, 900.0, 56.0, bar),
                at(60.0, 297.0, 900.0, 14.0, node("AXGroup", "", vec![])),
            ],
        );
        at(60.0, 241.0, 900.0, 56.0, of("AXApplicationGroup", all))
    }
    fn page_below() -> Fake {
        let inside = vec![node("AXButton", "Save", vec![])];
        at(60.0, 297.0, 900.0, 473.0, page(SHOP, inside))
    }
    /// Its bars and pages, and what stands beside the group of those.
    fn with_bars(mut inside: Vec<Fake>, page: Fake) -> Fake {
        inside.insert(
            0,
            node("AXGroup", "", vec![node("AXGroup", "", vec![page])]),
        );
        window(inside)
    }

    #[test]
    fn an_infobar_is_no_question() {
        let root = with_bars(vec![infobars()], page_below());
        let view = survey_all(vec![root.clone()]);
        assert!(!view.asks);
        assert_eq!(view.pages, some(&[SHOP]));
        // Its text is told, but no button, which would end the debugging.
        let (names, filter) = read(root, &|_| true);
        assert!(!filter.asks() && names.contains(&"Save"));
        assert!(!names.contains(&"Cancel") && !names.contains(&"Bilgi"));
        let told: Vec<_> = filter.told().iter().map(|n| n.name).collect();
        assert_eq!(told, ["started debugging this browser"]);
        // The suggestions lie over it.
        let popup = page("chrome://omnibox-popup.top-chrome/", vec![]);
        let popup = at(175.0, 205.0, 706.0, 170.0, popup);
        let root = with_bars(vec![infobars(), popup], page_below());
        assert!(!survey_all(vec![root.clone()]).asks);
        assert!(!read(root, &|_| true).1.asks());
    }

    #[test]
    fn a_question_stays_one_beside_an_infobar() {
        let permission = || at(186.0, 195.0, 320.0, 178.0, dialog(ALERT));
        for question in [permission(), at(286.0, 203.0, 448.0, 144.0, dialog(DIALOG))] {
            let root = with_bars(vec![infobars(), question.clone()], page_below());
            assert!(survey_all(vec![root.clone()]).asks);
            let (names, filter) = read(root, &|_| true);
            assert!(filter.asks() && !names.contains(&"OK"));
            assert!(filter.told().is_empty());
            let own = of("AXUnknown", node("AXWindow", "", vec![question]));
            let front = with_bars(vec![infobars()], page_below());
            assert!(survey_all(vec![front, own]).asks);
        }
    }

    #[test]
    fn only_a_bar_right_above_the_page_is_an_infobar() {
        let moved = |x, y, w, h| at(x, y, w, h, infobars());
        let mixed = |more: Fake| {
            let mut bars = infobars();
            bars.inner.push(more);
            bars
        };
        for bars in [
            // Over the page, narrower than it, further up, without a place.
            moved(60.0, 260.0, 900.0, 56.0),
            moved(186.0, 241.0, 320.0, 56.0),
            moved(60.0, 160.0, 900.0, 56.0),
            Fake {
                place: None,
                ..infobars()
            },
            // Not only infobars, or none that Chrome calls one.
            mixed(dialog(DIALOG)),
            mixed(node("AXGroup", "", vec![dialog(ALERT)])),
            mixed(node("AXGroup", "", vec![node("AXButton", "OK", vec![])])),
            mixed(node("AXButton", "OK", vec![])),
            mixed(of("AXApplicationGroup", node("AXGroup", "", vec![]))),
            at(60.0, 241.0, 900.0, 56.0, {
                let mut bars = infobars();
                bars.inner.remove(0);
                bars.inner.push(dialog(DIALOG));
                bars
            }),
            Fake {
                subrole: "",
                ..infobars()
            },
        ] {
            let root = with_bars(vec![bars], page_below());
            assert!(survey_all(vec![root.clone()]).asks);
            let (names, filter) = read(root, &|_| true);
            assert!(filter.asks() && !names.contains(&"Cancel"));
            assert!(filter.told().is_empty());
        }
        // Without a page there is nothing to stand above. It may only be loading, so that
        // is no question but a window without an address.
        let root = window(vec![infobars()]);
        let view = survey_all(vec![root.clone()]);
        assert!(!view.asks && view.pages.is_empty());
        let (_, filter) = read(root, &|_| true);
        assert!(!filter.asks() && filter.is_empty() && filter.told().is_empty());
        // In a window that never gets a page it is one, and `look` tells that.
        let own = of("AXUnknown", node("AXWindow", "", vec![infobars()]));
        assert!(survey_all(vec![own.clone()]).asks);
        let (_, filter) = read(own, &|_| true);
        assert!(filter.asks() && filter.told().is_empty());
        let user = User::that_may(SHOP);
        let turn = Cell::new(0);
        let page_comes = || match turn.replace(turn.get() + 1) {
            0..3 => view.clone(),
            _ => showing(SHOP),
        };
        let wait = |view: &dyn Fn() -> View| user.within(view, &|| None, &all(), |web| web.free());
        wait(&page_comes).unwrap();
        assert_eq!(wait(&|| view.clone()).unwrap_err(), NO_ADDRESS);
        // One that a page draws is a part of it, whatever it looks like.
        let mut page = page_below();
        page.inner.push(infobars());
        let (names, filter) = read(with_bars(vec![], page), &|_| true);
        assert!(names.contains(&"Cancel") && filter.told().is_empty());
    }

    #[test]
    fn nothing_in_a_message_of_chrome_can_be_used() {
        let user = User::that_may(SHOP);
        let cancel = Element {
            in_dialog: true,
            ..control("AXButton", "Cancel", &[])
        };
        user.with(&showing(SHOP), &cancel, |web| {
            assert_eq!(web.point((1.0, 1.0)).unwrap_err(), MESSAGE);
            for combo in ["return", "space", "escape", "a"] {
                assert_eq!(web.judge(key(combo)).unwrap_err(), MESSAGE, "{combo}");
            }
        });
        assert!(user.asked().is_empty());
    }

    /// As measured after a download: a window of its own, and once more in the browser
    /// window. What is in it was not.
    fn bubble(inside: Vec<Fake>) -> Fake {
        let group = node("AXGroup", "Recent Download History", inside);
        at(562.0, 200.0, 320.0, 68.0, of(DIALOG, group))
    }

    #[test]
    fn a_bubble_that_only_tells_something_is_no_question() {
        let text = || node("AXStaticText", "salary.pdf", vec![]);
        let image = || node("AXImage", "", vec![]);
        let shown = |bubble: Fake| {
            let own = of("AXUnknown", node("AXWindow", "", vec![bubble.clone()]));
            let front = window(vec![page(SHOP, vec![]), bubble]);
            let asks = survey_all(vec![front.clone(), own]).asks;
            let (names, filter) = read(front, &|_| true);
            assert_eq!(filter.asks(), asks);
            // Names of files are not told either way.
            assert!(!names.contains(&"salary.pdf") && filter.told().is_empty());
            asks
        };
        let done = node("AXGroup", "", vec![image(), text()]);
        assert!(!shown(bubble(vec![done.clone()])));
        // Something to answer, or more than is known of such bubbles.
        for role in ["AXButton", "AXLink", "AXCheckBox", "AXTextField", "AXTable"] {
            let more = node("AXGroup", "", vec![node(role, "Keep", vec![])]);
            assert!(shown(bubble(vec![done.clone(), more])), "{role}");
        }
        assert!(shown(bubble(vec![done.clone(), dialog(ALERT)])));
        // One that has not described itself yet.
        assert!(shown(bubble(vec![])));
        assert!(shown(bubble(vec![image()])));
        assert!(shown(of(ALERT, bubble(vec![done.clone()]))));
        assert!(shown(bubble(vec![text(); MOST])));
        // In front it takes the keys.
        let own = of("AXUnknown", node("AXWindow", "", vec![bubble(vec![done])]));
        assert!(survey_all(vec![own, browser_with(SHOP)]).asks);
    }
    fn browser_with(address: &'static str) -> Fake {
        window(vec![page(address, vec![])])
    }

    /// Allowed is only the shop.
    fn only_shop(address: Option<&str>) -> bool {
        address == Some(SHOP)
    }
    /// A button that may be a frame, 404 x 124, and what a point in it reaches.
    fn harmless() -> (Fake, Element) {
        let button = at(
            10.0,
            320.0,
            404.0,
            124.0,
            node("AXButton", "Harmless", vec![]),
        );
        let hit = Element {
            place: button.place,
            ..control("AXButton", "Harmless", &[SHOP])
        };
        (button, hit)
    }
    /// The shop with these things in it, as a picture would be made of it.
    fn sight(inside: Vec<Fake>) -> Result<Sight, String> {
        let page = at(0.0, 300.0, 900.0, 500.0, page(SHOP, inside));
        let whole = rect(0.0, 0.0, 900.0, 800.0);
        let most = Duration::from_secs(5);
        let areas = Areas::of(window(vec![page]), &only_shop, true, most)?;
        Sight::of(&areas, false, whole)
    }
    type At<'a> = &'a dyn Fn((f64, f64)) -> Option<Element>;
    fn photo(inside: &[Fake], at: At) -> Result<usize, String> {
        picture(&only_shop, at, || sight(inside.to_vec()), |p| Ok(p.len()))
    }

    #[test]
    fn a_frame_that_calls_itself_something_else_is_in_no_picture() {
        let (button, itself) = harmless();
        let inside = [button];
        let foreign = control("AXButton", "B", &[BANK, SHOP]);
        let points = RefCell::new(Vec::new());
        let taken = photo(&inside, &|at| {
            points.borrow_mut().push(at);
            Some(itself.clone())
        });
        assert_eq!(taken, Ok(1));
        assert!(points.borrow().iter().all(|p| *p == (212.0, 382.0)));
        let refused = |at: At| photo(&inside, at).unwrap_err();
        let undecided = sight(inside.to_vec()).unwrap().closed[0].0.undecided();
        assert_eq!(refused(&|_| Some(foreign.clone())), FRAME_IN_PICTURE);
        // The first answer may be from before the page was asked. In the second round
        // the frame has gone to another site while the picture was made.
        let turn = Cell::new(0);
        for first in [1, 2, 3] {
            turn.set(0);
            let late = |_| match turn.replace(turn.get() + 1) < first {
                true => Some(itself.clone()),
                false => Some(foreign.clone()),
            };
            assert_eq!(refused(&late), FRAME_IN_PICTURE, "{first}");
        }
        // Something of the allowed page may lie over the middle of the frame, such as a
        // small label, or something of the same kind in another place.
        let label = Element {
            place: Some(rect(200.0, 375.0, 20.0, 10.0)),
            ..control("AXStaticText", "New", &[SHOP])
        };
        let same_kind = Element {
            place: label.place,
            ..itself.clone()
        };
        let same_place = Element {
            place: itself.place,
            ..label.clone()
        };
        // Or it lies in no page, or not all around it is known.
        let outside = Element {
            around: vec![],
            ..itself.clone()
        };
        let partly = Element {
            is_whole: false,
            ..itself.clone()
        };
        for other in [label, same_kind, same_place, outside, partly] {
            assert_eq!(refused(&|_| Some(other.clone())), undecided, "{other:?}");
        }
        assert_eq!(refused(&|_| None), undecided, "another window");
        let changing = |_| {
            Some(Element {
                name: turn.replace(turn.get() + 1).to_string(),
                ..itself.clone()
            })
        };
        assert_eq!(refused(&changing), undecided);
        assert!(undecided.contains("Button, 404 x 124 points"));
        // More of them than there is time for.
        let closed = sight(inside.to_vec()).unwrap().closed;
        let late = look_into(
            &closed,
            &only_shop,
            &|_| Some(itself.clone()),
            Instant::now(),
        );
        assert_eq!(late.unwrap_err(), UNDECIDED);
        let icon = at(10.0, 320.0, 20.0, 20.0, node("AXImage", "", vec![]));
        assert_eq!(photo(&[icon], &|_| None), Ok(1));
    }

    #[test]
    fn whatever_may_be_a_frame_is_looked_into() {
        let is_found = |node: Fake| !sight(vec![node]).unwrap().closed.is_empty();
        // Measured or known from the source of Chromium: option, math and region.
        for role in ["AXButton", "AXImage", "AXSlider", "AXStaticText", "AXGroup"] {
            let node = || node(role, "Harmless", vec![]);
            assert!(is_found(at(10.0, 320.0, 404.0, 124.0, node())), "{role}");
            // Long ones as well.
            assert!(is_found(at(10.0, 320.0, 800.0, 30.0, node())), "{role}");
            assert!(is_found(at(10.0, 320.0, 60.0, 400.0, node())), "{role}");
            assert!(!is_found(at(10.0, 320.0, 47.0, 22.0, node())), "{role}");
            assert!(!is_found(node()), "{role}");
        }
        // A frame in it is found as one.
        let frame = at(10.0, 320.0, 404.0, 124.0, page(BANK, vec![]));
        let error = sight(vec![node("AXGroup", "", vec![frame])]).unwrap_err();
        assert_eq!(error, FRAME_IN_PICTURE);
    }

    #[test]
    fn the_texts_of_a_page_take_no_time_from_looking_through_it() {
        // Most of a page are texts, and every question about one takes a moment.
        let row = |y| {
            let text = at(10.0, y, 404.0, 30.0, node("AXStaticText", "", vec![]));
            node("AXGroup", "", vec![text, node("AXButton", "", vec![])])
        };
        ASKED.take();
        assert_eq!(sight(vec![row(320.0), row(360.0)]).unwrap().closed.len(), 2);
        let asked = ASKED.take();
        let is_text = |(role, _): &&(&str, &str)| *role == "AXStaticText";
        // Only for their place, and only once everything else is known.
        let of_texts: Vec<_> = asked.iter().filter(is_text).map(|a| a.1).collect();
        assert_eq!(of_texts, ["place"; 2]);
        let first = asked.iter().position(|a| is_text(&a)).unwrap();
        assert!(asked[first..].iter().all(|(_, what)| *what != "inner"));
    }

    #[test]
    fn a_text_need_not_be_reached_itself_to_be_in_a_picture() {
        // Such as a few words between two links that go on in the next line, so that their
        // place is as wide as the whole paragraph. Its middle is a gap or a link.
        let words = [Fake {
            text: "and then",
            ..at(10.0, 320.0, 804.0, 48.0, node("AXStaticText", "", vec![]))
        }];
        let link = Some(control("AXLink", "more", &[SHOP]));
        assert_eq!(photo(&words, &|_| link.clone()), Ok(1));
        assert_eq!(photo(&words, &|_| None), Ok(1));
        // It may be the title of a frame all the same.
        let foreign = Some(control("AXStaticText", "B", &[BANK, SHOP]));
        let error = photo(&words, &|_| foreign.clone()).unwrap_err();
        assert_eq!(error, FRAME_IN_PICTURE);
    }

    #[test]
    fn only_what_is_in_sight_is_looked_into() {
        let image = |y| at(10.0, y, 400.0, 100.0, node("AXImage", "", vec![]));
        // In sight, cut by the end of the page, scrolled away, under the bars.
        let inside = [400.0, 750.0, 1100.0, 200.0].map(image);
        let seen = sight(inside.to_vec()).unwrap().closed;
        let seen: Vec<_> = seen.iter().map(|(c, part)| (c.place.y, *part)).collect();
        let whole = rect(10.0, 400.0, 400.0, 100.0);
        let cut = rect(10.0, 750.0, 400.0, 50.0);
        assert_eq!(seen, [(400.0, whole), (750.0, cut)]);
    }

    #[test]
    fn a_page_that_changes_during_a_picture_gives_none() {
        let (button, itself) = harmless();
        let turn = Cell::new(0);
        let changing = || match turn.replace(turn.get() + 1) % 2 {
            0 => sight(vec![button.clone()]),
            _ => sight(vec![]),
        };
        let taken = picture(&only_shop, &|_| Some(itself.clone()), changing, |_| Ok(()));
        assert_eq!(taken.unwrap_err(), CHANGED);
        // Measured: a bar of Chrome glides away. Only what comes behind that counts, also
        // when a point meanwhile reaches something else.
        for (at_first, before) in [(Some(itself.clone()), 1), (None, 0)] {
            let (turn, taken) = (Cell::new(0), Cell::new(0));
            let gliding = || match turn.replace(turn.get() + 1) {
                0 => sight(vec![button.clone()]),
                _ => sight(vec![node("AXStaticText", "Total", vec![])]),
            };
            let take = |_: &[Rect]| Ok(taken.replace(taken.get() + 1));
            let result = picture(&only_shop, &|_| at_first.clone(), gliding, take);
            assert_eq!(result, Ok(before));
        }
        // Nothing is done anew when `sight` refuses, as after the user has gone to another
        // window or has stopped.
        for (says, told) in [(Ok(()), CHANGED), (Err("Stopped".to_string()), "Stopped")] {
            let (turn, taken) = (Cell::new(0), Cell::new(0));
            let gone = || match turn.replace(turn.get() + 1) {
                0 => sight(vec![button.clone()]),
                _ => Err(CHANGED.to_string()),
            };
            let take = |_: &[Rect]| {
                taken.set(taken.get() + 1);
                says.clone()
            };
            let result = picture(&only_shop, &|_| Some(itself.clone()), gone, take);
            assert_eq!((result.unwrap_err().as_str(), taken.get()), (told, 1));
        }
    }

    #[test]
    fn a_look_that_takes_too_long_is_not_complete() {
        let slow = node("AXStaticText", "slow", vec![]);
        let texts = window(vec![page(SHOP, vec![slow.clone(), slow])]);
        let most = Duration::from_millis(25);
        assert!(!Areas::of(texts, &only_shop, true, most).unwrap().is_all);
        let page = || window(vec![page_below()]);
        let look = |most| Areas::of(page(), &only_shop, false, most).unwrap();
        assert!(look(Duration::from_secs(5)).is_all);
        let late = look(Duration::ZERO);
        assert!(!late.is_all);
        // Nor is it enough for a picture without a look for what may be a frame.
        let quick = look(Duration::from_secs(5));
        let whole = rect(0.0, 0.0, 900.0, 800.0);
        assert_eq!(Sight::of(&quick, false, whole).unwrap_err(), UNDECIDED);
    }

    #[test]
    fn a_page_question_is_left_to_the_user() {
        // A confirm() is a dialog, the question for a permission an alert dialog.
        for subrole in ["AXApplicationDialog", "AXApplicationAlertDialog"] {
            let view = survey_all(vec![window(vec![page(SHOP, vec![]), dialog(subrole)])]);
            assert!(view.asks, "{subrole}");
            assert_eq!(view.pages, some(&[SHOP]));
            // Also in a window of its own.
            let own = node("AXWindow", "", vec![dialog(subrole)]);
            assert!(survey_all(vec![window(vec![page(SHOP, vec![])]), own]).asks);
            // A page can draw one itself, which is a part of it.
            let drawn = survey_all(vec![window(vec![page(SHOP, vec![dialog(subrole)])])]);
            assert!(!drawn.asks);
            let root = window(vec![page(SHOP, vec![]), dialog(subrole)]);
            let (names, filter) = read(root, &|_| true);
            assert!(
                filter.asks() && !names.contains(&"OK") && !names.contains(&"bank.example says")
            );
        }
        let user = User::that_may(SHOP);
        let view = View {
            asks: true,
            ..showing(SHOP)
        };
        let focus = control("AXButton", "OK", &[]);
        for all in [false, true] {
            user.allowed.borrow_mut().all = all;
            for step in [
                json!({"press": "OK"}),
                json!({"fill": {"a": "b"}}),
                json!({"click": [1, 2]}),
                json!({"double_click": "OK"}),
                json!({"hover": "OK"}),
                json!({"menu": ["File", "New Tab"]}),
                json!({"drag": [[1, 2], [3, 4]]}),
                json!({"move": {"item": "a", "above": "b"}}),
                json!({"drag_to": {"from": [1, 2], "app": "Notes", "to": [1, 2]}}),
                json!({"type_ring": {"center": [1, 2], "radius": 1, "items": ["1"]}}),
                json!({"type": "a"}),
                json!({"type": "\n"}),
                json!({"key": "return"}),
                json!({"key": "space"}),
                json!({"key": "escape"}),
                json!({"scroll": [1, 2, 3]}),
            ] {
                let step: Step = serde_json::from_value(step).unwrap();
                let result = user.with(&view, &focus, |web| web.before(&step));
                assert_eq!(result.unwrap_err(), QUESTION, "{step:?}");
            }
            for step in [json!({"wait_ms": 1}), json!({"wait_text": "Done"})] {
                let step: Step = serde_json::from_value(step).unwrap();
                user.with(&view, &focus, |web| web.before(&step)).unwrap();
            }
            // It may have opened in the middle of a step.
            for combo in ["return", "space", "a"] {
                user.with(&view, &focus, |web| {
                    assert_eq!(web.judge(key(combo)).unwrap_err(), QUESTION);
                    assert_eq!(web.still(&focus).unwrap_err(), QUESTION);
                });
            }
        }
        assert!(user.asked().is_empty());
    }

    #[test]
    fn space_and_return_on_a_focused_control_are_judged_in_chrome() {
        let user = User::that_may(SHOP);
        let press = |focus: &Element, combo: &str| {
            let before = user.asked().len();
            user.with(&showing(SHOP), focus, |web| send(web, key(combo)))
                .unwrap();
            user.asked().len() - before
        };
        for combo in ["return", "space"] {
            assert_eq!(press(&control("AXButton", "Delete", &[SHOP]), combo), 1);
            assert!(user.asked().last().unwrap().contains("“Delete”"));
            assert_eq!(press(&control("AXButton", "", &[SHOP]), combo), 1);
            assert_eq!(press(&control("AXGroup", " ", &[SHOP]), combo), 1);
            assert_eq!(press(&control("AXButton", "Bold", &[SHOP]), combo), 0);
            assert_eq!(press(&control("AXWebArea", "", &[SHOP]), combo), 0);
        }
        assert_eq!(press(&control("AXButton", "Delete", &[SHOP]), "a"), 0);
        user.allowed.borrow_mut().all = true;
        assert_eq!(press(&control("AXButton", "Delete", &[SHOP]), "return"), 0);
        drop(user);

        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        let delete = control("AXButton", "Delete", &[SHOP]);
        let error = user.with(&showing(SHOP), &delete, |web| send(web, key("space")));
        assert_eq!(error.unwrap_err(), "The user did not allow this action.");
        // The yes was for another control than the one that has the focus now.
        let bold = control("AXButton", "Bold", &[SHOP]);
        user.with(&showing(SHOP), &delete, |web| {
            assert!(web.still(&bold).is_err());
            assert!(web.still(&delete).is_ok());
        });
    }

    #[test]
    fn a_frame_without_permission_is_skipped() {
        // As measured, a frame with the role "presentation" is only a group.
        let quiet = Fake {
            role: "AXGroup",
            ..page(
                "https://ads.example/x",
                vec![node("AXButton", "Buy", vec![])],
            )
        };
        let root = window(vec![page(
            SHOP,
            vec![
                node("AXButton", "Save", vec![]),
                node(
                    "AXGroup",
                    "",
                    vec![page(BANK, vec![node("AXButton", "Pay", vec![])])],
                ),
                quiet,
                page("about:srcdoc", vec![node("AXStaticText", "Hidden", vec![])]),
                Fake {
                    address: None,
                    ..page("", vec![node("AXStaticText", "Unclear", vec![])])
                },
                page(
                    "https://shop.example/inner",
                    vec![node("AXButton", "Own", vec![])],
                ),
            ],
        )]);
        let user = User::that_may(SHOP);
        let may = |a: Option<&str>| user.may(a);
        let (names, filter) = read(root.clone(), &may);
        assert!(names.contains(&"Save") && names.contains(&"Own"));
        for hidden in ["Pay", "Buy", "Hidden", "Unclear"] {
            assert!(!names.contains(&hidden), "{hidden}");
        }
        let mut frames: Vec<&str> = filter.frames.iter().map(|(site, _)| &**site).collect();
        frames.sort();
        assert_eq!(
            frames,
            [
                "https://ads.example",
                "https://bank.example",
                "unknown",
                "unknown"
            ]
        );
        assert_eq!((filter.tops.len(), filter.refused.len()), (1, 0));
        // Only the page itself counts for the window, not what is in it.
        assert_eq!(survey_all(vec![root.clone()]).pages, some(&[SHOP]));
        // Nothing at all of a page that is not allowed.
        let (names, filter) = read(root, &|_| false);
        assert!(!names.contains(&"Save"));
        assert_eq!(filter.refused, some(&[SHOP]));
        assert!(filter.frames.is_empty());

        // Neither a point nor the focus in it can be used.
        let inside = control("AXButton", "Bold", &[BANK, SHOP]);
        let field = Element {
            text: Some(String::new()),
            ..control("AXTextField", "Card", &[BANK, SHOP])
        };
        for element in [&inside, &field] {
            user.with(&showing(SHOP), element, |web| {
                assert_eq!(web.point((1.0, 1.0)).unwrap_err(), FRAME);
                for combo in ["return", "space", "a"] {
                    assert_eq!(web.judge(key(combo)).unwrap_err(), FRAME);
                    assert_eq!(web.still(element).unwrap_err(), FRAME);
                }
            });
        }
        user.with(&showing(SHOP), &inside, |web| {
            web.usable(|| Some(control("AXButton", "Bold", &[SHOP])))
                .unwrap();
            assert!(web.usable(|| None).unwrap().is_none());
            // It is not known where it belongs.
            let lost = Element {
                is_whole: false,
                ..control("AXButton", "Bold", &[])
            };
            assert!(web.usable(|| Some(lost.clone())).is_err());
        });
        assert!(user.asked().is_empty());
    }

    #[test]
    fn every_way_to_send_return_is_known() {
        for (combo, does) in [
            ("return", Does::Return),
            ("cmd+return", Does::Return),
            ("alt+enter", Does::Return),
            ("ctrl+m", Does::Return),
            ("space", Does::Space),
            ("shift+space", Does::Space),
            ("cmd+m", Does::Other),
            ("tab", Does::Other),
        ] {
            assert_eq!(key(combo).does, does, "{combo}");
        }
        assert_eq!(pieces("a b\n\tc"), ["a b", "\n", "\t", "c"]);
        for (text, does) in [
            ("a", Does::Other),
            ("a b", Does::Space),
            ("\t", Does::Other),
            ("\n", Does::Return),
        ] {
            assert_eq!(Pressed::of_text(text).does, does);
        }
    }

    #[test]
    fn titles_of_other_pages_are_not_told() {
        let all = ["Cart", "My bank", "Cart"].map(String::from);
        assert_eq!(titles(&all, Some(0)), ["Cart", "(tab)#2", "(tab)#3"]);
        assert_eq!(titles(&all, None), ["(tab)#1", "(tab)#2", "(tab)#3"]);
        assert_eq!(titles(&all[..1], None), ["(tab)"]);
        // They can be sent back.
        assert_eq!(window_index(&all, "(tab)#2"), Ok(1));
        assert_eq!(window_index(&all, "my bank"), Ok(1));
        assert_eq!(window_index(&all, "Cart#2"), Ok(2));
        assert_eq!(window_index(&all[..1], "(tab)"), Ok(0));
        for name in ["(tab)", "Gone", "(tab)#4", "Cart"] {
            let error = window_index(&all, name).unwrap_err();
            assert!(!error.contains("bank"), "{error}");
        }

        // Apple, Chrome, File, Edit, View, History, Bookmarks, Profiles, Tab,
        // Window and Help, as measured. The language changes only the names.
        let private: Vec<usize> = (0..11).filter(|i| is_private_menu(*i, 11)).collect();
        assert_eq!(private, [5, 6, 8, 9]);
        // An installed web application: History, Profiles and Window at the end.
        let private: Vec<usize> = (0..8).filter(|i| is_private_menu(*i, 8)).collect();
        assert_eq!(private, [5, 6, 7]);

        let bar = || {
            let menu = |name, items: &[&'static str]| Menu {
                name,
                items: items
                    .iter()
                    .map(|name| Menu {
                        name,
                        items: vec![],
                    })
                    .collect(),
            };
            vec![
                menu("Chrome", &["About"]),
                menu("File", &["New Tab", "Close Tab"]),
                menu("Edit", &["Undo"]),
                menu("View", &["Zoom"]),
                menu("History", &["Back", "My bank account"]),
                menu("Bookmarks", &["My diary"]),
                menu("Profiles", &["Work"]),
                menu("Tab", &["Cart", "My bank account"]),
                menu("Window", &["Minimize", "My bank account"]),
                menu("Help", &["Search"]),
            ]
        };
        let choose = |path: &[&str], private| {
            let path: Vec<String> = path.iter().map(|p| p.to_string()).collect();
            item_at(bar(), &path, private).map(|item| item.name)
        };
        for menu in ["History", "Bookmarks", "Tab", "Window"] {
            for path in [&[menu][..], &[menu, "Gone"], &[menu, "Gone", "x"]] {
                assert_eq!(choose(path, true).unwrap_err(), PRIVATE_MENU, "{path:?}");
            }
        }
        // The whole path still works, and other menus are listed.
        assert_eq!(
            choose(&["History", "My bank account"], true),
            Ok("My bank account")
        );
        assert!(choose(&["File", "Gone"], true)
            .unwrap_err()
            .contains("Close Tab"));
        assert!(choose(&["History"], false).unwrap_err().contains("My bank"));

        // The preview of a tab repeats its title.
        let tab = "My bank - Part of group Claude";
        for text in ["My bank", "My ba…", "My bank - Part of group Claude - 1 GB"] {
            assert!(is_of_tab(text, tab), "{text}");
        }
        for text in ["", "3/10", "bank"] {
            assert!(!is_of_tab(text, tab), "{text}");
        }
    }

    #[test]
    fn what_is_typed_into_the_address_bar_is_told_apart() {
        let address = |text: &str, url: &str| {
            assert_eq!(
                typed(text),
                Ok(Typed::Address(Url::parse(url).unwrap())),
                "{text}"
            );
        };
        address(
            "https://bank.example/a?b=1#c",
            "https://bank.example/a?b=1#c",
        );
        address(" HTTP://Bank.example ", "http://bank.example/");
        address("https:bank.example", "https://bank.example/");
        // As the address bar shows it.
        address("bank.example", "https://bank.example/");
        address("bank.example/a b", "https://bank.example/a%20b");
        address(
            "127.0.0.1:61851/frames.html",
            "http://127.0.0.1:61851/frames.html",
        );
        address("localhost:3000", "http://localhost:3000/");
        address("localhost", "http://localhost/");
        address("[::1]:80/x", "http://[::1]/x");
        address("intranet/", "http://intranet/");
        for words in [
            "weather in Izmir",
            "weather",
            "what is https://x",
            "?javascript:x",
            "c++",
        ] {
            assert_eq!(typed(words), Ok(Typed::Search(words.into())), "{words}");
        }
        for refused in [
            "javascript:alert(1)",
            " JavaScript:alert(1)",
            "java\tscript:alert(1)",
            "data:text/html,x",
            "file:///etc/hosts",
            "chrome://settings",
            "about:blank",
            "view-source:https://bank.example",
            "mailto:a@b.example",
            "blob:https://bank.example/1",
            "x-own:1",
            "/etc/hosts",
            "~/secret.html",
            "@history my bank",
            " @gemini words",
            "https://user:pw@bank.example",
            "user:pw@bank.example",
            "user@bank.example",
            "https://",
            "",
            " ",
        ] {
            assert!(typed(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn return_in_the_address_bar_asks_for_the_site() {
        let user = User::that_may(SHOP);
        let go = |text: &str| {
            let before = user.asked().len();
            let bar = bar(text);
            let result = user.with(&showing(SHOP), &bar, |web| {
                fill(web, text.trim());
                send(web, key("return"))
            });
            (result, user.asked()[before..].to_vec())
        };
        let (result, asked) = go("https://bank.example/pay?to=1");
        result.unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("“https://bank.example”"), "{asked:?}");
        assert!(
            asked[0].contains("https://bank.example/pay?to=1"),
            "{asked:?}"
        );
        assert!(user.may(Some(BANK)));
        // It is allowed now, but the question before the steps has left this out.
        let (_, asked) = go("bank.example/other");
        assert!(asked.len() == 1 && asked[0].contains("https://bank.example/other"));
        let (result, asked) = go("my secret words");
        result.unwrap();
        assert!(
            asked.len() == 1 && asked[0].contains("“my secret words”"),
            "{asked:?}"
        );
        assert_eq!(
            go("my secret words").1.len(),
            1,
            "every search is asked for"
        );
        let (result, asked) = go("javascript:alert(1)");
        assert!(result.is_err() && asked.is_empty());

        // Letters and spaces go into it without a question, and nothing is sent when
        // the text is another one by now.
        user.with(&showing(SHOP), &bar("news.example"), |web| {
            send(web, Pressed::of_text("news")).unwrap();
            send(web, Pressed::of_text(" of today")).unwrap();
            assert!(web.still(&bar("shop.example")).is_err());
        });
        // A suggestion cannot be pressed.
        let suggestion = Element {
            in_list: true,
            ..control("AXStaticText", "bank.example", &[])
        };
        let popup = control("AXButton", "x", &["chrome://omnibox-popup.top-chrome/"]);
        for element in [suggestion, popup] {
            user.with(&showing(SHOP), &element, |web| {
                assert_eq!(
                    web.usable(|| Some(element.clone())).unwrap_err(),
                    SUGGESTION
                );
                assert_eq!(web.judge(key("return")).unwrap_err(), SUGGESTION);
            });
        }

        // Switched off, only the scheme counts.
        user.allowed.borrow_mut().all = true;
        assert_eq!(go("https://news.example").1.len(), 0);
        assert_eq!(go("other words").1.len(), 0);
        assert!(go("file:///etc/hosts").0.is_err());
        assert!(go("chrome://settings").0.is_err());
        drop(user);

        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        for text in ["https://bank.example", "some words"] {
            let result = user.with(&showing(SHOP), &bar(text), |web| {
                fill(web, text);
                send(web, key("return"))
            });
            assert!(result.unwrap_err().starts_with("The user did not allow"));
        }
    }

    #[test]
    fn suggestions_are_not_read() {
        let list = node("AXList", "", vec![node("AXStaticText", "My bank", vec![])]);
        let popup = page(
            "chrome://omnibox-popup.top-chrome/",
            vec![node("AXButton", "My other bank", vec![])],
        );
        let root = window(vec![page(SHOP, vec![]), list, popup]);
        let (names, filter) = read(root.clone(), &|a| a == Some(SHOP));
        assert!(names
            .iter()
            .all(|n| !n.contains("bank.") && !n.contains("other bank") && *n != "My bank"));
        assert!(filter.refused.is_empty() && filter.frames.is_empty());
        // They stand beside the page and are none.
        assert_eq!(survey_all(vec![root]).pages, some(&[SHOP]));
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_drag_stays_in_one_allowed_page() {
        let user = User::that_may(SHOP);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(BANK).unwrap());
        // The tabs above, and two pages side by side.
        let place = |address: &str, x: f64| Element {
            page: Some(rect(x, 100.0, 400.0, 500.0)),
            ..control("AXStaticText", "words", &[address])
        };
        let drag = |right: &str, areas: &Areas, path: &[(f64, f64)], stays| {
            let web = Web {
                pages: &|address| user.may(address),
                asks: &|_| panic!("asked"),
                view: &|| showing(SHOP),
                focus: &|| None,
                at: &|(x, y)| {
                    Some(match (y < 100.0, x < 400.0) {
                        (true, _) => control("AXRadioButton", "Cart", &[]),
                        (_, true) => place(SHOP, 0.0),
                        _ => place(right, 400.0),
                    })
                },
                areas: &|| Ok(areas.clone()),
                chosen: &|| CHOSEN.with_borrow(Clone::clone),
                choice: RefCell::default(),
                clicked: Cell::default(),
                behind: Cell::new(false),
                typed: Cell::new(false),
                unasked: Cell::new(false),
                filled: Filled::default(),
                moves: Cell::new(true),
                begun: RefCell::default(),
            };
            web.path(path, stays).map(|spots| spots.len())
        };
        let (left, below, tab) = ((50.0, 200.0), (60.0, 400.0), (50.0, 20.0));
        assert_eq!(drag(BANK, &all(), &[left, below], true), Ok(2));
        for path in [
            &[left, tab][..],
            &[tab, left],
            &[tab, (200.0, 20.0)],
            &[left, tab, below],
            &[left, (500.0, 200.0)],
        ] {
            // The same address on both sides makes no difference.
            for right in [BANK, SHOP] {
                assert_eq!(
                    drag(right, &all(), path, true).unwrap_err(),
                    DRAG,
                    "{path:?}"
                );
            }
        }
        // Out of Chrome.
        assert_eq!(drag(BANK, &all(), &[left, below], false).unwrap_err(), DRAG);
        let closed = Areas {
            frames: vec![rect(40.0, 300.0, 50.0, 50.0)],
            ..all()
        };
        let path = [left, (50.0, 320.0), below];
        assert_eq!(drag(BANK, &closed, &path, true).unwrap_err(), FRAME);
        // There may be more frames on the way.
        let some = Areas::default();
        assert_eq!(
            drag(BANK, &some, &[left, below], true).unwrap_err(),
            TOO_LARGE
        );
    }

    #[test]
    fn every_point_looks_for_the_frames_anew() {
        let user = User::that_may(SHOP);
        // A press at the first point opens a frame under the second one. What is at a
        // point may still be told as before.
        let looks = Cell::new(0);
        let areas = || {
            looks.set(looks.get() + 1);
            Ok(Areas {
                frames: vec![rect(0.0, 50.0, 10.0, 10.0); looks.get() - 1],
                ..all()
            })
        };
        let row = || Some(control("AXStaticText", "Row", &[SHOP]));
        user.within(&|| showing(SHOP), &row, &all(), |web| {
            let web = Web {
                areas: &areas,
                filled: Filled::default(),
                choice: RefCell::default(),
                clicked: Cell::default(),
                typed: Cell::new(false),
                unasked: Cell::new(false),
                moves: Cell::new(true),
                begun: RefCell::default(),
                behind: web.behind.clone(),
                ..*web
            };
            web.point((5.0, 5.0)).unwrap();
            assert_eq!(web.point((5.0, 55.0)).unwrap_err(), FRAME);
        });
    }

    #[test]
    fn in_a_page_too_large_a_point_needs_a_firm_answer() {
        let user = User::that_may(SHOP);
        let turn = Cell::new(0);
        let changing = || {
            turn.set(turn.get() + 1);
            let name = format!("Row {}", turn.get());
            Some(control("AXStaticText", &name, &[SHOP]))
        };
        let steady = || Some(control("AXStaticText", "Row", &[SHOP]));
        let point = |at: &dyn Fn() -> Option<Element>, is_all| {
            let areas = Areas {
                is_all,
                ..Areas::default()
            };
            user.within(&|| showing(SHOP), at, &areas, |web| {
                web.point((1.0, 1.0)).map(|spot| spot.at())
            })
        };
        assert_eq!(point(&changing, true), Ok((1.0, 1.0)));
        assert_eq!(point(&steady, false), Ok((1.0, 1.0)));
        assert_eq!(point(&changing, false).unwrap_err(), UNKNOWN);
        // The first answer may be from before the page was asked.
        let late = || {
            turn.set(turn.get() + 1);
            let around: &[&str] = if turn.get() > 1 {
                &[BANK, SHOP]
            } else {
                &[SHOP]
            };
            Some(control("AXStaticText", "Row", around))
        };
        for is_all in [true, false] {
            turn.set(0);
            assert_eq!(point(&late, is_all).unwrap_err(), FRAME);
        }
    }

    #[test]
    fn only_harmless_keys_go_to_the_address_bar() {
        let user = User::that_may(SHOP);
        let bar = bar("shop.example");
        let judge = |key| user.with(&showing(SHOP), &bar, |web| web.judge(key));
        for combo in [
            "escape",
            "left",
            "right",
            "home",
            "end",
            "backspace",
            "delete",
            "cmd+a",
        ] {
            assert_eq!(judge(key(combo)).unwrap().1, None, "{combo}");
        }
        let opens = user.with(&showing(SHOP), &bar, |web| {
            fill(web, "shop.example");
            web.judge(key("return"))
        });
        assert_eq!(opens.unwrap().1, Some(open("shop.example")));
        for combo in [
            "down",
            "up",
            "pagedown",
            "pageup",
            "tab",
            "shift+tab",
            "space",
            "shift+delete",
            "shift+backspace",
            "ctrl+return",
            "cmd+return",
            "alt+return",
            "shift+return",
            "ctrl+m",
            "ctrl+n",
            "cmd+v",
            "cmd+right",
            "shift+home",
            "ctrl+a",
            "cmd+shift+a",
            "a",
        ] {
            assert_eq!(judge(key(combo)).unwrap_err(), BAR, "{combo}");
        }
        // Texts go there, but no keyword of Chrome.
        for text in ["bank.example", "my words", "a@b"] {
            assert!(judge(Pressed::of_text(text)).is_ok(), "{text}");
        }
        for text in ["\t", "@", " @history"] {
            assert_eq!(judge(Pressed::of_text(text)).unwrap_err(), BAR, "{text}");
            let written = user.with(&showing(SHOP), &bar, |web| web.writes(text));
            assert_eq!(written.unwrap_err(), BAR, "{text}");
        }
        // In a page they are keys like others.
        let field = Element {
            text: Some(String::new()),
            ..control("AXTextField", "Name", &[SHOP])
        };
        user.with(&showing(SHOP), &field, |web| {
            for combo in ["down", "tab", "cmd+v", "a"] {
                assert_eq!(web.judge(key(combo)).unwrap().1, None, "{combo}");
            }
            web.writes("@name").unwrap();
        });
        assert!(user.asked().is_empty());

        // An @ in the middle of a text never comes to the beginning of a part.
        let text = "nineteen letters aaa@shop.example";
        assert_eq!(text.find('@'), Some(20));
        assert_eq!(cut(text), 19);
        assert_eq!(cut("çok kısa"), "çok kısa".len());
        assert_eq!(cut(&"ş".repeat(30)), "ş".repeat(20).len());
        assert_eq!(cut(&"@".repeat(30)), 30);
    }

    #[test]
    fn a_text_stops_when_the_page_moves_the_focus_to_another_site() {
        let user = User::that_may(SHOP);
        let field = |name: &str, around: &[&str]| Element {
            text: Some(String::new()),
            ..control("AXTextField", name, around)
        };
        let goes_on = |begun: &Element, now: &Element| {
            user.with(&showing(SHOP), now, |web| {
                web.begun.replace(Some(begun.clone()));
                web.goes_on()
            })
        };
        let code = field("Code 1", &[SHOP]);
        let filled = Element {
            text: Some("1".into()),
            ..code.clone()
        };
        assert_eq!(goes_on(&code, &filled), Ok(()));
        assert_eq!(goes_on(&code, &field("Code 2", &[SHOP])), Ok(()));
        // A space would press a button.
        let button = control("AXButton", "Pay", &[SHOP]);
        assert_eq!(goes_on(&button, &button), Ok(()));
        for now in [field("Code 2", &[BANK, SHOP]), button, bar("shop.example")] {
            assert_eq!(goes_on(&code, &now).unwrap_err(), LEFT_TEXT);
        }
        assert_eq!(goes_on(&bar(""), &bar("shop")), Ok(()));
        assert_eq!(goes_on(&bar(""), &code).unwrap_err(), LEFT_TEXT);
        assert!(user.asked().is_empty());
    }

    #[test]
    fn words_that_may_follow_a_keyword_are_always_asked_for() {
        let user = User::that_may(SHOP);
        let hint = "keyword of a site";
        let hint = if turkish() { "anahtar kelime" } else { hint };
        for (text, is_told) in [
            ("shop.example/a", false),
            ("shop.example/a b", true),
            ("video shop.example", true),
            ("words", true),
        ] {
            let before = user.asked().len();
            user.with(&showing(SHOP), &bar(text), |web| {
                fill(web, text);
                send(web, key("return")).unwrap();
            });
            let asked = user.asked().split_off(before);
            assert_eq!(asked.len(), 1, "{text}");
            assert_eq!(asked[0].contains(hint), is_told, "{text}");
        }
        for is_address in [false, true] {
            let more = |turkish| with_keyword(Default::default(), is_address, turkish).1;
            assert!(more(false).contains("keyword of a site"));
            assert!(more(true).contains("anahtar kelime"));
        }
    }

    #[test]
    fn behind_others_an_address_of_an_allowed_site_is_asked_for_too() {
        let opens = |behind: bool, user: &User, text: &str| {
            let before = user.asked().len();
            let view = showing(SHOP);
            let bar = bar(text);
            let web = Web {
                pages: &|address| user.may(address),
                asks: &|wish| user.grant(wish),
                view: &|| view.clone(),
                focus: &|| Some(bar.clone()),
                at: &|_| None,
                areas: &|| Ok(all()),
                chosen: &|| Picked::Unknown,
                choice: RefCell::default(),
                clicked: Cell::default(),
                behind: Cell::new(behind),
                typed: Cell::new(false),
                unasked: Cell::new(false),
                filled: Filled::default(),
                moves: Cell::new(true),
                begun: RefCell::default(),
            };
            fill(&web, text);
            let result = send(&web, key("return"));
            (result, user.asked().split_off(before))
        };
        let user = User::that_may(SHOP);
        // Nothing can have been left in the bar there that is not seen.
        let (result, asked) = opens(false, &user, "shop.example/a");
        result.unwrap();
        assert!(asked.len() == 1 && asked[0].contains("https://shop.example/a"));
        let (result, asked) = opens(true, &user, "shop.example/a");
        result.unwrap();
        let more = with_keyword(Default::default(), true, turkish()).1;
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("https://shop.example/a") && asked[0].contains(more.trim()));
        // Those are no words for a search.
        let (_, words) = address_question("https://shop.example/a", turkish());
        assert!(asked[0].contains(&words));
        // One question is enough for a new site, and it tells the same.
        for (behind, text) in [(true, "bank.example"), (false, "news.example/a b")] {
            let (result, asked) = opens(behind, &user, text);
            result.unwrap();
            assert_eq!(asked.len(), 1, "{text}");
            let host = text.split('/').next().unwrap();
            assert!(asked[0].contains(&format!("“https://{host}”")), "{text}");
            assert!(asked[0].contains(more.trim()), "{text}");
        }
        assert!(!opens(false, &user, "shop.example/a").1[0].contains(more.trim()));
        let (_, asked) = opens(false, &user, "plain.example");
        assert!(asked.len() == 1 && !asked[0].contains(more.trim()));
        // With everything allowed nothing is asked.
        user.allowed.borrow_mut().all = true;
        for text in ["shop.example/a", "other.example", "words"] {
            assert_eq!(opens(true, &user, text), (Ok(()), vec![]), "{text}");
        }
        drop(user);

        let user = User::new(|| false);
        let site = Site::of(SHOP).unwrap();
        user.allowed.borrow_mut().sites.insert(site);
        assert!(opens(true, &user, "shop.example/a").0.is_err());
        assert!(opens(true, &user, "bank.example").0.is_err());
        assert!(!user.may(Some(BANK)));
    }

    #[test]
    fn a_new_tab_is_neither_read_nor_used_but_its_address_bar_is() {
        let user = User::that_may(SHOP);
        let google = "https://www.google.com.tr/_/chrome/newtab?ie=UTF-8";
        let search = Site::of(google).unwrap();
        user.allowed.borrow_mut().sites.insert(search);
        for (all, address) in [
            (false, "chrome://newtab/"),
            (false, "chrome://new-tab-page/"),
            (false, "chrome://new-tab-page-third-party/"),
            (false, google),
            (true, "chrome://new-tab-page/"),
            (true, google),
        ] {
            user.allowed.borrow_mut().all = all;
            assert!(!user.may(Some(address)), "{address}");
            // Its search box takes an address as well, and its tiles tell the history.
            let search = Element {
                text: Some("bank.example".into()),
                ..control("AXComboBox", "Search", &[address])
            };
            let tile = control("AXLink", "My bank", &[address]);
            for element in [&search, &tile] {
                assert!(!element.is_address_bar());
                user.with(&showing(address), element, |web| {
                    web.before(&step(json!({"key": "return"}))).unwrap();
                    for pressed in [key("return"), key("a"), Pressed::of_text("a")] {
                        assert_eq!(web.judge(pressed).unwrap_err(), NEW_TAB, "{address}");
                    }
                    assert_eq!(web.writes("a").unwrap_err(), NEW_TAB);
                    assert_eq!(web.point((1.0, 1.0)).unwrap_err(), NEW_TAB);
                    let drag = web.path(&[(1.0, 1.0), (2.0, 2.0)], true);
                    assert_eq!(drag.unwrap_err(), NEW_TAB);
                });
            }
            // The address bar leads on from there.
            user.with(&showing(address), &bar("shop.example"), |web| {
                assert_eq!(web.page(), Ok(false));
                fill(web, "shop.example");
                assert_eq!(
                    web.judge(key("return")).unwrap().1,
                    Some(open("shop.example"))
                );
            });
        }
        user.allowed.borrow_mut().all = false;
        let pages = |address: Option<&str>| user.may(address);
        let tile = || vec![node("AXLink", "My bank", vec![])];
        let (names, filter) = read(window(vec![page("chrome://new-tab-page/", tile())]), &pages);
        assert!(!names.contains(&"My bank") && names.contains(&"Address and search bar"));
        assert!(filter.new_tab && !filter.is_empty() && filter.tops.is_empty());
        assert_eq!(filter.problem(), None);
        // Beside another page.
        let both = vec![
            page(SHOP, vec![node("AXButton", "Buy", vec![])]),
            page("chrome://new-tab-page/", tile()),
        ];
        let (names, filter) = read(window(both), &pages);
        assert!(names.contains(&"Buy") && !names.contains(&"My bank"));
        assert!(filter.new_tab && filter.tops.len() == 1 && filter.problem().is_none());
        // One that a page has in a frame is a frame.
        let framed = control("AXLink", "My bank", &["chrome://new-tab-page/", SHOP]);
        user.with(&showing(SHOP), &framed, |web| {
            assert_eq!(web.point((1.0, 1.0)).unwrap_err(), FRAME);
        });
        // A page that has become one while it was read.
        assert_eq!(refusal(Some("chrome://newtab/")), NEW_TAB);

        let screen = rect(0.0, 0.0, 800.0, 600.0);
        let alone = Areas {
            new_tab: true,
            ..all()
        };
        assert_eq!(alone.for_picture(false, &screen).unwrap_err(), NEW_TAB);
        let shop = rect(0.0, 80.0, 400.0, 520.0);
        let beside = Areas {
            pages: vec![shop],
            ..alone
        };
        assert_eq!(beside.for_picture(false, &screen), Ok(vec![shop]));
    }

    #[test]
    fn a_field_whose_window_is_unknown_gets_no_key() {
        let user = User::that_may(SHOP);
        let field = Element {
            is_whole: false,
            ..bar("notes.txt")
        };
        user.with(&showing(SHOP), &field, |web| {
            let filled = web.fill_bar("notes.txt", |_| panic!("sent"));
            assert_eq!(filled.unwrap_err(), UNKNOWN);
        });
    }

    #[test]
    fn a_sheet_with_a_field_on_a_panel_for_files_is_part_of_it() {
        let browser = || window(vec![page(SHOP, vec![])]);
        let button = || node("AXButton", "Go", vec![]);
        let sheet = |inner| node("AXSheet", "", vec![node("AXGroup", "", inner)]);
        let folder = || sheet(vec![button(), node("AXTextField", "Name", vec![])]);
        let panel = |identifier| Fake {
            identifier,
            subrole: STANDARD,
            ..node("AXWindow", "", vec![button()])
        };
        for identifier in ["open-panel", "save-panel"] {
            let over = |front: Fake| {
                view_of(front, Some(panel(identifier)), vec![browser()], || {
                    Some(browser())
                })
            };
            let view = over(folder());
            assert!(!view.asks, "{identifier}");
            assert_eq!(view.pages, some(&[SHOP]));
            assert_eq!(
                part_of_panel(&folder(), Some(&panel(identifier))),
                Some(Part::Sheet)
            );
            // Such as whether a file is to be replaced.
            let replace = sheet(vec![button(), button()]);
            assert!(over(replace).asks, "{identifier}");
            // One that is too large to look through.
            let large =
                sheet([vec![button(); 700], vec![node("AXTextField", "", vec![])]].concat());
            assert!(over(large).asks);
        }
        // Over the browser itself a field makes no difference.
        assert!(view_of(folder(), Some(browser()), vec![], || None).asks);
        assert_eq!(
            part_of_panel(&folder(), Some(&browser())).or(part_of_panel(&folder(), None)),
            None
        );
    }

    /// What is described when these stand in each other, from inside to outside.
    fn described(chain: &[(&'static str, Option<&'static str>)]) -> Element {
        let nest = |outer: Option<Fake>, (role, address): &(&'static str, _)| {
            Some(Fake {
                address: *address,
                outer: outer.map(Box::new),
                ..node(role, "", vec![])
            })
        };
        describe(chain.iter().rev().fold(None, nest).unwrap(), true)
    }

    #[test]
    fn what_holds_the_window_does_not_make_its_bars_a_part_of_the_page() {
        // Measured in Chrome 159: the outermost group has the address of the page.
        let outside = |page| {
            [
                ("AXGroup", None),
                ("AXGroup", None),
                ("AXGroup", Some(page)),
                ("AXWindow", None),
                ("AXApplication", None),
            ]
        };
        let bars = [
            ("AXTextField", None),
            ("AXGroup", None),
            ("AXToolbar", None),
        ];
        let in_bars = |page| described(&[&bars[..], &outside(page)].concat());
        let user = User::that_may(SHOP);
        for page in [SHOP, "chrome://newtab/"] {
            let bar = in_bars(page);
            assert_eq!(bar.around, vec![], "{page}");
            assert!(bar.is_address_bar() && bar.is_whole);
            user.with(&showing(SHOP), &bar, |web| {
                web.typed.set(true);
                assert_eq!(web.judge(key("return")).unwrap_err(), FILL_FIRST);
                assert_eq!(web.judge(key("tab")).unwrap_err(), BAR);
            });
        }
        // While a page loads the address of the one before stays there. The bars wait for
        // that, but what is in the page can be used, also when only its source is shown.
        let in_page = |page| {
            described(
                &[
                    &[("AXButton", None), ("AXWebArea", Some(SHOP))],
                    &outside(page)[..],
                ]
                .concat(),
            )
        };
        for before in [
            BANK,
            "view-source:https://shop.example/cart",
            "chrome://settings/",
        ] {
            user.with(&showing(SHOP), &in_page(before), |web| {
                web.point((1.0, 1.0)).unwrap();
                web.judge(key("a")).unwrap();
            });
            user.with(&showing(SHOP), &in_bars(before), |web| {
                assert_eq!(web.judge(key("escape")).unwrap_err(), OLD_BARS, "{before}");
                assert_eq!(web.point((1.0, 1.0)).unwrap_err(), OLD_BARS, "{before}");
            });
        }
        let turn = Cell::new(0);
        let loads = || match turn.replace(turn.get() + 1) {
            0..3 => Some(in_bars(BANK)),
            _ => Some(in_bars(SHOP)),
        };
        user.within(&|| showing(SHOP), &loads, &all(), |web| {
            assert!(web.judge(key("escape")).unwrap().0.is_address_bar());
            turn.set(0);
            web.point((1.0, 1.0)).unwrap();
            turn.set(0);
            assert_eq!(web.bar(), Ok(Some(String::new())));
        });
        // A page and the frames in it, one of them with the role "presentation".
        let area = [("AXWebArea", Some(SHOP)), ("AXScrollArea", None)];
        let button = [("AXButton", None)];
        let around =
            |inner: &[_], area: &[_]| described(&[inner, area, &outside(SHOP)].concat()).around;
        assert_eq!(around(&button, &area), some(&[SHOP]));
        for role in ["AXWebArea", "AXGroup"] {
            let frame = [("AXTextField", None), (role, Some(BANK)), ("AXGroup", None)];
            assert_eq!(around(&frame, &area), some(&[BANK, SHOP]), "{role}");
        }
        // One that does not tell its address stays unknown.
        assert_eq!(around(&button, &[("AXWebArea", None)]), [None]);
    }

    #[test]
    fn a_page_behind_the_bar_may_change_its_address_during_a_question() {
        let user = User::that_may(SHOP);
        let now = RefCell::new(Element {
            outside: some(&[SHOP]),
            ..bar("shop.example")
        });
        let focus = || Some(now.borrow().clone());
        user.within(&|| showing(SHOP), &focus, &all(), |web| {
            fill(web, "shop.example");
            let (element, wish) = web.judge(key("return")).unwrap();
            assert_eq!(wish, Some(open("shop.example")));
            now.borrow_mut().outside = some(&["https://shop.example/other"]);
            web.still(&element).unwrap();
            // Not so another text in it.
            now.borrow_mut().text = Some("bank.example".into());
            assert_eq!(web.still(&element).unwrap_err(), MOVED_FOCUS);
        });
    }

    #[test]
    fn what_stands_in_a_message_of_chrome_is_described_as_such() {
        let nest = |chain: Vec<Fake>| {
            let nest = |outer: Option<Fake>, inner: Fake| {
                Some(Fake {
                    outer: outer.map(Box::new),
                    ..inner
                })
            };
            describe(chain.into_iter().rev().fold(None, nest).unwrap(), true)
        };
        let place = rect(800.0, 250.0, 60.0, 30.0);
        let cancel = || Fake {
            place: Some(place),
            ..node("AXButton", "Cancel", vec![])
        };
        let browser = || window(vec![]);
        for kind in [ALERT, DIALOG] {
            let own = nest(vec![cancel(), dialog(kind), browser()]);
            assert!(own.in_dialog && own.is_whole, "{kind}");
            assert_eq!((&*own.name, own.place), ("Cancel", Some(place)));
            // One that a page draws is a part of it.
            let of_page = nest(vec![cancel(), dialog(kind), page_below(), browser()]);
            assert!(!of_page.in_dialog, "{kind}");
            assert_eq!(of_page.page, page_below().place);
        }
        assert!(!nest(vec![cancel(), infobars(), browser()]).in_dialog);
    }

    #[test]
    fn the_find_bar_is_no_address_bar() {
        let user = User::that_may(SHOP);
        let find = Element {
            is_other: true,
            ..bar("javascript:x")
        };
        user.with(&showing(SHOP), &find, |web| {
            web.typed.set(true);
            assert_eq!(web.judge(key("return")).unwrap().1, None);
            web.judge(key("shift+return")).unwrap();
        });
        // Nor is a field of a page.
        let field = Element {
            text: Some(String::new()),
            ..control("AXTextField", "Size", &[SHOP])
        };
        assert!(!field.is_address_bar());
        // Whatever is not known counts as the address bar, wherever it stands.
        assert!(bar("").is_address_bar());
        for (subrole, in_toolbar, in_panel, is_other) in [
            ("", true, false, false),
            ("", false, false, false),
            ("AXUnknown", false, false, false),
            ("AXSearchField", true, false, false),
            ("AXSearchField", false, false, true),
            ("", false, true, true),
            ("AXSearchField", true, true, true),
        ] {
            let found = is_other_field(subrole, in_toolbar, in_panel);
            assert_eq!(found, is_other, "{subrole} {in_toolbar} {in_panel}");
        }
    }

    #[test]
    fn what_the_address_bar_holds_is_not_told() {
        let held = || Some("bank.example/account".to_string());
        assert_eq!(told(held(), "AXTextField", || false), None);
        assert_eq!(told(held(), "AXComboBox", || false), None);
        assert_eq!(told(held(), "AXTextField", || true), held());
        assert_eq!(told(held(), "AXCheckBox", || false), held());
        for error in [FILL_FIRST, NOT_FILLED, BAR] {
            assert!(!error.contains("{") && !error.contains("example"));
        }
    }

    #[test]
    fn return_opens_only_what_was_just_filled_in() {
        let user = User::that_may(SHOP);
        let field = bar("shop.example");
        let after = |steps: &[serde_json::Value], text: &str| {
            user.with(&showing(SHOP), &field, |web| {
                web.filled.text.replace(Some(text.into()));
                for value in steps {
                    web.before(&step(value.clone())).unwrap();
                }
                web.judge(key("return"))
            })
        };
        let enter = json!({"key": "return"});
        let wait = json!({"wait_ms": 1});
        for steps in [
            vec![enter.clone()],
            vec![
                wait.clone(),
                json!({"wait_text": "x"}),
                json!({"key": "enter"}),
            ],
        ] {
            assert!(after(&steps, "shop.example").is_ok(), "{steps:?}");
        }
        for between in [
            json!({"key": "left"}),
            json!({"key": "escape"}),
            json!({"type": "a"}),
            json!({"press": "Back"}),
            json!({"click": [1, 2]}),
            json!({"scroll": [1, 2, 3]}),
            json!({"menu": ["File", "New Tab"]}),
            json!({"fill": {"Name": "a"}}),
            // It has been opened by then.
            enter.clone(),
        ] {
            let error = after(&[between.clone(), enter.clone()], "shop.example");
            assert_eq!(error.unwrap_err(), FILL_FIRST, "{between}");
        }
        // Nothing was filled, or something else than what is there.
        assert_eq!(
            after(std::slice::from_ref(&enter), "shop.exam").unwrap_err(),
            FILL_FIRST
        );
        let typed = json!({"type": "\n"});
        assert_eq!(after(&[typed], "shop.example").unwrap_err(), FILL_FIRST);
        user.with(&showing(SHOP), &field, |web| {
            web.before(&step(enter.clone())).unwrap();
            assert_eq!(web.judge(key("return")).unwrap_err(), FILL_FIRST);
            // Another field that is filled in the same step.
            web.filled.text.replace(Some("shop.example".into()));
            web.writes("a").unwrap();
            assert!(!web.has_filled());
            web.filled.text.replace(Some("shop.example".into()));
            web.judge(Pressed::of_text("a")).unwrap();
            assert!(!web.has_filled());
            // The same step may be sent once more, if nothing has gone out.
            fill(web, "shop.example");
            assert!(web.judge(key("return")).is_ok() && web.judge(key("return")).is_ok());
        });
        assert!(user.asked().is_empty());
    }

    /// An address bar as omnibox_edit_model.cc describes it.
    #[derive(Default)]
    struct Bar {
        text: String,
        /// Not to be seen in the text.
        keyword: bool,
        popup: bool,
        all: bool,
        in_page: bool,
        /// What Chrome completes.
        history: &'static str,
        sent: Vec<String>,
    }
    impl Bar {
        fn take(&mut self, input: Input) {
            match input {
                Input::Key(combo) => {
                    self.sent.push(combo.into());
                    assert!(
                        !self.in_page || combo == "cmd+l",
                        "{combo} went to the page"
                    );
                    match combo {
                        "escape" if self.popup => self.popup = false,
                        "escape" => {
                            self.in_page = self.text == "shop.example";
                            (self.keyword, self.text) = (false, "shop.example".into());
                        }
                        "cmd+l" => (self.in_page, self.all) = (false, true),
                        "cmd+a" => self.all = true,
                        "delete" => {
                            let kept = self.text.len() - self.history.len();
                            self.text.truncate(kept);
                        }
                        "backspace" => self.text.clear(),
                        _ => panic!("{combo}"),
                    }
                }
                Input::Text(text) => {
                    assert!(self.all && !self.in_page);
                    self.sent.push("text".into());
                    self.popup = true;
                    self.text = match text.strip_prefix("video ") {
                        // As it is typed letter by letter.
                        Some(words) => {
                            self.keyword = true;
                            words.into()
                        }
                        None => format!("{text}{}", self.history),
                    };
                }
            }
        }
    }

    #[test]
    fn filling_the_address_bar_leaves_no_keyword_before_it() {
        let user = User::that_may(SHOP);
        let fill = |state: Bar, text: &str| {
            let state = RefCell::new(state);
            let focus = || {
                let state = state.borrow();
                Some(match state.in_page {
                    // Not even the site there has to be allowed.
                    true => control("AXWebArea", "", &[BANK, SHOP]),
                    false => bar(&state.text),
                })
            };
            let (result, filled) = user.within(&|| showing(SHOP), &focus, &all(), |web| {
                let result = web.fill_bar(text, |input| {
                    state.borrow_mut().take(input);
                    Ok(())
                });
                (result, web.has_filled())
            });
            assert_eq!(result.is_ok(), filled);
            (result, state.into_inner())
        };
        let left = |keyword, popup| Bar {
            text: "some words".into(),
            keyword,
            popup,
            ..Bar::default()
        };
        let (result, state) = fill(left(true, true), "bank.example");
        result.unwrap();
        assert!(!state.keyword && state.text == "bank.example");
        let all = ["escape", "escape", "cmd+l", "cmd+a", "text"];
        assert_eq!(state.sent, all);
        // The second Escape is not for the page.
        let untouched = Bar {
            text: "shop.example".into(),
            ..Bar::default()
        };
        let (result, state) = fill(untouched, "bank.example");
        result.unwrap();
        assert_eq!(state.sent, ["escape", "cmd+l", "cmd+a", "text"]);
        // What Chrome completes is taken away.
        let completes = Bar {
            history: "/my-account",
            ..left(false, false)
        };
        let (result, state) = fill(completes, "bank.example");
        result.unwrap();
        assert_eq!(
            (&*state.text, state.sent.last().unwrap().as_str()),
            ("bank.example", "delete")
        );
        // A keyword in the text itself has gone out of sight.
        let (result, state) = fill(left(false, false), "video shop.example");
        assert_eq!(result.unwrap_err(), NOT_FILLED);
        assert!(state.keyword);
        let (result, state) = fill(left(false, false), "@history my bank");
        assert_eq!(result.unwrap_err(), BAR);
        assert!(state.sent.is_empty());
        let (result, state) = fill(left(false, false), "");
        result.unwrap();
        assert_eq!(state.text, "");
    }

    #[test]
    fn return_in_a_field_is_asked_for_once() {
        let user = User::that_may(SHOP);
        let field = Element {
            text: Some("a".into()),
            ..control("AXTextField", "Message", &[SHOP])
        };
        let wish = |typed: bool, pressed: Pressed| {
            user.with(&showing(SHOP), &field, |web| {
                web.typed.set(typed);
                web.judge(pressed).unwrap().1
            })
        };
        let asked = Some(Wish::Return("Message".into()));
        assert_eq!(wish(false, key("return")), asked);
        // These were in the question before the steps.
        assert_eq!(wish(true, key("return")), None);
        assert_eq!(wish(false, key("shift+return")), None);
        assert_eq!(wish(false, Pressed::of_text("\n")), None);
        // This one is not taken for a Return there.
        assert_eq!(wish(true, key("ctrl+m")), asked);

        let steps =
            json!([{"click": "Message"}, {"key": "return"}, {"type": "a"}, {"key": "return"}]);
        let steps: Vec<Step> = serde_json::from_value(steps).unwrap();
        assert_eq!(policy::risky_steps(&steps, false).len(), 1);
        user.with(&showing(SHOP), &field, |web| {
            for (step, wishes) in steps.iter().zip([None, Some(true), None, Some(false)]) {
                web.before(step).unwrap();
                if let Some(wishes) = wishes {
                    assert_eq!(web.judge(key("return")).unwrap().1.is_some(), wishes);
                }
            }
        });
        user.grant(&Wish::Return("Message".into())).unwrap();
        assert!(user.asked()[0].contains("“Message”"));
    }

    fn steps(value: serde_json::Value) -> Vec<Step> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn return_in_the_address_bar_is_left_out_of_the_question_before() {
        let bar = "Address and search bar";
        let fill = || json!({"fill": {bar: "shop.example"}});
        let enter = || json!({"key": "return"});
        let left_out = |value| {
            let steps = steps(value);
            let found = opens(&steps).into_iter();
            found.map(|(i, n)| (i, n.to_string())).collect::<Vec<_>>()
        };
        assert_eq!(left_out(json!([fill(), enter()])), [(1, bar.into())]);
        let waits = json!([fill(), {"wait_ms": 5}, {"wait_text": "a"}, enter(), enter()]);
        assert_eq!(left_out(waits), [(3, bar.into())]);
        for other in [
            json!([enter(), fill()]),
            json!([fill(), {"press": "Go"}, enter()]),
            json!([fill(), {"type": "a"}, enter()]),
            json!([fill(), {"key": "tab"}, enter()]),
            json!([fill(), {"key": "cmd+return"}]),
            json!([fill(), {"type": "\n"}]),
            json!([{"fill": {bar: "a", "Message": "b"}}, enter()]),
        ] {
            assert_eq!(left_out(other.clone()), [], "{other}");
        }

        // Only that one, and only once it is known to be the address bar.
        let all = json!([fill(), enter(), {"press": "Send"}, {"type": "a"}, enter()]);
        let mut all = steps(all);
        assert_eq!(policy::risky_steps(&all, true).len(), 3);
        all[1] = Step::Open;
        let rest = policy::risky_steps(&all, true);
        assert_eq!(rest, ["press “Send”", "press return"]);
        let field = |name: &str, is_bar| (name.to_string(), is_bar);
        assert!(means_bar(&[field(bar, true)], bar));
        assert!(means_bar(&[field("Find", false), field(bar, true)], bar));
        for fields in [
            vec![],
            vec![field(bar, false)],
            vec![field(bar, true), field(bar, false)],
            vec![field("Adres", true)],
        ] {
            assert!(!means_bar(&fields, bar), "{fields:?}");
        }
    }

    #[test]
    fn a_return_that_was_left_out_is_asked_for_wherever_it_goes() {
        let user = User::that_may(SHOP);
        let field = Element {
            text: Some("a".into()),
            ..control("AXTextField", "Address and search bar", &[SHOP])
        };
        let button = control("AXButton", "More", &[SHOP]);
        let page = control("AXWebArea", "Cart", &[SHOP]);
        let wish = |focus: &Element, unasked| {
            user.with(&showing(SHOP), focus, |web| {
                web.typed.set(true);
                web.unasked.set(unasked);
                web.judge(key("return")).unwrap().1
            })
        };
        let name = || "Address and search bar".to_string();
        assert_eq!(wish(&field, true), Some(Wish::Return(name())));
        assert_eq!(wish(&button, true), Some(Wish::Press("More".into())));
        assert_eq!(wish(&page, true), Some(Wish::Press("Cart".into())));
        for focus in [field, button, page] {
            assert_eq!(wish(&focus, false), None);
        }
    }

    #[test]
    fn nobody_is_asked_about_steps_that_a_question_stops() {
        let asks = View {
            asks: true,
            ..showing(SHOP)
        };
        let alone = View {
            asks: true,
            ..View::default()
        };
        let press = steps(json!([{"press": "Allow"}, {"wait_ms": 1}]));
        let waits = steps(json!([{"wait_text": "Done"}, {"press": "Allow"}]));
        assert!(serde_json::from_value::<Step>(json!("open")).is_err());
        for (view, steps, is_refused) in [
            (&asks, Some(&press), true),
            (&asks, Some(&waits), false),
            (&asks, Some(&vec![]), false),
            // It can still be looked at.
            (&asks, None, false),
            (&showing(SHOP), Some(&press), false),
            // Nothing is known of the page behind it.
            (&alone, None, true),
            (&alone, Some(&waits), true),
        ] {
            assert_eq!(
                is_refused_now(view, steps.map(Vec::as_slice)),
                is_refused,
                "{view:?} {steps:?}"
            );
            // Not even about the site.
            let user = User::new(|| true);
            let mut allowed = user.allowed.borrow_mut();
            let result = allow(
                &mut allowed,
                &user.ask,
                CHROME,
                view,
                steps.cloned(),
                |_| true,
            );
            assert_eq!(result.is_err(), is_refused);
            assert_eq!(user.asked().len(), usize::from(!is_refused));
        }
    }

    #[test]
    fn only_a_return_in_the_address_bar_is_left_out() {
        let steps = steps(json!([
            {"fill": {"Message": "a"}}, {"key": "return"},
            {"fill": {"Address and search bar": "a"}}, {"key": "return"}
        ]));
        let left_out = |steps| {
            let user = User::that_may(SHOP);
            let mut allowed = user.allowed.borrow_mut();
            let is_bar = |name: &str| name == "Address and search bar";
            let view = showing(SHOP);
            allow(&mut allowed, &user.ask, CHROME, &view, steps, is_bar).unwrap()
        };
        let steps = left_out(Some(steps)).unwrap();
        let marked = steps.iter().map(|step| matches!(step, Step::Open));
        assert_eq!(marked.collect::<Vec<_>>(), [false, false, false, true]);
        // Only the other one is in the question before.
        assert_eq!(policy::risky_steps(&steps, false), ["press return"]);
        assert!(left_out(None).is_none());
        let user = User::new(|| false);
        let mut allowed = user.allowed.borrow_mut();
        let view = showing(SHOP);
        assert!(allow(&mut allowed, &user.ask, CHROME, &view, None, |_| true).is_err());
    }

    #[test]
    fn spaces_within_a_text_do_not_wait() {
        let user = User::that_may(SHOP);
        // Such as a field that counts its letters, and changes all the time.
        let turn = Cell::new(0);
        let focus = || {
            turn.set(turn.get() + 1);
            Some(Element {
                text: Some(turn.get().to_string()),
                ..control("AXTextArea", "Message", &[SHOP])
            })
        };
        user.within(&|| showing(SHOP), &focus, &all(), |web| {
            web.judge(Pressed::of_text("a b")).unwrap();
            let before = turn.get();
            let started = Instant::now();
            for _ in 0..10 {
                web.judge(Pressed::of_text("a b")).unwrap();
            }
            assert_eq!(turn.get() - before, 10);
            assert!(started.elapsed() < Duration::from_millis(200));
        });
        // Behind a tab the focus may still be on its way to a button.
        let turn = Cell::new(0);
        let focus = || {
            turn.set(turn.get() + 1);
            Some(match turn.get() {
                1..=3 => Element {
                    text: Some(String::new()),
                    ..control("AXTextField", "Name", &[SHOP])
                },
                _ => control("AXButton", "Delete", &[SHOP]),
            })
        };
        user.within(&|| showing(SHOP), &focus, &all(), |web| {
            web.moves.set(false);
            web.judge(Pressed::of_text(" ")).unwrap();
            web.judge(Pressed::of_text("\t")).unwrap();
            let wish = web.judge(Pressed::of_text(" ")).unwrap().1;
            assert_eq!(wish, Some(Wish::Press("Delete".into())));
        });
    }

    #[test]
    fn a_window_without_a_page_counts_as_a_question() {
        let browser = || window(vec![page(SHOP, vec![])]);
        // Whatever it calls itself.
        let ok = || vec![node("AXGroup", "", vec![node("AXButton", "OK", vec![])])];
        for subrole in ["AXDialog", "AXFloatingWindow", "", "AXUnknown"] {
            let own = Fake {
                subrole,
                ..node("AXWindow", "", ok())
            };
            let view = view_of(own, None, vec![browser()], || Some(browser()));
            assert!(view.asks, "{subrole}");
            assert_eq!(view.pages, some(&[SHOP]));
        }
        let sheet = |identifier| Fake {
            identifier,
            ..node("AXSheet", "", ok())
        };
        assert!(view_of(sheet(""), Some(browser()), vec![], || None).asks);
        // Panels of macOS are used like the window they belong to.
        for identifier in ["open-panel", "save-panel"] {
            let view = view_of(sheet(identifier), Some(browser()), vec![], || None);
            assert!(!view.asks);
            assert_eq!(view.pages, some(&[SHOP]));
            for subrole in [STANDARD, "AXDialog"] {
                let own = Fake {
                    subrole,
                    identifier,
                    ..node("AXWindow", "", ok())
                };
                let view = view_of(own, None, vec![browser()], || Some(browser()));
                assert!(!view.asks);
                assert_eq!(view.pages, some(&[SHOP]));
            }
        }
        for identifier in ["open-panel", ""] {
            let own = Fake {
                subrole: STANDARD,
                identifier,
                ..node("AXWindow", "", ok())
            };
            assert_eq!(needs_page(&own), identifier.is_empty());
        }
        // A browser window that is still loading asks nothing, and one of another kind
        // with a page is judged by that.
        let view = survey_all(vec![window(vec![])]);
        assert!(!view.asks && view.pages.is_empty());
        let view = survey_all(vec![node("AXWindow", "", vec![page(BANK, vec![])])]);
        assert!(!view.asks && view.pages == some(&[BANK]));

        // Another window may have its question deep inside.
        let deep = |inner: Fake| (0..8).fold(inner, |inner, _| node("AXGroup", "", vec![inner]));
        let other = |inner| node("AXWindow", "", vec![deep(inner)]);
        let question = other(dialog("AXApplicationDialog"));
        assert!(survey_all(vec![browser(), question]).asks);
        assert!(!survey_all(vec![browser(), other(node("AXButton", "", vec![]))]).asks);
        // One that is too large to look through closes the window.
        let large = node("AXWindow", "", vec![node("AXGroup", "", vec![]); 700]);
        assert!(survey_all(vec![browser(), large]).pages.contains(&None));
    }

    #[test]
    fn a_picture_shows_only_the_pages() {
        let screen = rect(100.0, 100.0, 800.0, 600.0);
        let open = Areas {
            pages: vec![rect(100.0, 180.0, 800.0, 520.0)],
            frames: vec![rect(100.0, 5000.0, 10.0, 10.0)],
            ..all()
        };
        assert_eq!(open.for_picture(false, &screen), Ok(open.pages.clone()));
        assert_eq!(open.for_picture(true, &screen).unwrap_err(), QUESTION);
        for areas in [
            Areas {
                suggests: true,
                ..open.clone()
            },
            Areas {
                is_all: false,
                ..open.clone()
            },
            Areas {
                frames: vec![rect(200.0, 200.0, 10.0, 10.0)],
                ..open.clone()
            },
            Areas {
                pages: vec![],
                ..open.clone()
            },
        ] {
            assert!(areas.for_picture(false, &screen).is_err(), "{areas:?}");
        }
        // What may be the suggestions is noticed, in either way of drawing them.
        let list = node("AXList", "", vec![]);
        let popup = page("chrome://omnibox-popup.top-chrome/", vec![]);
        for shown in [list, popup] {
            let (_, filter) = read(window(vec![page(SHOP, vec![]), shown]), &|a| {
                a == Some(SHOP)
            });
            assert_eq!((filter.lists.len(), filter.tops.len()), (1, 1));
        }
    }

    #[test]
    fn the_bookmarks_bar_is_told_from_the_address_bar() {
        let field = node("AXTextField", "Address and search bar", vec![]);
        let back = node("AXButton", "Back", vec![]);
        let bar = node(
            "AXToolbar",
            "",
            vec![back, node("AXGroup", "", vec![field])],
        );
        assert!(!holds_bookmarks(&bar));
        let mine = node("AXToolbar", "", vec![node("AXButton", "My diary", vec![])]);
        assert!(holds_bookmarks(&mine));
        // A press there does not tell its name either.
        let user = User::that_may(SHOP);
        for element in [
            Element {
                is_bookmark: true,
                ..control("AXButton", "Delete my diary", &[])
            },
            control("AXRadioButton", "Delete my diary", &[]),
        ] {
            let spot = user.with(&showing(SHOP), &element, |web| web.point((1.0, 1.0)));
            assert!(spot.unwrap().is_private());
        }
    }

    #[test]
    fn waiting_for_a_text_goes_on_while_a_page_loads() {
        let user = User::that_may(SHOP);
        let wait: Step = serde_json::from_value(json!({"wait_text": "Done"})).unwrap();
        let before = |view: &View| {
            user.with(view, &control("AXWebArea", "", &[SHOP]), |web| {
                (web.before(&wait), web.loads())
            })
        };
        let started = Instant::now();
        let unknown = View {
            pages: vec![None],
            ..View::default()
        };
        for view in [
            View::default(),
            unknown,
            showing("about:blank"),
            showing(SHOP),
        ] {
            assert_eq!(before(&view), (Ok(()), true), "{view:?}");
        }
        assert!(started.elapsed() < LOADS);
        let (result, loads) = before(&showing(BANK));
        assert!(result.unwrap_err().contains("https://bank.example") && !loads);
    }

    // ------------------------------------------------------ panels for files

    const LETTER: &str = "file:///Users/ada/My%20files/letter.txt";
    const FOLDER: &str = "file:///Users/ada/My%20files/";
    /// One that every Mac has, so it is known to be no link.
    const PLAIN: &str = "file:///System/Library/CoreServices/SystemVersion.plist";
    fn files(addresses: &[&str]) -> Picked {
        Picked::of(&some(addresses))
    }
    fn choose(picked: Picked) {
        CHOSEN.set(picked);
    }
    fn over(address: &str) -> View {
        View {
            panel: true,
            is_theirs: true,
            ..showing(address)
        }
    }
    fn in_panel(part: Part, role: &str, name: &str) -> Element {
        Element {
            panel: Some(part),
            ..control(role, name, &[])
        }
    }
    fn row(address: &str) -> Element {
        Element {
            item: Some(address.into()),
            ..in_panel(Part::Itself, "AXTextField", "")
        }
    }
    fn list() -> Element {
        in_panel(Part::Itself, "AXOutline", "")
    }
    fn open_button() -> Element {
        Element {
            chooses: true,
            ..in_panel(Part::Itself, "AXButton", "Aç")
        }
    }
    const AT: (f64, f64) = (5.0, 5.0);
    /// Clicks as `hands` does. The answer is how many presses were sent.
    fn click(web: &Web, count: i64) -> Result<i64, String> {
        let aim = web.aim(AT, web.is_twice(count))?;
        if let Some(wish) = &aim.wish {
            (web.asks)(wish)?;
        }
        (1..=count).try_for_each(|n| web.is_still(&aim, n))?;
        Ok(count)
    }

    #[test]
    fn a_key_that_gives_a_file_to_a_site_is_asked_for() {
        const ASKED: [&str; 11] = [
            "return",
            "enter",
            "cmd+return",
            "shift+enter",
            "ctrl+m",
            "ctrl+j",
            "ctrl+o",
            "cmd+o",
            "cmd+down",
            "cmd+shift+down",
            "space",
        ];
        choose(files(&[LETTER]));
        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        for focus in [
            list(),
            open_button(),
            in_panel(Part::Itself, "AXButton", ""),
        ] {
            user.with(&over(SHOP), &focus, |web| {
                for combo in ASKED {
                    let before = user.asked().len();
                    let error = send(web, key(combo)).unwrap_err();
                    assert!(
                        error.contains("did not allow this file"),
                        "{combo}: {error}"
                    );
                    let asked = user.asked().split_off(before);
                    assert_eq!(asked.len(), 1, "{combo}");
                    for part in ["letter.txt", "/Users/ada/My files/", "https://shop.example"] {
                        assert!(asked[0].contains(part), "{combo}: {asked:?}");
                    }
                }
                assert!(send(web, Pressed::of_text("\n")).is_err());
                let before = user.asked().len();
                for combo in [
                    "down",
                    "tab",
                    "escape",
                    "cmd+a",
                    "cmd+shift+g",
                    "cmd+up",
                    "x",
                ] {
                    assert_eq!(send(web, key(combo)), Ok(()), "{combo}");
                }
                assert_eq!(user.asked().len(), before);
            });
        }
        // Also when the Return was left out of the question before the steps, or covered.
        user.with(&over(SHOP), &list(), |web| {
            web.before(&Step::Open).unwrap();
            assert!(send(web, key("return")).is_err());
            web.typed.set(true);
            assert!(send(web, key("return")).is_err());
        });
        // A space in the field for the name is one.
        let field = Element {
            text: Some("a".into()),
            ..in_panel(Part::Itself, "AXTextField", "Save As:")
        };
        user.with(&over(SHOP), &field, |web| {
            assert_eq!(send(web, Pressed::of_text("my letter")), Ok(()));
            assert!(send(web, key("return")).is_err());
            assert_eq!(web.writes("a\n").unwrap_err(), NO_BREAK);
        });
    }

    #[test]
    fn return_in_the_sheet_that_goes_to_a_folder_asks_nothing() {
        choose(files(&[LETTER]));
        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        let field = Element {
            text: Some("/Users/ada".into()),
            ..in_panel(Part::Sheet, "AXTextField", "")
        };
        user.with(&over(SHOP), &field, |web| {
            web.before(&Step::Open).unwrap();
            assert_eq!(send(web, key("return")), Ok(()));
        });
        assert!(user.asked().is_empty());
        // While it closes, the next one would go to the panel.
        let looks = Cell::new(0);
        let focus = || {
            looks.set(looks.get() + 1);
            Some(if looks.get() < 6 {
                field.clone()
            } else {
                list()
            })
        };
        user.within(&|| over(SHOP), &focus, &all(), |web| {
            assert_eq!(send(web, key("return")).unwrap_err(), MOVED_FOCUS);
        });
    }

    #[test]
    fn another_file_after_the_yes_goes_nowhere() {
        for by_key in [true, false] {
            choose(files(&[LETTER]));
            let user = User::that_may(SHOP);
            let focus = match by_key {
                true => list(),
                false => open_button(),
            };
            let asks = |wish: &Wish| {
                user.grant(wish)?;
                choose(files(&[LETTER, PAPER]));
                Ok(())
            };
            user.with(&over(SHOP), &focus, |web| {
                let web = Web {
                    asks: &asks,
                    view: web.view,
                    focus: web.focus,
                    at: web.at,
                    areas: web.areas,
                    chosen: web.chosen,
                    choice: RefCell::default(),
                    clicked: Cell::default(),
                    filled: Filled::default(),
                    typed: Cell::new(false),
                    unasked: Cell::new(false),
                    moves: Cell::new(true),
                    begun: RefCell::default(),
                    behind: web.behind.clone(),
                    ..*web
                };
                let error = match by_key {
                    true => send(&web, key("return")).unwrap_err(),
                    false => click(&web, 1).unwrap_err(),
                };
                assert_eq!(error, OTHER_FILES);
                // By name.
                choose(files(&[LETTER]));
                let agreed = web.press(&open_button()).unwrap();
                asks(agreed.as_ref().unwrap()).unwrap();
                let now = web.press(&open_button()).unwrap();
                assert_eq!(web.same(&agreed, &now).unwrap_err(), OTHER_FILES);
            });
        }
    }

    #[test]
    fn a_click_that_gives_a_file_to_a_site_is_asked_for() {
        let asked_for = |element: Element, count: i64, picked: Picked| {
            choose(picked);
            let user = User::that_may(SHOP);
            user.with(&over(SHOP), &element, |web| {
                assert_eq!(click(web, count), Ok(count));
            });
            user.asked()
        };
        let one = || files(&[PAPER]);
        // The button takes what is chosen, two clicks what they hit.
        assert!(asked_for(open_button(), 1, one())[0].contains("paper.pdf"));
        let twice = asked_for(row(LETTER), 2, one());
        assert!(twice[0].contains("letter.txt") && !twice[0].contains("paper.pdf"));
        let several = asked_for(row(LETTER), 2, files(&[LETTER, PAPER]));
        assert!(several[0].contains("letter.txt") && several[0].contains("paper.pdf"));
        // Something in the list that does not tell what it is.
        assert!(
            asked_for(list(), 2, one())[0].contains("could not be read")
                || asked_for(list(), 2, one())[0].contains("okunamadı")
        );
        // A folder is only opened, but a document may be one as well.
        assert!(asked_for(row(FOLDER), 2, one()).is_empty());
        assert_eq!(
            asked_for(row("file:///Users/ada/Trip.pages/"), 2, one()).len(),
            1
        );
        assert!(asked_for(row(LETTER), 1, one()).is_empty());
        let cancel = in_panel(Part::Itself, "AXButton", "Cancel");
        assert!(asked_for(cancel, 1, one()).is_empty());

        // Two single ones may count as a double click.
        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        user.with(&over(SHOP), &row(LETTER), |web| {
            assert_eq!(click(web, 1), Ok(1));
            assert!(click(web, 1).unwrap_err().contains("did not allow"));
            assert!(click(web, 2).unwrap_err().contains("did not allow"));
        });
        drop(user);
        // The list has moved below the pointer.
        let user = User::that_may(SHOP);
        let looks = Cell::new(0);
        let focus = || {
            looks.set(looks.get() + 1);
            Some(row(if looks.get() < 5 { FOLDER } else { LETTER }))
        };
        user.within(&|| over(SHOP), &focus, &all(), |web| {
            assert_eq!(click(web, 2).unwrap_err(), OTHER_FILES);
        });
        assert!(user.asked().is_empty());
    }

    #[test]
    fn no_file_goes_to_a_site_that_is_not_known_or_not_allowed() {
        choose(files(&[LETTER]));
        let user = User::that_may(SHOP);
        let loose = View {
            is_theirs: false,
            ..over(SHOP)
        };
        for (view, error) in [
            (loose, NO_TAKER),
            (over("chrome://new-tab-page/"), NO_TAKER),
            (over(BANK), "The page is now on https://bank.example."),
            (over("chrome-extension://abc/page.html"), NO_PAGE),
        ] {
            user.with(&view, &open_button(), |web| {
                for result in [send(web, key("return")).err(), click(web, 1).err()] {
                    assert!(result.unwrap().starts_with(error), "{view:?}");
                }
            });
        }
        user.with(&over("chrome://new-tab-page/"), &open_button(), |web| {
            assert_eq!(web.press(&open_button()).unwrap_err(), NO_TAKER);
        });
        assert!(user.asked().is_empty());
        drop(user);
        // "Allow everything" covers it.
        choose(files(&[PLAIN]));
        let user = User::new(|| panic!("asked"));
        user.allowed.borrow_mut().all = true;
        user.with(&over(SHOP), &open_button(), |web| {
            assert_eq!(send(web, key("return")), Ok(()));
            assert_eq!(click(web, 1), Ok(1));
        });
        drop(user);
        // But not files that often hold keys, nor what may hold or be one.
        for address in [
            "file:///System/.key",
            "file:///System/.ssh/id",
            "file:///System/Applications/",
            LETTER,
        ] {
            choose(files(&[PLAIN, address]));
            let user = User::new(|| false);
            user.allowed.borrow_mut().all = true;
            user.with(&over(SHOP), &open_button(), |web| {
                let error = send(web, key("return")).unwrap_err();
                assert!(error.contains("did not allow"), "{address}: {error}");
            });
            assert_eq!(user.asked().len(), 1, "{address}");
        }
    }

    #[test]
    fn only_a_panel_of_macos_is_one() {
        let within = |outer: Fake, inner: Fake| Fake {
            outer: Some(Box::new(outer)),
            ..inner
        };
        let named = |identifier, role| Fake {
            identifier,
            ..node(role, "", vec![])
        };
        let ok = || named("OKButton", "AXButton");
        let panel = || within(window(vec![]), named("open-panel", "AXSheet"));
        let found = describe(within(panel(), ok()), true);
        assert_eq!((found.panel, found.chooses), (Some(Part::Itself), true));
        let list = within(panel(), node("AXList", "", vec![]));
        assert!(!describe(list, true).in_list);

        // Whatever a page draws, and a window of an extension with the same name.
        // One that does not tell its name may be that button, one without a name is not.
        for (identifier, chooses) in [(MUTE, true), ("", false), ("CancelButton", false)] {
            let button = within(panel(), named(identifier, "AXButton"));
            assert_eq!(describe(button, true).chooses, chooses, "{identifier}");
        }

        let web = || within(window(vec![]), page(SHOP, vec![]));
        let titled = Fake {
            name: "open-panel",
            subrole: STANDARD,
            ..node("AXWindow", "", vec![])
        };
        for around in [
            within(web(), named("open-panel", "AXGroup")),
            within(web(), named("open-panel", "AXSheet")),
            titled,
            window(vec![]),
        ] {
            let found = describe(within(around, ok()), true);
            assert_eq!((found.panel, found.chooses), (None, false));
        }
    }

    #[test]
    fn the_window_that_goes_to_a_folder_belongs_to_the_panel() {
        let go = |inner| Fake {
            identifier: "GoToWindow",
            ..node("AXWindow", "", inner)
        };
        let field = || node("AXTextField", "", vec![]);
        assert_eq!(part_of_panel(&go(vec![field()]), None), Some(Part::Sheet));
        assert_eq!(part_of_panel(&go(vec![]), None), None);
        // One that a page draws.
        let web = page(SHOP, vec![]);
        assert_eq!(part_of_panel(&go(vec![field()]), Some(&web)), None);
    }

    #[test]
    fn a_key_or_press_outside_of_the_panel_in_front_is_refused() {
        choose(files(&[LETTER]));
        let user = User::that_may(SHOP);
        let page = control("AXWebArea", "", &[SHOP]);
        user.with(&over(SHOP), &page, |web| {
            for combo in ["return", "ctrl+m", "space", "cmd+o", "cmd+down"] {
                assert_eq!(send(web, key(combo)).unwrap_err(), MOVED_FOCUS, "{combo}");
            }
            assert_eq!(send(web, Pressed::of_text("\n")).unwrap_err(), MOVED_FOCUS);
        });
        // A button whose window did not answer.
        let lost = control("AXButton", "Aç", &[]);
        user.with(&over(SHOP), &lost, |web| {
            assert_eq!(web.press(&lost).unwrap_err(), UNKNOWN);
            assert_eq!(click(web, 1).unwrap_err(), UNKNOWN);
        });
        user.with(&showing(SHOP), &lost, |web| {
            assert_eq!(web.press(&lost), Ok(None));
            assert_eq!(click(web, 1), Ok(1));
        });
        assert!(user.asked().is_empty());
    }

    #[test]
    fn more_files_than_the_question_can_name_are_refused() {
        let many = |n: usize| {
            let all = (0..n).map(|i| Some(format!("file:///Users/ada/{i}.txt")));
            Picked::of(&all.collect::<Vec<_>>())
        };
        for (n, asked) in [(10, 1), (11, 0)] {
            choose(many(n));
            let user = User::that_may(SHOP);
            user.with(&over(SHOP), &open_button(), |web| {
                let error = click(web, 1).err();
                assert_eq!(error, (n > 10).then(|| TOO_MANY.to_string()));
                assert_eq!(send(web, key("return")).err(), error);
            });
            assert_eq!(user.asked().len(), asked * 2);
        }
    }

    #[test]
    fn behind_other_windows_two_clicks_name_only_what_they_hit() {
        choose(files(&[LETTER, PAPER]));
        let user = User::that_may(SHOP);
        user.with(&over(SHOP), &row(LETTER), |web| {
            let web = Web {
                behind: Cell::new(true),
                view: web.view,
                filled: Filled::default(),
                choice: RefCell::default(),
                clicked: Cell::default(),
                typed: Cell::new(false),
                unasked: Cell::new(false),
                moves: Cell::new(true),
                begun: RefCell::default(),
                ..*web
            };
            let aim = web.aim(AT, true).unwrap();
            assert_eq!(
                aim.wish,
                Some(Wish::Choose(
                    files(&[LETTER]),
                    vec!["https://shop.example".into()]
                ))
            );
            assert_eq!(aim.named(), files(&[LETTER]));
        });
        // Also a folder, about which nothing is asked.
        user.with(&over(SHOP), &row(FOLDER), |web| {
            let aim = web.aim(AT, true).unwrap();
            assert_eq!((aim.wish.is_none(), aim.named()), (true, files(&[FOLDER])));
        });
    }

    #[test]
    fn a_link_is_named_with_what_it_leads_to() {
        let folder = std::env::temp_dir().join(format!("cu-link-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        std::fs::write(folder.join("secret"), "").unwrap();
        std::os::unix::fs::symlink("secret", folder.join("invoice.pdf")).unwrap();
        std::os::unix::fs::symlink("nothing", folder.join("lost.pdf")).unwrap();
        let question = |name: &str| {
            let address = url::Url::from_file_path(folder.join(name)).unwrap();
            let picked = Picked::of(&[Some(address.into())]);
            choose_question(&picked, &["https://shop.example".into()], false).1
        };
        let (link, plain, lost) = (
            question("invoice.pdf"),
            question("secret"),
            question("lost.pdf"),
        );
        std::fs::remove_dir_all(&folder).unwrap();
        let target = format!("leads to {}/secret", folder.display());
        assert!(
            link.contains("“invoice.pdf”") && link.contains(&target),
            "{link}"
        );
        assert!(!plain.contains("leads to"), "{plain}");
        assert!(lost.contains("could not be found out"), "{lost}");
    }

    #[test]
    fn a_panel_with_many_files_does_not_hide_the_page_behind_it() {
        let panel = Fake {
            identifier: "open-panel",
            ..node("AXSheet", "", vec![node("AXRow", "", vec![]); 2000])
        };
        let mut browser = window(vec![page(SHOP, vec![])]);
        browser.inner.push(panel.clone());
        let view = view_of(panel.clone(), Some(browser), vec![], || None);
        assert_eq!(view.pages, some(&[SHOP]));
        assert!(view.panel && view.is_theirs && !view.asks);
        // One that is no sheet may belong to any window.
        let browser = || window(vec![page(SHOP, vec![])]);
        let alone = Fake {
            role: "AXWindow",
            subrole: STANDARD,
            ..panel
        };
        let view = view_of(alone, None, vec![], || Some(browser()));
        assert!(view.panel && !view.is_theirs);
        assert!(!survey_all(vec![browser()]).panel);
    }

    #[test]
    fn what_is_chosen_is_read_from_the_rows() {
        let parts = |picked: Picked| match picked {
            Picked::Files(files) => files.iter().map(|f| f.parts().1.to_string()).collect(),
            _ => vec![],
        };
        assert_eq!(parts(files(&[LETTER, PAPER])), ["letter.txt", "paper.pdf"]);
        // The columns before that of the file.
        assert_eq!(
            parts(files(&["file:///Users/", FOLDER, LETTER])),
            ["letter.txt"]
        );
        assert_eq!(files(&[]), Picked::Unknown);
        assert_eq!(files(&["https://shop.example/a"]), Picked::Unknown);
        assert_eq!(Picked::of(&[Some(LETTER.into()), None]), Picked::Unknown);
    }

    #[test]
    fn return_in_a_panel_is_left_out_of_the_question_before() {
        let user = User::that_may(SHOP);
        let steps = || {
            steps(
                json!([{"key": "cmd+shift+g"}, {"type": "/tmp"}, {"key": "return"}, {"key": "cmd+return"}]),
            )
        };
        let marked = |view: &View| {
            let mut allowed = user.allowed.borrow_mut();
            let steps = allow(&mut allowed, &user.ask, CHROME, view, Some(steps()), |_| {
                false
            });
            let steps = steps.unwrap().unwrap();
            steps
                .iter()
                .map(|s| matches!(s, Step::Open))
                .collect::<Vec<_>>()
        };
        assert_eq!(marked(&over(SHOP)), [false, false, true, false]);
        assert_eq!(marked(&showing(SHOP)), [false; 4]);
    }
}
