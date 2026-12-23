//! Chrome through its window, for calls without `tab`. The same sites are asked
//! for as in a tab, or an agent would only have to leave that field out.
use super::{
    run::{action_question, search_question, Ask, Dialogs, Questions},
    sites::{web, Allowed, Site},
};
use crate::{
    hands::{pick_index, Pages, Step},
    keys::Named,
    policy, turkish,
};
use std::{
    thread::sleep,
    time::{Duration, Instant},
};
use url::Url;

pub const QUESTION: &str = "Only the user can answer this question of the page.";
pub const NO_ADDRESS: &str = "The page in this window does not tell its address, so its site cannot be checked and nothing is shown. It may still be loading.";
pub const NO_PAGE: &str =
    "This window shows no page of the web, and only those and a new tab can be used in Chrome.";
pub const FRAME: &str = "That is in a frame of a site that the user has not been asked about, so nothing was sent. Such frames are listed under frames_not_read.";
pub const SUGGESTION: &str = "Suggestions of the address bar cannot be used. Type the whole address or the words, then send Return.";
pub const PRIVATE_MENU: &str = "This menu lists private titles. Name the whole path of the item.";
const UNKNOWN: &str =
    "It could not be checked which page that belongs to, so nothing was sent. Press a control by name.";
const MOVED_FOCUS: &str = "The keyboard has gone to something else meanwhile, so the key was not sent. Look again before going on.";
/// What stands in the place of the title of another page.
pub const HIDDEN: &str = "(tab)";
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

/// What an address is, of a page or of what looks like one.
enum Shown {
    /// A new tab.
    Empty,
    /// The suggestions of the address bar, which newer versions draw as a page.
    Suggestions,
    Site(Site),
    Other,
}
fn shown(address: &str) -> Shown {
    if let Ok(site) = Site::of(address) {
        return Shown::Site(site);
    }
    let url = Url::parse(address).ok().filter(|u| u.scheme() == "chrome");
    match url.as_ref().and_then(Url::host_str) {
        // Measured: a new tab calls itself new-tab-page. The last one is there when
        // another search engine is set (chrome/common/webui_url_constants.h).
        Some("newtab" | "new-tab-page" | "new-tab-page-third-party") => Shown::Empty,
        Some("omnibox-popup.top-chrome") => Shown::Suggestions,
        _ => Shown::Other,
    }
}

