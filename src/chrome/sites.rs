//! What the user has allowed one client in Chrome.
use super::{channel::Failure, page::Known};
use crate::{ax::alias_target, stop};
use std::{
    collections::{HashMap, HashSet},
    fmt,
};
use url::Url;

/// An address of the web, in the form in which it is asked for and opened. The
/// error does not repeat it, as it may be private or come from a page.
pub fn web(address: &str) -> Result<Url, String> {
    let url = Url::parse(address).ok();
    let url = url.filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
    let url = url.ok_or("Only complete http and https addresses can be used.")?;
    // Such a name can pass for the site: https://bank.example@evil.example
    if !url.username().is_empty() || url.password().is_some() {
        return Err("An address with a user name or a password in it cannot be used.".into());
    }
    Ok(url)
}

/// Scheme, full host name and port. `mail.google.com` is not `docs.google.com`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Site(String);
impl Site {
    pub fn of(address: &str) -> Result<Self, String> {
        web(address).map(|url| Self::from(&url))
    }
}
impl From<&Url> for Site {
    fn from(url: &Url) -> Self {
        // As Chrome writes it: without the usual port, other alphabets as xn--.
        Self(url.origin().ascii_serialization())
    }
}
impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Without the beginning of a very long name, as its end says whose it is.
pub(crate) fn site_shown(site: &Site) -> String {
    const LONGEST: usize = 90;
    let site = site.to_string();
    let (scheme, host) = site.split_once("://").unwrap_or_default();
    // Other alphabets are written as xn--, so every byte is a character.
    match host.len().checked_sub(LONGEST) {
        Some(cut @ 1..) => format!("{scheme}://…{}", &host[cut..]),
        _ => site,
    }
}

/// One file or folder of the disk that a window of Chrome shows. No tab of the agent
/// ever shows one, so only `window` knows of these.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    path: String,
    /// Another path that this one leads to, see `followed`.
    target: Option<Leads>,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Leads {
    Path(String),
    Unknown,
}
impl File {
    /// What stands behind the path is left out, as it is the same file with it.
    pub fn of(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        // The parser drops `localhost`. Any other host is another computer.
        if url.scheme() != "file" || url.host_str().is_some() {
            return None;
        }
        // No name has these in it, so it is not known which file is meant.
        let path = url.path().to_ascii_lowercase();
        if ["%2f", "%00"].iter().any(|odd| path.contains(odd)) {
            return None;
        }
        let path = url.to_file_path().ok()?;
        let path = path.into_os_string().into_string().ok()?;
        Some(Self { path, target: None })
    }
    /// With what a link or an alias leads to, as a page gets that and not the link.
    pub(super) fn followed(mut self) -> Self {
        let path = match self.path.trim_end_matches('/') {
            "" => "/",
            path => path,
        };
        let real = std::fs::canonicalize(path).ok();
        let real = real.and_then(|real| real.into_os_string().into_string().ok());
        let real = real.and_then(|real| alias_target(&real).unwrap_or(Some(real)));
        self.target = match real {
            Some(real) if real.trim_end_matches('/') == path.trim_end_matches('/') => None,
            Some(real) => Some(Leads::Path(real)),
            None => Some(Leads::Unknown),
        };
        self
    }
    pub(super) fn target(&self) -> Option<&Leads> {
        self.target.as_ref()
    }
    fn is_folder(&self) -> bool {
        self.path.ends_with('/')
    }
    /// Whether the other one is somewhere in this folder.
    pub(super) fn holds(&self, other: &File) -> bool {
        self != other && self.is_folder() && other.path.starts_with(&self.path)
    }
    /// Keys and passwords are often kept where a name begins with a dot, such as in .ssh
    /// or .env. What is in a folder, or where a link leads, may not be known.
    pub(super) fn may_be_hidden(&self) -> bool {
        let has_dot = |path: &str| path.split('/').any(|part| part.starts_with('.'));
        self.is_folder()
            || has_dot(&self.path)
            || match &self.target {
                None => false,
                Some(Leads::Path(path)) => has_dot(path),
                Some(Leads::Unknown) => true,
            }
    }
    /// The folder it is in, its name, and whether it is a folder itself.
    pub fn parts(&self) -> (&str, &str, bool) {
        let path = self.path.trim_end_matches('/');
        let begins = path.rfind('/').map_or(0, |i| i + 1);
        match &path[begins..] {
            "" => ("/", "/", true),
            name => (&path[..begins], name, self.is_folder()),
        }
    }
    /// All that is told of one that the user was not asked about, as names are private.
    pub fn kind(&self) -> &'static str {
        match self.is_folder() {
            true => "folder",
            false => "file",
        }
    }
}

