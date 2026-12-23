//! What the user has allowed one client in Chrome.
use super::channel::Failure;
use crate::stop;
use std::{collections::HashSet, fmt};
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

/// The permissions of one client. They end with a stop.
#[derive(Default)]
pub struct Allowed {
    /// The value of the stop counter they are valid for.
    pub ticket: u64,
    pub sites: HashSet<Site>,
    /// Tabs of the user it may work in.
    pub tabs: HashSet<u32>,
    /// Tabs it has opened itself.
    pub own: HashSet<u32>,
    /// The user has switched the questions off. Read anew for every call.
    pub all: bool,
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