/// The sites that have to be allowed for these pages. Other applications need none.
fn needed(bundle: &str, addresses: &[Option<String>]) -> Result<Vec<Site>, String> {
    if !is_chrome(bundle) {
        return Ok(vec![]);
    }
    if addresses.is_empty() {
        return Err(NO_ADDRESS.into());
    }
    let mut sites = Vec::new();
    for address in addresses {
        match shown(address.as_deref().ok_or(NO_ADDRESS)?) {
            Shown::Site(site) if !sites.contains(&site) => sites.push(site),
            Shown::Site(_) | Shown::Empty => {}
            Shown::Suggestions | Shown::Other => return Err(NO_PAGE.into()),
        }
    }
    Ok(sites)
}
/// Asks for the sites of a window. `allowed` has to be renewed for this call.
pub fn allow_sites(
    allowed: &mut Allowed,
    ask: &Ask,
    bundle: &str,
    addresses: &[Option<String>],
) -> Result<(), String> {
    let ticket = allowed.ticket;
    for site in needed(bundle, addresses)? {
        let ask = ask.clone();
        allowed.site(&site, || Dialogs { ask, ticket }.site(&site, None))?;
    }
    Ok(())
}
pub fn may(allowed: &Allowed, address: Option<&str>) -> bool {
    match address.map(shown) {
        Some(Shown::Site(site)) => allowed.may(&site),
        Some(Shown::Empty) => true,
        _ => false,
    }
}
/// Why such a page cannot be used now.
fn refusal(address: Option<&str>) -> String {
    match address.map(shown) {
        Some(Shown::Site(site)) => {
            format!("The page is now on {site}. Call again, so that the user can be asked.")
        }
        Some(_) => NO_PAGE.into(),
        None => NO_ADDRESS.into(),
    }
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
    if text.starts_with(['/', '\\', '~']) {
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
    /// Of a page or a frame.
    fn address(&self) -> Option<String>;
    fn inner(&self) -> Vec<Self>;
}

/// Questions of a page and of Chrome about it, such as `confirm()` or the one for
/// notifications. What a page draws itself is inside of it.
///
/// Not measured, as Chrome calls them a dialog and an alert dialog itself, and its
/// ui/accessibility/platform/ax_platform_node_cocoa.mm makes these of them.
fn is_question(node: &impl Node, role: &str) -> bool {
    matches!(role, "AXGroup" | "AXWindow" | "AXUnknown")
        && matches!(
            &*node.subrole(),
            "AXApplicationDialog" | "AXApplicationAlertDialog"
        )
}

/// What a window shows, without anything of the pages themselves.
#[derive(Default, Clone, Debug)]
pub struct View {
    /// The address of every page. `None`: it does not tell it.
    pub pages: Vec<Option<String>>,
    /// A question for the user is open.
    pub asks: bool,
}

/// Looks at the first window, and at the others only for questions. It does not go
/// into pages, bars and tabs, so it stays quick however large they are.
pub fn survey<N: Node>(windows: Vec<N>) -> View {
    /// Of the window itself Chrome has a few dozen.
    const MOST: usize = 600;
    let (mut view, mut pages) = (View::default(), Vec::new());
    for (i, window) in windows.into_iter().enumerate() {
        let mut queue = std::collections::VecDeque::from([(window, 0)]);
        let mut seen = 0;
        while let Some((node, depth)) = queue.pop_front() {
            let role = node.role();
            seen += 1;
            if seen > MOST {
                // There may be one more.
                view.pages.push(None);
                break;
            }
            if role == "AXWebArea" {
                pages.push((node.address(), node));
            } else if is_question(&node, &role) {
                view.asks = true;
            } else if !matches!(&*role, "AXToolbar" | "AXTabGroup" | "AXList")
                && (i == 0 || depth == 0)
            {
                queue.extend(node.inner().into_iter().map(|n| (n, depth + 1)));
            }
        }
        if i == 0 {
            for (address, page) in pages.drain(..) {
                if !matches!(address.as_deref().map(shown), Some(Shown::Suggestions)) {
                    // One that changes meanwhile counts as unknown.
                    let same = page.address() == address;
                    view.pages.push(address.filter(|_| same));
                }
            }
        }
        pages.clear();
    }
    view
}

/// Keeps out of a reading what the user has not allowed.
pub struct Filter<'a, N> {
    pages: Pages<'a>,
    /// The pages that are read.
    count: usize,
    /// The addresses of those that may not be.
    refused: Vec<Option<String>>,
    /// Their site and themselves.
    pub frames: Vec<(String, N)>,
    pub asks: bool,
    read: Vec<N>,
}
impl<'a, N: Node> Filter<'a, N> {
    pub fn new(pages: Pages<'a>) -> Self {
        Filter {
            pages,
            count: 0,
            refused: vec![],
            frames: vec![],
            asks: false,
            read: vec![],
        }
    }
    /// Whether what is in it is in a page. `Err`: it is left out.
    pub fn enter(&mut self, node: N, role: &str, in_page: bool) -> Result<(N, bool), ()> {
        let address = match role {
            "AXWebArea" => Some(node.address()),
            // Measured: a frame with the role "presentation" or "none".
            "AXGroup" if in_page => node.address().map(Some),
            _ => None,
        };
        let Some(address) = address else {
            // The suggestions are the only list Chrome itself shows in the window
            // (omnibox_popup_view_views.cc, not measured).
            if !in_page && role == "AXList" {
                return Err(());
            }
            if !in_page && is_question(&node, role) {
                self.asks = true;
                return Err(());
            }
            return Ok((node, in_page));
        };
        let kind = address.as_deref().map(shown);
        if (self.pages)(address.as_deref()) {
            self.count += usize::from(!in_page);
            self.read.push(node.clone());
            return Ok((node, true));
        }
        match kind {
            Some(Shown::Site(site)) if in_page => self.frames.push((site.to_string(), node)),
            _ if in_page => self.frames.push(("unknown".into(), node)),
            Some(Shown::Suggestions) => {}
            _ => self.refused.push(address),
        }
        Err(())
    }
    /// Why nothing of this reading may be told. The pages may have changed since.
    pub fn problem(&self) -> Option<String> {
        if let Some(address) = self.refused.first() {
            return Some(refusal(address.as_deref()));
        }
        let mut now = self.read.iter().map(Node::address);
        let left = now.find(|address| !(self.pages)(address.as_deref()))?;
        Some(refusal(left.as_deref()))
    }
    /// No page at all, which is so for a moment while another one opens.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}
/// Whether a text of Chrome itself tells the title of a tab. Tabs add to it what
/// they do, and a preview cuts it.
pub fn is_of_tab(text: &str, tab: &str) -> bool {
    let text = text.trim().trim_end_matches('…');
    !text.is_empty() && (tab.starts_with(text) || text.contains(tab.trim()))
}

/// Whether a picture of the window may be made. `frames`: how many of those that
/// may not be used are in view. `is_all`: more of them were not found.
pub fn may_picture(asks: bool, frames: usize, is_all: bool) -> Result<(), String> {
    match (asks, frames, is_all) {
        (true, ..) => Err(QUESTION.into()),
        (_, 0, true) => Ok(()),
        (_, 0, false) => Err("This page is too large to look through for frames of other sites, so no picture was made.".into()),
        _ => Err("The window shows a frame of a site that the user has not been asked about, so no picture was made.".into()),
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
    /// In a list of Chrome itself.
    pub in_list: bool,
    /// Everything around it is known, up to the window.
    pub is_whole: bool,
}
impl Pressed {
    pub fn of_text(text: &str) -> Self {
        match text {
            t if t.contains('\n') => Self::Return,
            t if t.contains(' ') => Self::Space,
            _ => Self::Other,
        }
    }
    pub fn of_keys(keys: &[Named]) -> Self {
        match keys.last() {
            Some(Named::Return) => Self::Return,
            Some(Named::Space) => Self::Space,
            // macOS makes a Return of these (StandardKeyBinding.dict).
            Some(Named::Char('m' | 'j' | 'o')) if keys.contains(&Named::Control) => Self::Return,
            _ => Self::Other,
        }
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
    fn is_address_bar(&self) -> bool {
        self.around.is_empty() && self.text.is_some()
    }
    pub fn is_tab(&self) -> bool {
        self.around.is_empty() && self.role == "AXRadioButton"
    }
}

/// What a key does to a control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Return,
    Space,
    Other,
}

/// What needs a yes in the middle of the steps.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Return with this text in the address bar.
    Open(String),
    /// A key that presses the control with this name.
    Press(String),
}
pub type Asks<'a> = &'a dyn Fn(&Wish) -> Result<(), String>;

pub fn grant(allowed: &mut Allowed, ask: &Ask, app: &str, wish: &Wish) -> Result<(), String> {
    let ticket = allowed.ticket;
    let ((header, message), refused) = match wish {
        Wish::Open(text) => match typed(text)? {
            Typed::Address(url) => {
                let (site, ask) = (Site::from(&url), ask.clone());
                let mut dialogs = Dialogs { ask, ticket };
                return allowed.site(&site, || dialogs.site(&site, Some(url.as_str())));
            }
            Typed::Search(words) => (
                search_question(&words, turkish()),
                "The user did not allow this search.",
            ),
        },
        Wish::Press(name) => (
            action_question(app, name, turkish()),
            "The user did not allow this action.",
        ),
    };
    if allowed.all || allowed.hears(|| ask(&header, &message, ticket))? {
        return Ok(());
    }
    Err(refused.into())
}

/// The window of Chrome that a call works with.
pub struct Web<'a> {
    pub pages: Pages<'a>,
    pub asks: Asks<'a>,
    pub view: &'a dyn Fn() -> View,
    pub focus: &'a dyn Fn() -> Option<Element>,
}
impl Web<'_> {
    /// Whether the window still shows what the user has allowed. `true`: a question
    /// is open there.
    pub fn page(&self) -> Result<bool, String> {
        let until = Instant::now() + LOADS;
        loop {
            let view = (self.view)();
            let left = view.pages.iter().find(|a| !(self.pages)(a.as_deref()));
            let problem = match left {
                Some(address) => refusal(address.as_deref()),
                // The question may be a window of its own.
                None if view.pages.is_empty() && view.asks => return Ok(true),
                None if view.pages.is_empty() => NO_ADDRESS.into(),
                None => return Ok(view.asks),
            };
            // As they are while a page is loading.
            let loads = matches!(left, None | Some(None))
                || left.is_some_and(|a| a.as_deref() == Some("about:blank"));
            if !loads || Instant::now() > until {
                return Err(problem);
            }
            sleep(Duration::from_millis(40));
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
        match step {
            Step::WaitMs(_) | Step::WaitText(_) => self.page().map(|_| ()),
            _ => self.free(),
        }
    }

    fn may_use(&self, element: &Element) -> Result<(), String> {
        let is_popup =
            |a: &Option<String>| matches!(a.as_deref().map(shown), Some(Shown::Suggestions));
        if element.in_list && element.around.is_empty() || element.around.iter().any(is_popup) {
            return Err(SUGGESTION.into());
        }
        if !element.around.iter().all(|a| (self.pages)(a.as_deref())) {
            return Err(FRAME.into());
        }
        match element.is_whole {
            true => Ok(()),
            false => Err(UNKNOWN.into()),
        }
    }
    /// `at`: what is at that point.
    pub fn may_point(&self, at: Option<&Element>) -> Result<(), String> {
        self.free()?;
        self.may_use(at.ok_or(UNKNOWN)?)
    }
    fn focused(&self) -> Result<Element, String> {
        self.free()?;
        let element = (self.focus)().ok_or(UNKNOWN)?;
        self.may_use(&element)?;
        Ok(element)
    }
    /// Decides about a key for what has the keyboard, and asks if needed. The answer
    /// is what that was, and whether there was a question.
    pub fn key(&self, key: Pressed) -> Result<(Element, bool), String> {
        let mut element = self.focused()?;
        if key == Pressed::Other {
            return Ok((element, false));
        }
        // A key before this one may still be moving the focus, and the address bar
        // completes what is typed a moment later.
        let mut is_still = false;
        for _ in 0..10 {
            sleep(Duration::from_millis(40));
            let now = self.focused()?;
            is_still = now == element;
            if is_still {
                break;
            }
            element = now;
        }
        if !is_still {
            return Err(MOVED_FOCUS.into());
        }
        let wish = if element.is_address_bar() {
            if key == Pressed::Space {
                return Ok((element, false));
            }
            Wish::Open(element.text.clone().unwrap_or_default())
        } else if element.text.is_some() || element.role == "AXWebArea" {
            // Return in a field is judged with the steps, before the call begins.
            return Ok((element, false));
        } else if element.name.trim().is_empty() || policy::is_risky_name(&element.name) {
            Wish::Press(element.name.trim().into())
        } else {
            return Ok((element, false));
        };
        (self.asks)(&wish)?;
        Ok((element, true))
    }
    /// Whether a text goes on into a field.
    pub fn writes(&self) -> Result<(), String> {
        match self.focused()?.text {
            Some(_) => Ok(()),
            None => Err(MOVED_FOCUS.into()),
        }
    }
    /// Right before the key is sent. The answer of the user was for `expected`.
    pub fn still(&self, expected: &Element, key: Pressed) -> Result<(), String> {
        let element = self.focused()?;
        match key == Pressed::Other || element == *expected {
            true => Ok(()),
            false => Err(MOVED_FOCUS.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stop;
    use serde_json::json;
    use std::{
        cell::{Cell, RefCell},
        sync::{Arc, Mutex, MutexGuard},
    };

    const CHROME: &str = "com.google.Chrome";
    const SHOP: &str = "https://shop.example/cart";
    const BANK: &str = "https://bank.example/";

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
                ask: Arc::new(move |header, message, _| {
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
        /// Runs something in a window that shows `view` and has the focus there.
        fn with<T>(&self, view: &View, focus: &Element, run: impl FnOnce(&Web) -> T) -> T {
            run(&Web {
                pages: &|address| self.may(address),
                asks: &|wish| self.grant(wish),
                view: &|| view.clone(),
                focus: &|| Some(focus.clone()),
            })
        }
    }
    fn showing(address: &str) -> View {
        View {
            pages: some(&[address]),
            asks: false,
        }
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
        address: Option<&'static str>,
        name: &'static str,
        inner: Vec<Fake>,
    }
    impl Node for Fake {
        fn role(&self) -> String {
            self.role.into()
        }
        fn subrole(&self) -> String {
            self.subrole.into()
        }
        fn address(&self) -> Option<String> {
            self.address.map(String::from)
        }
        fn inner(&self) -> Vec<Self> {
            self.inner.clone()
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
        node("AXWindow", "", vec![node("AXGroup", "", inside)])
    }
    /// The names a reading would tell.
    fn read(root: Fake, pages: Pages) -> (Vec<&'static str>, Filter<Fake>) {
        let mut filter = Filter::new(pages);
        let mut queue = std::collections::VecDeque::from([(root, false)]);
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
            assert_eq!(sites, [Site::of(SHOP).unwrap()], "{bundle}");
            for own in ["chrome://newtab/", "chrome://new-tab-page/"] {
                assert_eq!(needed(bundle, &some(&[own])).unwrap(), [], "{own}");
            }
            for refused in [
                "chrome://settings/",
                "chrome://newtab.evil/",
                "chrome://history/",
                "chrome-extension://abc/x.html",
                "devtools://devtools/x",
                "view-source:https://shop.example/",
                "file:///etc/hosts",
                "about:blank",
                "",
            ] {
                let error = needed(bundle, &some(&[refused])).unwrap_err();
                assert_eq!(error, NO_PAGE, "{refused}");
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
            let error = user.grant(&Wish::Open(text.into())).unwrap_err();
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
                        asks: false,
                    },
                    3 => showing("about:blank"),
                    _ => showing(SHOP),
                }
            },
            focus: &|| None,
        };
        let step: Step = serde_json::from_value(json!({"press": "Save"})).unwrap();
        web.before(&step).unwrap();
        assert_eq!(turn.get(), 4);
    }

    #[test]
    fn a_page_question_is_left_to_the_user() {
        // A confirm() is a dialog, the question for a permission an alert dialog.
        for subrole in ["AXApplicationDialog", "AXApplicationAlertDialog"] {
            let view = survey(vec![window(vec![page(SHOP, vec![]), dialog(subrole)])]);
            assert!(view.asks, "{subrole}");
            assert_eq!(view.pages, some(&[SHOP]));
            // Also in a window of its own.
            let own = node("AXWindow", "", vec![dialog(subrole)]);
            assert!(survey(vec![window(vec![page(SHOP, vec![])]), own]).asks);
            // A page can draw one itself, which is a part of it.
            let drawn = survey(vec![window(vec![page(SHOP, vec![dialog(subrole)])])]);
            assert!(!drawn.asks);
            let root = window(vec![page(SHOP, vec![]), dialog(subrole)]);
            let (names, filter) = read(root, &|_| true);
            assert!(filter.asks && !names.contains(&"OK") && !names.contains(&"bank.example says"));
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
            for key in [Pressed::Return, Pressed::Space, Pressed::Other] {
                user.with(&view, &focus, |web| {
                    assert_eq!(web.key(key).unwrap_err(), QUESTION);
                    assert_eq!(web.still(&focus, key).unwrap_err(), QUESTION);
                });
            }
        }
        assert!(user.asked().is_empty());
    }

    #[test]
    fn space_and_return_on_a_focused_control_are_judged_in_chrome() {
        let user = User::that_may(SHOP);
        let press = |focus: &Element, key| {
            let before = user.asked().len();
            user.with(&showing(SHOP), focus, |web| web.key(key))
                .unwrap();
            user.asked().len() - before
        };
        for key in [Pressed::Return, Pressed::Space] {
            assert_eq!(press(&control("AXButton", "Delete", &[SHOP]), key), 1);
            assert!(user.asked().last().unwrap().contains("“Delete”"));
            assert_eq!(press(&control("AXButton", "", &[SHOP]), key), 1);
            assert_eq!(press(&control("AXGroup", " ", &[SHOP]), key), 1);
            assert_eq!(press(&control("AXButton", "Bold", &[SHOP]), key), 0);
            // Nothing is focused, or a text is written.
            assert_eq!(press(&control("AXWebArea", "", &[SHOP]), key), 0);
            let field = Element {
                text: Some("a".into()),
                ..control("AXTextArea", "", &[SHOP])
            };
            assert_eq!(press(&field, key), 0);
        }
        assert_eq!(
            press(&control("AXButton", "Delete", &[SHOP]), Pressed::Other),
            0
        );
        user.allowed.borrow_mut().all = true;
        assert_eq!(
            press(&control("AXButton", "Delete", &[SHOP]), Pressed::Return),
            0
        );
        drop(user);

        let user = User::new(|| false);
        user.allowed
            .borrow_mut()
            .sites
            .insert(Site::of(SHOP).unwrap());
        let delete = control("AXButton", "Delete", &[SHOP]);
        let error = user.with(&showing(SHOP), &delete, |web| web.key(Pressed::Space));
        assert_eq!(error.unwrap_err(), "The user did not allow this action.");
        // The yes was for another control than the one that has the focus now.
        let bold = control("AXButton", "Bold", &[SHOP]);
        user.with(&showing(SHOP), &delete, |web| {
            assert!(web.still(&bold, Pressed::Return).is_err());
            assert!(web.still(&delete, Pressed::Return).is_ok());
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
        assert_eq!((filter.count, filter.refused.len()), (1, 0));
        // Only the page itself counts for the window, not what is in it.
        assert_eq!(survey(vec![root.clone()]).pages, some(&[SHOP]));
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
                assert_eq!(web.may_point(Some(element)).unwrap_err(), FRAME);
                for key in [Pressed::Return, Pressed::Space, Pressed::Other] {
                    assert_eq!(web.key(key).unwrap_err(), FRAME);
                    assert_eq!(web.still(element, key).unwrap_err(), FRAME);
                }
            });
        }
        user.with(&showing(SHOP), &inside, |web| {
            web.may_point(Some(&control("AXButton", "Bold", &[SHOP])))
                .unwrap();
            assert!(web.may_point(None).is_err());
            // It is not known where it belongs.
            let lost = Element {
                is_whole: false,
                ..control("AXButton", "Bold", &[])
            };
            assert!(web.may_point(Some(&lost)).is_err());
        });
        assert!(user.asked().is_empty());

        // Nor does a picture show it.
        assert!(may_picture(false, 0, true).is_ok());
        for (asks, frames, is_all) in [(false, 1, true), (false, 0, false), (true, 0, true)] {
            assert!(may_picture(asks, frames, is_all).is_err());
        }
    }

    #[test]
    fn every_way_to_send_return_is_known() {
        for (combo, key) in [
            ("return", Pressed::Return),
            ("cmd+return", Pressed::Return),
            ("alt+enter", Pressed::Return),
            ("ctrl+m", Pressed::Return),
            ("space", Pressed::Space),
            ("shift+space", Pressed::Space),
            ("cmd+m", Pressed::Other),
            ("tab", Pressed::Other),
        ] {
            let keys = crate::keys::parse(combo).unwrap();
            assert_eq!(Pressed::of_keys(&keys), key, "{combo}");
        }
        assert_eq!(pieces("a b\n\tc"), ["a b", "\n", "\t", "c"]);
        for (text, key) in [
            ("a", Pressed::Other),
            ("a b", Pressed::Space),
            ("\n", Pressed::Return),
        ] {
            assert_eq!(Pressed::of_text(text), key);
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
        // Nothing was typed in this call, so the text is from an earlier one.
        let go = |text: &str| {
            let before = user.asked().len();
            let bar = bar(text);
            let result = user.with(&showing(SHOP), &bar, |web| {
                web.key(Pressed::Return).inspect(|(element, _)| {
                    web.still(element, Pressed::Return).unwrap();
                })
            });
            (result.map(|_| ()), user.asked()[before..].to_vec())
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
        assert_eq!(go("bank.example/other").1.len(), 0, "it is allowed now");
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
            web.key(Pressed::Other).unwrap();
            web.key(Pressed::Space).unwrap();
            assert!(web.still(&bar("shop.example"), Pressed::Return).is_err());
        });
        // A suggestion cannot be pressed.
        let suggestion = Element {
            in_list: true,
            ..control("AXStaticText", "bank.example", &[])
        };
        let popup = control("AXButton", "x", &["chrome://omnibox-popup.top-chrome/"]);
        for element in [suggestion, popup] {
            user.with(&showing(SHOP), &element, |web| {
                assert_eq!(web.may_point(Some(&element)).unwrap_err(), SUGGESTION);
                assert_eq!(web.key(Pressed::Return).unwrap_err(), SUGGESTION);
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
            let result = user.with(&showing(SHOP), &bar(text), |web| web.key(Pressed::Return));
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
        assert_eq!(survey(vec![root]).pages, some(&[SHOP]));
    }
}