/// The permissions of one client. They end with a stop.
#[derive(Default)]
pub struct Allowed {
    /// The value of the stop counter they are valid for.
    pub ticket: u64,
    pub sites: HashSet<Site>,
    /// Only for windows.
    pub files: HashSet<File>,
    /// Tabs of the user it may work in.
    pub tabs: HashSet<u32>,
    /// Tabs it has opened itself.
    pub own: HashSet<u32>,
    /// The user has switched the questions off. Read anew for every call.
    pub all: bool,
    /// The texts of every tab as this client was told them last.
    pub told: HashMap<u32, Known>,
}
impl Allowed {
    pub fn renew(&mut self, ticket: u64) {
        if self.ticket != ticket {
            *self = Self {
                ticket,
                ..Self::default()
            };
        }
    }

    pub fn may(&self, site: &Site) -> bool {
        self.all || self.sites.contains(site)
    }

    /// Asks only for a site that is not allowed yet.
    pub fn site(&mut self, site: &Site, ask: impl FnOnce() -> bool) -> Result<(), String> {
        if self.may(site) {
            return Ok(());
        }
        if !self.hears(ask)? {
            return Err(format!("The user did not allow {site}."));
        }
        self.sites.insert(site.clone());
        Ok(())
    }

    pub fn may_file(&self, file: &File) -> bool {
        self.all || self.files.contains(file)
    }

    /// The same for a file.
    pub fn file(&mut self, file: &File, ask: impl FnOnce() -> bool) -> Result<(), String> {
        if self.may_file(file) {
            return Ok(());
        }
        if !self.hears(ask)? {
            return Err(format!("The user did not allow this {}.", file.kind()));
        }
        self.files.insert(file.clone());
        Ok(())
    }

    /// The same before the first work in a tab of the user.
    pub fn tab(&mut self, number: u32, ask: impl FnOnce() -> bool) -> Result<(), String> {
        if self.all || self.own.contains(&number) || self.tabs.contains(&number) {
            return Ok(());
        }
        if !self.hears(ask)? {
            return Err("The user did not allow work in this tab.".into());
        }
        self.tabs.insert(number);
        Ok(())
    }

    /// A yes that comes together with a stop counts for nothing.
    pub(super) fn hears(&self, ask: impl FnOnce() -> bool) -> Result<bool, String> {
        let answer = ask();
        match stop::count() == self.ticket {
            true => Ok(answer),
            false => Err(Failure::Stopped.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stop;

    fn site(address: &str) -> Site {
        Site::of(address).unwrap()
    }
    fn now() -> Allowed {
        let mut allowed = Allowed::default();
        allowed.renew(stop::count());
        allowed
    }

    #[test]
    fn sites_are_told_apart() {
        for (one, other) in [
            ("https://mail.google.com/a", "https://docs.google.com"),
            ("http://example.com", "https://example.com"),
            ("https://example.com:8080", "https://example.com:443"),
            ("https://example.com.evil.example", "https://example.com"),
        ] {
            assert_ne!(site(one), site(other));
        }
        assert_eq!(
            site("https://example.com:443/x"),
            site("https://example.com")
        );
        assert_eq!(site("HTTPS://Example.COM/#a"), site("https://example.com"));
        for (address, shown) in [
            (
                "https://bücher.example/ü?ö",
                "https://xn--bcher-kva.example",
            ),
            // Looks like "apple", but is written in Cyrillic.
            ("https://аррӏе.com", "https://xn--80ak6aa92e.com"),
            ("http://localhost:3000/x", "http://localhost:3000"),
            ("http://[::1]:80/", "http://[::1]"),
        ] {
            assert_eq!(site(address).to_string(), shown);
        }
    }

    #[test]
    fn only_the_web_has_sites() {
        for address in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,x",
            "chrome://settings",
            "chrome-extension://abc/x.html",
            "mailto:a@b.example",
            "about:blank",
            "blob:https://example.com/1",
            "view-source:https://example.com",
            "ftp://example.com",
            "https://user:pw@example.com",
            "https://user@example.com",
            "https://:pw@example.com",
            "example.com",
            "https://",
            "unknown",
            "",
        ] {
            let error = Site::of(address).unwrap_err();
            // It may be private, or come from a page.
            assert!(address.is_empty() || !error.contains(address), "{error}");
        }
    }

    #[test]
    fn a_file_is_only_itself() {
        let file = |address: &str| File::of(address).unwrap();
        let one = file("file:///Users/ada/My%20files/one.html");
        for same in [
            "file:///Users/ada/My%20files/one.html?x=1#y",
            // As measured, Chrome keeps the name.
            "file://localhost/Users/ada/My%20files/one.html",
            "FILE:///Users/ada/My files/one.html",
            "file:///Users/ada/My%20files/%6Fne.html",
            "file:///Users/ada/other/../My%20files/./one.html",
            "file:///Users/ada/other/%2e%2E/My%20files/one.html",
        ] {
            assert_eq!(file(same), one, "{same}");
        }
        for other in [
            "file:///Users/ada/My%20files/two.html",
            "file:///Users/ada/My%20files/One.html",
            "file:///Users/ada/My%20files/one.html/",
            "file:///Users/ada/My%20files/",
            "file:///Users/ada/My%2520files/one.html",
        ] {
            assert_ne!(file(other), one, "{other}");
        }
        assert_eq!(
            one.parts(),
            ("/Users/ada/My files/", "one.html", false),
            "decoded once"
        );
        for (address, parts) in [
            ("file:///Users/ada/", ("/Users/", "ada", true)),
            ("file:///Users", ("/", "Users", false)),
            ("file:///", ("/", "/", true)),
            (
                "file:///a/100%2525%23%3F.pdf",
                ("/a/", "100%25#?.pdf", false),
            ),
            ("file:///%C3%A4/x%5Cy", ("/ä/", "x\\y", false)),
        ] {
            assert_eq!(file(address).parts(), parts, "{address}");
        }
        for refused in [
            "file://server/share/one.html",
            "file://127.0.0.1/one.html",
            "file://ada@localhost/one.html",
            // Not known which file Chrome means with these.
            "file:///Users/ada%2Fone.html",
            "file:///Users/ada%2fone.html",
            "file:///Users/ada/one%00.html",
            "file:///Users/ada/%FF.html",
            "view-source:file:///Users/ada/one.html",
            "blob:file:///1",
            "https://shop.example/one.html",
            "/Users/ada/one.html",
            "",
        ] {
            assert_eq!(File::of(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_file_needs_its_own_yes() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let file = |address: &str| File::of(address).unwrap();
        let one = file("file:///Users/ada/one.html");
        let mut allowed = now();
        let error = allowed.file(&one, || false).unwrap_err();
        assert_eq!(error, "The user did not allow this file.");
        assert!(!allowed.may_file(&one));
        allowed.file(&one, || true).unwrap();
        allowed.file(&one, || panic!("it is known")).unwrap();
        assert!(allowed.may_file(&one));
        for other in ["file:///Users/ada/two.html", "file:///Users/ada/"] {
            assert!(!allowed.may_file(&file(other)), "{other}");
        }
        assert!(allowed.sites.is_empty() && !allowed.may(&site("https://ada.example")));
        assert!(!now().may_file(&one), "of another client");
        let stopped = || {
            stop::stop();
            true
        };
        let folder = file("file:///Users/ada/");
        let error = allowed.file(&folder, stopped).unwrap_err();
        assert_eq!(error, "Stopped by the user.");
        allowed.renew(stop::count());
        assert!(!allowed.may_file(&one), "a stop takes it back");
        let error = allowed.file(&folder, || false).unwrap_err();
        assert_eq!(error, "The user did not allow this folder.");
        allowed.all = true;
        allowed.file(&one, || panic!("asked")).unwrap();
        allowed.all = false;
        assert!(!allowed.may_file(&one));
    }

    #[test]
    fn a_stop_takes_the_sites_back() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let shop = site("https://shop.example");
        let mut allowed = now();
        allowed.site(&shop, || true).unwrap();
        allowed.tab(3, || true).unwrap();
        allowed.own.insert(4);
        allowed.renew(stop::count());
        assert!(allowed.may(&shop) && allowed.tabs.contains(&3) && allowed.own.contains(&4));
        stop::stop();
        allowed.renew(stop::count());
        assert!(!allowed.may(&shop));
        assert!(allowed.tabs.is_empty() && allowed.own.is_empty());
    }

    #[test]
    fn a_yes_that_comes_with_a_stop_counts_for_nothing() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let shop = site("https://shop.example");
        let mut allowed = now();
        let stopped = || {
            stop::stop();
            true
        };
        let error = allowed.site(&shop, stopped).unwrap_err();
        assert_eq!(error, "Stopped by the user.");
        assert!(allowed.sites.is_empty());
        let mut allowed = now();
        assert!(allowed.tab(3, stopped).is_err());
        assert!(allowed.tabs.is_empty());
    }

    #[test]
    fn one_connection_does_not_lend_its_sites_to_another() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let shop = site("https://shop.example");
        let (mut one, mut other) = (now(), now());
        one.site(&shop, || true).unwrap();
        one.site(&shop, || panic!("it is known")).unwrap();
        assert!(!other.may(&shop));
        assert!(other.site(&shop, || false).is_err());
        assert!(!other.may(&shop), "a no is no yes");
    }

    #[test]
    fn switched_off_questions_leave_no_permission_behind() {
        let _alone = stop::ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let shop = site("https://shop.example");
        let mut allowed = now();
        allowed.all = true;
        allowed.site(&shop, || panic!("asked")).unwrap();
        allowed.tab(3, || panic!("asked")).unwrap();
        allowed.all = false;
        assert!(!allowed.may(&shop) && allowed.tabs.is_empty());
    }
}
