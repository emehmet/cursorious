//! What a page wants while an agent works in its tab: dialogs, page loads, new
//! tabs, downloads and files. The user decides, and the agent is told.
use super::*;

/// A page can cause events without end. This many while one request waits.
const MOST_EVENTS: usize = 50;
/// So much is told of a page. The rest is counted.
const MOST_SAID: usize = 20;
/// Of one text.
const LONGEST: usize = 400;
/// Until the extension has found out what is secret in the page.
const HIDE: Duration = or_in_tests(5000, 1000);
pub(super) const LET_GO: &str =
    "Chrome let the tab go, for example because another extension has put a frame into the page.";
const STAYS: &str =
    "The page holds text that is not saved, and the user did not allow leaving it. So it stays.";

/// What has come up during one call.
#[derive(Default)]
pub(super) struct Wants {
    /// How many events the running request has brought.
    pub events: usize,
    /// Those that came while another one was decided.
    pub later: VecDeque<Event>,
    /// For the agent.
    said: Vec<String>,
    left_out: usize,
    /// What still has to be freed of the secrets of its page.
    quotes: Vec<Quote>,
    /// The user has said no while the agent was there. So nothing is asked for these
    /// again in this call, wherever the page leads by itself.
    refused: HashSet<Site>,
    unasked: usize,
    /// The tab whose page has opened this one, and what came of it meanwhile.
    opener: Option<i64>,
    of_opener: Vec<Event>,
}
/// A text of a page and what is said around it.
struct Quote {
    site: Site,
    page: Option<String>,
    before: String,
    text: String,
    /// In place of the text if that cannot be told.
    instead: String,
    after: String,
}

impl Run<'_> {
    pub fn on_event(&mut self, event: Event) -> Result<(), String> {
        let started = Instant::now();
        let result = self.keep(event).and_then(|()| self.handle_all());
        self.away += started.elapsed();
        self.is_refused |= result.is_err();
        result
    }
    fn keep(&mut self, event: Event) -> Result<(), String> {
        self.wants.events += 1;
        if self.wants.events > MOST_EVENTS {
            return Err("The page does not come to rest: too much happens in it at once.".into());
        }
        self.wants.later.push_back(event);
        Ok(())
    }
    /// Until nothing is left. What is told of a page is asked for while it is there.
    pub(super) fn handle_all(&mut self) -> Result<(), String> {
        loop {
            while let Some(event) = self.wants.later.pop_front() {
                let result = self.handle(event);
                if result.is_err() {
                    self.free_quotes();
                    return result;
                }
            }
            if !self.free_quotes() {
                return Ok(());
            }
        }
    }
    /// Runs inside another request, so events are kept until it is over.
    fn ask_inside(&mut self, cmd: &str, args: Value, limit: Duration) -> Result<Value, String> {
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let mut keep = |event| self.keep(event);
        let answer = channel.request(ticket, cmd, args, limit, &mut keep);
        answer.map_err(|e| e.to_string())
    }

    fn handle(&mut self, event: Event) -> Result<(), String> {
        let tab = event.tab();
        if tab != self.tab.chrome_tab {
            if self.wants.opener == Some(tab) {
                self.wants.of_opener.push(event);
            } else if let Event::Held { hold, .. } = event {
                // Nobody works there, so nobody can be asked about it.
                return self.decide(hold, false);
            }
            return Ok(());
        }
        match event {
            Event::Held {
                hold,
                url,
                unsaved,
                from,
                ..
            } => {
                if let Err(why) = self.may_load(&url, unsaved, from) {
                    let _ = self.decide(hold, false);
                    return Err(why);
                }
                self.free_quotes();
                self.decide(hold, true)
            }
            Event::Dialog { .. } => self.on_dialog(event),
            Event::Popup { .. } => self.on_popup(event),
            Event::Download {
                site, name, page, ..
            } => {
                let site = site.and_then(|site| Site::of(&site).ok());
                let before = format!("A download{} has started: ", from_site(&site));
                self.quote(site, page, [&before, &name, "its name cannot be told", "."])
            }
            Event::Files { .. } => self.note("The page wanted a file to be chosen, and nothing was opened. Only the user can choose files, so leave this to them."),
            Event::More { count, .. } => self.note(&format!("{count} more things have happened between two calls. They are left out.")),
            // One from before was about an attachment that is over.
            Event::Detached { .. } if self.is_attached => Err(LET_GO.into()),
            // The user has answered in the tab. Who asks about it looks for it.
            Event::Detached { .. } | Event::Closed { .. } => Ok(()),
        }
    }
    /// Before a page is loaded.
    fn may_load(&mut self, url: &str, unsaved: bool, from: Option<String>) -> Result<(), String> {
        // Otherwise the agent has done nothing here, so it is the user's own or the
        // page's, and must not wait. It is no permission: `read` checks.
        if self.acts {
            self.ask_for(url)?;
        }
        let from = from.and_then(|from| Site::of(&from).ok());
        match !unsaved || self.may_leave(None, from, Some(url))? {
            true => Ok(()),
            false => Err(STAYS.into()),
        }
    }
    fn decide(&mut self, hold: Value, allow: bool) -> Result<(), String> {
        let args = json!({"hold": hold, "allow": allow});
        self.ask_inside("held", args, QUICK).map(|_| ())
    }

    // ------------------------------------------------------------- questions

    /// The questions end with a no when there is nothing left to ask about: the
    /// tab is gone, or the user has answered this dialog there.
    pub(super) fn watch(&mut self, dialog: Option<u64>) {
        let (channel, ticket) = (self.tab.channel.clone(), self.ticket);
        let mine = self.tab.chrome_tab;
        self.questions.until(Arc::new(move || {
            let is_end = |event: &Event| match event {
                Event::Detached { tab, .. } => (*tab == mine).then_some(()),
                Event::Closed { dialog: closed, .. } => (Some(*closed) == dialog).then_some(()),
                _ => None,
            };
            channel.is_gone() || channel.find(ticket, is_end).is_some()
        }));
    }
    /// What has come, but was not handled yet.
    fn find<T>(&self, wanted: impl Fn(&Event) -> Option<T>) -> Option<T> {
        let kept = self.wants.later.iter().find_map(&wanted);
        kept.or_else(|| self.tab.channel.find(self.ticket, wanted))
    }
    /// A no that comes because the tab is gone is none of the user.
    pub(super) fn is_there(&self) -> Result<(), String> {
        if self.tab.channel.is_gone() {
            return Err(Failure::Gone.to_string());
        }
        let mine = self.tab.chrome_tab;
        let gone = |event: &Event| {
            matches!(event, Event::Detached { tab, .. } if *tab == mine).then_some(())
        };
        match self.is_attached && self.find(gone).is_some() {
            true => Err(LET_GO.into()),
            false => Ok(()),
        }
    }
    /// About something the page itself asks. These are asked with the questions
    /// switched off too. After a no it could go on and on, so nobody hears of it.
    fn ask_of_page(
        &mut self,
        site: &Site,
        dialog: Option<u64>,
        ask: impl FnOnce(&mut dyn Questions) -> bool,
    ) -> Result<bool, String> {
        if self.has_heard_no() {
            self.wants.unasked += 1;
            return Ok(false);
        }
        self.is_there()?;
        self.watch(dialog);
        let yes = self.tab.allowed.hears(|| ask(self.questions));
        self.watch(None);
        let mut yes = yes?;
        self.is_there()?;
        let closed = |event: &Event| match event {
            Event::Closed {
                dialog: closed,
                accepted,
                ..
            } if Some(*closed) == dialog => Some(*accepted),
            _ => None,
        };
        if let Some(accepted) = self.find(closed) {
            yes = accepted;
        }
        if !yes {
            self.wants.refused.insert(site.clone());
            self.wants.refused.insert(self.tab.site.clone());
        }
        Ok(yes)
    }
    fn has_heard_no(&self) -> bool {
        self.wants.refused.contains(&self.tab.site)
    }
    fn may_leave(
        &mut self,
        dialog: Option<u64>,
        site: Option<Site>,
        url: Option<&str>,
    ) -> Result<bool, String> {
        // Without a site nobody would know what the question is about.
        let Some(site) = site else {
            return Ok(false);
        };
        self.ask_of_page(&site, dialog, |questions| questions.leave(&site, url))
    }

    fn on_dialog(&mut self, event: Event) -> Result<(), String> {
        let Event::Dialog {
            dialog,
            kind,
            text,
            answered,
            site,
            page,
            ..
        } = event
        else {
            return Ok(());
        };
        let site = site.and_then(|site| Site::of(&site).ok());
        let unasked = self.wants.unasked;
        let accept = match (kind.as_str(), &site) {
            ("alert", _) => true,
            ("confirm", Some(site)) if !answered => {
                self.ask_of_page(site, Some(dialog), |questions| {
                    questions.confirm(site, &text)
                })?
            }
            // The page is older than the attachment, or it would be held.
            ("beforeunload", _) if !answered => self.may_leave(Some(dialog), site.clone(), None)?,
            _ => false,
        };
        if !answered {
            let args = json!({"tab": self.tab.chrome_tab, "dialog": dialog, "accept": accept});
            self.ask_inside("dialog", args, QUICK)?;
        }
        if self.wants.unasked > unasked {
            return Ok(());
        }
        let is_asked = !answered && site.is_some();
        let has = match (kind.as_str(), is_asked, accept) {
            ("alert", ..) => "has shown a message, which was closed",
            ("confirm", false, _) => "has asked a question, which was cancelled",
            ("confirm", _, true) => "has asked a question, and the user has said yes",
            ("confirm", ..) => "has asked a question, and the user has not said yes",
            ("beforeunload", _, true) => {
                "was left with text that is not saved, as the user has said yes"
            }
            ("beforeunload", ..) => {
                "stays, as it holds text that is not saved and the user has not said yes"
            }
            _ => "has asked for a text, which was cancelled, as only the user can give one",
        };
        let who = if answered {
            "Between two calls a page"
        } else {
            "A page"
        };
        let what = format!("{who}{} {has}", from_site(&site));
        match kind.as_str() {
            // Chrome shows a text of its own.
            "beforeunload" => self.note(&format!("{what}.")),
            _ => self.quote(
                site,
                page,
                [&format!("{what}: "), &text, "its text cannot be told", "."],
            ),
        }
    }

    // -------------------------------------------------------------- new tabs

    fn on_popup(&mut self, event: Event) -> Result<(), String> {
        let Event::Popup {
            url: address,
            sized,
            post,
            page,
            ..
        } = event
        else {
            return Ok(());
        };
        let Ok(url) = web(&address) else {
            return self.note(&match address.as_str() {
                "about:blank" => "The page wanted to open an empty window, and it was not opened. Sign-in windows are left to the user.".into(),
                // Only the kind is known, such as `mailto:`.
                _ => format!("The page wanted to open a new tab with an address that begins with “{}”, and it was not opened. Only http and https can be.", quoted(&address, 40)),
            });
        };
        let site = Site::from(&url);
        let why = match () {
            _ if post => Some("It would send a form there."),
            _ if sized => Some("Sign-in windows are left to the user."),
            _ if !self.acts => Some("Nothing is opened while a page is only looked at."),
            _ => None,
        };
        let name = site.to_string();
        let tell = |run: &mut Self, before: &str, after: &str| {
            run.quote(
                Some(site.clone()),
                page.clone(),
                [before, &address, &name, after],
            )
        };
        let not_opened = |run: &mut Self, why: &str| {
            let after = format!(" in a new tab, and it was not opened. {why}");
            tell(run, "The page wanted to open ", &after)
        };
        if let Some(why) = why {
            return not_opened(self, why);
        }
        if self.has_heard_no() {
            self.wants.unasked += 1;
            return Ok(());
        }
        let risk = match risk_of(&url) {
            Ok(risk) => risk,
            Err(why) => return not_opened(self, &why),
        };
        let may = risk.map_or(Ok(()), |what| self.ask_risky(&what));
        if may.and_then(|()| self.ask_for(url.as_str())).is_err() {
            self.sure()?;
            self.is_there()?;
            self.wants.refused.insert(self.tab.site.clone());
            return not_opened(self, "The user did not allow it.");
        }
        match self.open_tab(&url)? {
            (number, None) => tell(
                self,
                "The page has opened ",
                &format!(" in the new tab {number}."),
            ),
            (number, Some(e)) => tell(
                self,
                "The page wanted to open ",
                &format!(" in a new tab. That is {number}, but the page is not there: {e}"),
            ),
        }
    }
    /// In the background, with a page whose site is allowed. Gives its number, and
    /// why the page is not there.
    pub(super) fn open_tab(&mut self, url: &Url) -> Result<(u32, Option<String>), String> {
        // While the page is still what it was.
        self.free_quotes();
        let answer = self.ask_inside("open", json!({"group": self.client}), QUICK)?;
        let chrome_tab = opened(&answer)?;
        let channel = self.tab.channel.clone();
        let number = channel::tab_number(&channel, chrome_tab);
        self.tab.allowed.own.insert(number);
        let _working = channel.work(chrome_tab);
        let tab = Tab {
            channel,
            chrome_tab,
            number,
            site: Site::from(url),
            allowed: &mut *self.tab.allowed,
        };
        let mut run = Run::new(tab, &mut *self.questions, &self.client, true, false);
        run.wants.opener = Some(self.tab.chrome_tab);
        let result = run.attach().and_then(|()| run.go(url));
        let wants = std::mem::take(&mut run.wants);
        drop(run);
        self.watch(None);
        self.sure()?;
        self.wants.later.extend(wants.of_opener);
        for said in wants.said {
            self.note(&said)?;
        }
        self.wants.left_out += wants.left_out;
        self.wants.unasked += wants.unasked;
        // Or a page could open one that asks in its place.
        if !wants.refused.is_empty() {
            self.wants.refused.insert(self.tab.site.clone());
        }
        Ok((number, result.err()))
    }

    // ---------------------------------------------------------- for the agent

    /// Once for the same.
    pub(super) fn note(&mut self, what: &str) -> Result<(), String> {
        let wants = &mut self.wants;
        if !wants.said.iter().any(|said| said == what) {
            match wants.said.len() < MOST_SAID {
                true => wants.said.push(what.into()),
                false => wants.left_out += 1,
            }
        }
        Ok(())
    }
    /// `[before, text, instead, after]`. The text only from a site the user has
    /// allowed, and once it is free of secrets.
    fn quote(
        &mut self,
        site: Option<Site>,
        page: Option<String>,
        [before, text, instead, after]: [&str; 4],
    ) -> Result<(), String> {
        match site.filter(|site| self.tab.allowed.may(site)) {
            None => self.note(&format!("{before}{instead}{after}")),
            Some(site) => {
                self.wants.quotes.push(Quote {
                    site,
                    page,
                    before: before.into(),
                    text: text.into(),
                    instead: instead.into(),
                    after: after.into(),
                });
                Ok(())
            }
        }
    }
    /// Takes out of the texts what `read` would hide. Says whether there were any.
    fn free_quotes(&mut self) -> bool {
        // They wait for the end of the attaching.
        if !self.is_attached || self.wants.quotes.is_empty() {
            return false;
        }
        let mut quotes = std::mem::take(&mut self.wants.quotes);
        while let Some(page) = quotes.first().map(|quote| quote.page.clone()) {
            let (these, others) = quotes.into_iter().partition(|quote| quote.page == page);
            quotes = others;
            let these: Vec<Quote> = these;
            let texts: Vec<&str> = these.iter().map(|quote| quote.text.as_str()).collect();
            // With the questions switched off its site is not among the allowed ones.
            let sites = self.tab.allowed.sites.iter();
            let sites = sites.chain(these.iter().map(|quote| &quote.site));
            let sites: HashSet<String> = sites.map(Site::to_string).collect();
            let args =
                json!({"tab": self.tab.chrome_tab, "sites": sites, "page": page, "texts": texts});
            let answer = self.ask_inside("hide", args, HIDE).unwrap_or_default();
            for (i, quote) in these.iter().enumerate() {
                let text = answer[i].as_str().map(|text| quoted(text, LONGEST));
                let text = text.map_or(quote.instead.clone(), |text| format!("“{text}”"));
                let _ = self.note(&format!("{}{text}{}", quote.before, quote.after));
            }
        }
        true
    }
    /// Everything the page has said in this call.
    pub(super) fn page_said(&self) -> Vec<String> {
        let mut said = self.wants.said.clone();
        if self.wants.left_out > 0 {
            said.push(format!("{} more are left out.", self.wants.left_out));
        }
        if self.wants.unasked > 0 {
            said.push(format!("{} more questions of the page were answered with no without asking the user, as they have not said yes before. Call again if they should be asked.", self.wants.unasked));
        }
        said
    }
}

fn from_site(site: &Option<Site>) -> String {
    match site {
        Some(site) => format!(" from {}", site_shown(site)),
        None => " without a site".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{
        channel::tests::{wait_for, Place},
        run::tests::{held, *},
    };

    const NEW: i64 = 60;

    fn dialog(kind: &str, text: &str) -> Value {
        json!({"event": "dialog", "tab": 7, "dialog": 3, "kind": kind, "text": text, "answered": false, "site": "https://shop.example", "page": "L"})
    }
    fn popup(url: &str) -> Value {
        json!({"event": "popup", "tab": 7, "url": url, "sized": false, "post": false, "page": "L"})
    }
    fn with(mut event: Value, key: &str, value: Value) -> Value {
        event[key] = value;
        event
    }
    fn said(result: &Value) -> Vec<&str> {
        let said = result["page_said"].as_array();
        said.map_or(vec![], |all| {
            all.iter().map(|s| s.as_str().unwrap()).collect()
        })
    }
    /// How dialogs were answered.
    fn answers(browser: &Browser) -> Vec<bool> {
        let all = browser.heard.iter().filter(|c| c["cmd"] == "dialog");
        all.map(|c| c["accept"].as_bool().unwrap()).collect()
    }
    fn shop(place: &Place) -> Browser {
        Browser::new(place, &[(7, SHOP, "Cart")])
    }
    fn client<'a>(says: impl FnMut(&str) -> bool + Send + 'a) -> Client<'a> {
        let mut client = Client::new(says);
        client.allowed.sites.insert(Site::of(SHOP).unwrap());
        client
    }
    /// Events in a tab of the agent, whose page can open another one.
    fn opening(
        client: &mut Client,
        browser: &mut Browser,
        mut events: Vec<Value>,
        mut extra: impl FnMut(&mut Browser, &Value) -> bool,
    ) -> Result<Value, String> {
        let target = Target::New(Url::parse(SHOP).unwrap());
        client.call(browser, target, Some(vec![]), |browser, command| {
            if command["cmd"] == "read" {
                for event in events.drain(..) {
                    browser.is_told(with(event, "tab", json!(50)));
                }
            }
            let is_second = browser.heard.iter().filter(|c| c["cmd"] == "open").count() == 2;
            if command["cmd"] == "open" && is_second {
                browser
                    .tabs
                    .push((NEW, "about:blank".into(), String::new()));
                browser.fake.answer(command, json!({"tab": NEW}));
                return true;
            }
            extra(browser, command)
        })
    }
    fn opens(browser: &Browser) -> usize {
        browser.commands().iter().filter(|c| **c == "open").count()
    }

    #[test]
    fn unsaved_text_is_only_left_with_a_yes() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for all in [false, true] {
            for (acts, says) in [(true, true), (true, false), (false, true), (false, false)] {
                chrome.heard.clear();
                let mut client = client(|_| says);
                client.allowed.all = all;
                let next = format!("{SHOP}?next");
                let result = match acts {
                    true => do_while(&mut client, &mut chrome, held(&next, true)),
                    false => client.look_while(&mut chrome, held(&next, true)),
                };
                assert_eq!(
                    client.user.asked,
                    [format!("leave https://shop.example {next}")]
                );
                assert_eq!(decisions(&chrome), [(json!(5), json!(says))]);
                match result {
                    Ok(_) => assert!(says),
                    Err(error) => assert!(!says && error.contains(STAYS), "{error}"),
                }
                assert_eq!(chrome.commands().last(), Some(&"idle"));
            }
        }
    }

    #[test]
    fn unsaved_text_and_a_new_site_are_two_questions() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|_| true);
        do_while(&mut client, &mut chrome, held(NEWS, true)).unwrap();
        assert_eq!(
            client.user.asked,
            [
                format!("site https://news.example {NEWS}"),
                format!("leave https://shop.example {NEWS}")
            ]
        );
        assert!(client.allowed.may(&Site::of(NEWS).unwrap()));
    }

    #[test]
    fn a_yes_for_a_step_is_none_for_what_comes_of_it() {
        let place = Place::new();
        let mut chrome = shop(&place);
        chrome.controls = vec![control("Button", "Delete")];
        let mut client =
            client(|question| question.starts_with("risky") || question.starts_with("tab"));
        let target = Target::Number(chrome.number(7));
        let press = steps(json!([{"press": "Delete"}]));
        let error = client.call(&mut chrome, target, press, |browser, command| {
            if command["cmd"] == "press" {
                browser.is_told(held(SHOP, true));
            }
            false
        });
        assert!(error.unwrap_err().contains(STAYS));
        assert!(client.user.asked.last().unwrap().starts_with("leave"));
        assert_eq!(decisions(&chrome), [(json!(5), json!(false))]);
    }

    #[test]
    fn a_question_of_the_page_is_left_to_the_user() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for (all, says) in [(false, true), (false, false), (true, true), (true, false)] {
            chrome.heard.clear();
            let mut client = client(|_| says);
            client.allowed.all = all;
            let page = do_while(&mut client, &mut chrome, dialog("confirm", "Sure?")).unwrap();
            assert_eq!(client.user.asked, ["confirm https://shop.example Sure?"]);
            assert_eq!(answers(&chrome), [says]);
            let end = if says {
                "the user has said yes"
            } else {
                "the user has not said yes"
            };
            assert_eq!(
                said(&page),
                [format!(
                    "A page from https://shop.example has asked a question, and {end}: “Sure?”."
                )]
            );
        }
    }

    #[test]
    fn messages_are_closed_and_what_wants_a_text_is_cancelled() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|question| panic!("{question}"));
        let both = vec![dialog("alert", "Saved"), dialog("prompt", "Name?")];
        let page = do_while_all(&mut client, &mut chrome, both).unwrap();
        assert_eq!(answers(&chrome), [true, false]);
        assert_eq!(said(&page), [
            "A page from https://shop.example has shown a message, which was closed: “Saved”.",
            "A page from https://shop.example has asked for a text, which was cancelled, as only the user can give one: “Name?”.",
        ]);
    }

    #[test]
    fn what_came_between_two_calls_is_only_told() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|question| panic!("{question}"));
        let kept = |kind, text| with(dialog(kind, text), "answered", json!(true));
        for event in [
            kept("alert", "Saved"),
            kept("confirm", "Sure?"),
            kept("prompt", "Name?"),
            json!({"event": "more", "tab": 7, "count": 9}),
            with(kept("alert", "Other tab"), "tab", json!(8)),
        ] {
            chrome.is_told(event);
        }
        chrome.is_told(json!({"event": "files", "tab": 1}));
        wait_for("no event", || chrome.fake.waiting_events() == 1);
        let page = client.look(&mut chrome, 7).unwrap();
        assert_eq!(
            chrome.commands(),
            ["tabs", "attach", "hide", "read", "idle"]
        );
        assert_eq!(said(&page), [
            "9 more things have happened between two calls. They are left out.",
            "Between two calls a page from https://shop.example has shown a message, which was closed: “Saved”.",
            "Between two calls a page from https://shop.example has asked a question, which was cancelled: “Sure?”.",
            "Between two calls a page from https://shop.example has asked for a text, which was cancelled, as only the user can give one: “Name?”.",
        ]);
        let page = client.look(&mut chrome, 7).unwrap();
        assert!(said(&page).is_empty(), "told once");
    }

    #[test]
    fn an_older_page_asks_itself_before_it_is_left() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for says in [true, false] {
            chrome.heard.clear();
            let mut client = client(|_| says);
            client.allowed.all = true;
            let page = do_while(&mut client, &mut chrome, dialog("beforeunload", "")).unwrap();
            assert_eq!(client.user.asked, ["leave https://shop.example -"]);
            assert_eq!(answers(&chrome), [says]);
            assert_eq!(said(&page).len(), 1);
        }
    }

    #[test]
    fn who_has_said_no_is_not_asked_again_by_the_same_page() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|_| false);
        let mut all = vec![dialog("confirm", "Sure?"); 30];
        all.push(popup(NEWS));
        all.push(dialog("beforeunload", ""));
        let page = do_while_all(&mut client, &mut chrome, all).unwrap();
        assert_eq!(client.user.asked.len(), 1);
        assert_eq!(answers(&chrome), [false; 31]);
        assert_eq!(opens(&chrome), 1);
        let said = said(&page);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(
            said[1].starts_with("31 more questions of the page were answered with no"),
            "{said:?}"
        );
    }

    #[test]
    fn a_no_holds_until_the_agent_goes_to_another_site() {
        let place = Place::new();
        let shop = "https://shop.example/2";
        // Where the agent goes by itself, and how often the user is asked then.
        for (goes, asked) in [
            (vec![shop], 1),
            (vec![NEWS], 2),
            (vec![NEWS, shop], 2),
            (vec![NEWS, "https://news.example/2"], 2),
        ] {
            let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
            let mut client = client(|_| false);
            client.allowed.sites.insert(Site::of(NEWS).unwrap());
            let target = Target::New(Url::parse(SHOP).unwrap());
            let steps: Vec<Value> = goes.iter().map(|url| json!({ "go": url })).collect();
            let mut is_read = false;
            let page = client
                .call(
                    &mut chrome,
                    target,
                    super::super::tests::steps(json!(steps)),
                    |browser, command| {
                        // Once on each page, before it is left.
                        let is_go = command["cmd"] == "go";
                        if command["cmd"] == "read" && !is_read {
                            let url = browser.tabs.last().unwrap().1.clone();
                            let site = Site::of(&url).unwrap().to_string();
                            let sure = with(dialog("confirm", "Sure?"), "site", json!(site));
                            browser.is_told(with(sure, "tab", json!(50)));
                        }
                        is_read = !is_go && (is_read || command["cmd"] == "read");
                        false
                    },
                )
                .unwrap();
            let of_page = |q: &&String| q.starts_with("confirm");
            assert_eq!(
                client.user.asked.iter().filter(of_page).count(),
                asked,
                "{goes:?} {page}"
            );
        }
    }

    #[test]
    fn a_page_that_leads_elsewhere_by_itself_does_not_ask_again() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|_| false);
        client.allowed.sites.insert(Site::of(NEWS).unwrap());
        let of_news = with(
            dialog("confirm", "And now?"),
            "site",
            json!("https://news.example"),
        );
        let all = vec![dialog("confirm", "Sure?"), held(NEWS, false), of_news];
        do_while_all(&mut client, &mut chrome, all).unwrap();
        assert_eq!(client.user.asked, ["confirm https://shop.example Sure?"]);
    }

    #[test]
    fn a_page_that_never_ends_ends_the_call() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for event in [
            dialog("confirm", "Sure?"),
            popup(NEWS),
            json!({"event": "download", "site": "https://shop.example", "name": "a", "page": "L", "late": false}),
        ] {
            chrome.heard.clear();
            let mut client = client(|_| false);
            let target = Target::Number(chrome.number(7));
            let result = client.call(&mut chrome, target, None, |browser, command| {
                // The next one comes before the answer.
                let is_next = match command["cmd"].as_str().unwrap() {
                    "dialog" => true,
                    "read" => browser.heard.iter().filter(|c| c["cmd"] == "read").count() == 1,
                    _ => false,
                };
                for _ in 0..if event["event"] == "dialog" { 1 } else { 1000 } {
                    if is_next {
                        browser.is_told(with(event.clone(), "tab", json!(7)));
                    }
                }
                false
            });
            let error = result.unwrap_err();
            assert!(error.contains("too much happens"), "{error}");
            assert!(client.user.asked.len() <= 1, "{:?}", client.user.asked);
            assert_eq!(chrome.commands().last(), Some(&"idle"));
        }
    }

    #[test]
    fn a_new_tab_opens_behind_with_the_address_the_page_wanted() {
        let place = Place::new();
        let mut chrome = shop(&place);
        // Known, new, and one that is risky on a known site.
        let logout = "https://shop.example/logout";
        for (url, asked) in [
            ("https://shop.example/help", vec![]),
            (NEWS, vec![format!("site https://news.example {NEWS}")]),
            (
                logout,
                vec!["risky open an address with “logout” on https://shop.example".into()],
            ),
        ] {
            chrome.heard.clear();
            let mut client = client(|_| true);
            let page = opening(&mut client, &mut chrome, vec![popup(url)], |_, _| false).unwrap();
            assert_eq!(client.user.asked, asked);
            let number = chrome.number(NEW);
            assert_eq!(
                said(&page),
                [format!(
                    "The page has opened “{url}” in the new tab {number}."
                )]
            );
            assert!(client.allowed.own.contains(&number));
            let of_new: Vec<&Value> = chrome.heard.iter().filter(|c| c["tab"] == NEW).collect();
            let commands: Vec<&str> = of_new.iter().map(|c| c["cmd"].as_str().unwrap()).collect();
            assert_eq!(commands, ["attach", "go", "idle"]);
            assert_eq!(of_new[1]["url"], url);
            assert!(chrome
                .heard
                .iter()
                .filter(|c| c["cmd"] == "open")
                .all(|c| c["group"] == "Claude"));
        }
    }

    #[test]
    fn without_a_yes_no_tab_opens_and_the_call_goes_on() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for url in [NEWS, "https://shop.example/logout"] {
            chrome.heard.clear();
            let mut client = client(|_| false);
            let page = do_while(&mut client, &mut chrome, popup(url)).unwrap();
            assert_eq!(client.user.asked.len(), 1);
            assert_eq!(opens(&chrome), 1);
            assert!(
                said(&page)[0]
                    .ends_with("in a new tab, and it was not opened. The user did not allow it."),
                "{page}"
            );
            assert!(
                !page.to_string().contains("today"),
                "the site is not allowed"
            );
        }
    }

    #[test]
    fn what_cannot_be_opened_is_only_named() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for (event, wanted) in [
            (with(popup("https://shop.example/a"), "post", json!(true)), "The page wanted to open “https://shop.example/a” in a new tab, and it was not opened. It would send a form there."),
            (with(popup("https://shop.example/a"), "sized", json!(true)), "The page wanted to open “https://shop.example/a” in a new tab, and it was not opened. Sign-in windows are left to the user."),
            (with(popup(NEWS), "sized", json!(true)), "The page wanted to open https://news.example in a new tab, and it was not opened. Sign-in windows are left to the user."),
            (popup("about:blank"), "The page wanted to open an empty window, and it was not opened. Sign-in windows are left to the user."),
            (popup("mailto:"), "The page wanted to open a new tab with an address that begins with “mailto:”, and it was not opened. Only http and https can be."),
            (json!({"event": "files"}), "The page wanted a file to be chosen, and nothing was opened. Only the user can choose files, so leave this to them."),
        ] {
            chrome.heard.clear();
            let mut client = client(|question| panic!("{question}"));
            let page = do_while(&mut client, &mut chrome, event).unwrap();
            assert_eq!(said(&page), [wanted]);
            assert_eq!(opens(&chrome), 1);
        }
        let mut client = client(|question| panic!("{question}"));
        chrome.heard.clear();
        let page = client.look_while(&mut chrome, popup(NEWS)).unwrap();
        assert!(said(&page)[0].contains("only looked at"), "{page}");
        assert_eq!(opens(&chrome), 0);
    }

    #[test]
    fn a_new_tab_that_leads_elsewhere_is_asked_for_and_the_first_page_waits() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for says in [true, false] {
            chrome.heard.clear();
            let mut client = client(|_| says);
            let page = opening(
                &mut client,
                &mut chrome,
                vec![popup("https://shop.example/out")],
                |browser, command| {
                    if command["cmd"] == "go" && command["tab"] == NEW {
                        // Held in both, and the page before stays to be decided.
                        browser.is_told(with(
                            with(held(SHOP, false), "tab", json!(50)),
                            "hold",
                            json!(8),
                        ));
                        browser.is_told(with(held(NEWS, false), "tab", json!(NEW)));
                        return !says;
                    }
                    false
                },
            )
            .unwrap();
            assert_eq!(
                client.user.asked,
                [format!("site https://news.example {NEWS}")]
            );
            assert_eq!(
                decisions(&chrome),
                [(json!(5), json!(says)), (json!(8), json!(true))]
            );
            let number = chrome.number(NEW);
            let end = if says {
                format!("in the new tab {number}.")
            } else {
                format!("in a new tab. That is {number}, but the page is not there: The user did not allow https://news.example.")
            };
            assert!(said(&page)[0].ends_with(&end), "{page}");
        }
    }

    #[test]
    fn a_download_is_told_with_its_name_only_from_an_allowed_site() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|question| panic!("{question}"));
        let download = |site: Value, name: &str| json!({"event": "download", "site": site, "name": name, "page": "L", "late": false});
        let all = vec![
            download(json!("https://shop.example"), "all “1”.csv"),
            download(json!("https://news.example"), "secret.csv"),
            download(json!(null), "x.csv"),
        ];
        let page = do_while_all(&mut client, &mut chrome, all).unwrap();
        // Which one is told first depends on when they come.
        let mut said = said(&page);
        said.sort();
        assert_eq!(
            said,
            [
                "A download from https://news.example has started: its name cannot be told.",
                "A download from https://shop.example has started: “all '1'.csv”.",
                "A download without a site has started: its name cannot be told.",
            ]
        );
    }

    #[test]
    fn a_text_is_told_without_what_is_secret_in_the_page() {
        let place = Place::new();
        let mut chrome = shop(&place);
        // Hidden, not known, no answer.
        for (answer, end) in [
            (json!(["It is [hidden]"]), ": “It is [hidden]”."),
            (json!([null]), ": its text cannot be told."),
            (json!({}), ": its text cannot be told."),
        ] {
            chrome.heard.clear();
            let mut client = client(|_| true);
            client.allowed.all = true;
            client.allowed.sites.clear();
            let target = Target::Number(chrome.number(7));
            let page = client
                .call(&mut chrome, target, None, |browser, command| {
                    match command["cmd"].as_str().unwrap() {
                        "read" if !browser.commands().contains(&"dialog") => {
                            browser.is_told(dialog("alert", "It is hunter22"))
                        }
                        "hide" => {
                            assert_eq!(
                                (&command["page"], &command["sites"]),
                                (&json!("L"), &json!(["https://shop.example"]))
                            );
                            browser.fake.answer(command, answer.clone());
                            return true;
                        }
                        _ => {}
                    }
                    false
                })
                .unwrap();
            assert!(said(&page)[0].ends_with(end), "{page}");
            assert!(!page.to_string().contains("hunter22"));
        }
    }

    #[test]
    fn what_a_page_says_is_asked_for_before_it_goes() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|_| true);
        do_while_all(
            &mut client,
            &mut chrome,
            vec![dialog("alert", "Saved"), held(SHOP, false)],
        )
        .unwrap();
        let wanted: Vec<&str> = chrome
            .commands()
            .into_iter()
            .filter(|c| ["dialog", "hide", "held"].contains(c))
            .collect();
        assert_eq!(wanted, ["dialog", "hide", "held"]);
    }

    #[test]
    fn a_tab_that_chrome_lets_go_ends_the_call_without_a_stop() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let before = stop::count();
        let mut client = client(|_| true);
        let gone = json!({"event": "detached", "reason": "target_closed"});
        let error = do_while(&mut client, &mut chrome, gone).unwrap_err();
        assert!(error.contains(LET_GO), "{error}");
        assert_eq!(stop::count(), before);
        assert_eq!(chrome.commands().last(), Some(&"idle"));
    }

    #[test]
    fn a_question_ends_with_the_tab() {
        let place = Place::new();
        let gone = || json!({"event": "detached", "tab": 7, "reason": "target_closed"});
        for event in [dialog("confirm", "Sure?"), held(SHOP, true), popup(NEWS)] {
            for is_closed in [false, true] {
                let mut chrome = shop(&place);
                let mut client = client(|_| false);
                client.user.waits = true;
                let target = Target::Number(chrome.number(7));
                client.allowed.tabs.insert(chrome.number(7));
                let mut is_asked = false;
                let error = client
                    .call(
                        &mut chrome,
                        target,
                        steps(json!([{"wait_ms": 1}])),
                        |browser, command| {
                            if command["cmd"] == "read" && !is_asked {
                                is_asked = true;
                                browser.is_told(event.clone());
                                if is_closed {
                                    browser.fake.close();
                                    return true;
                                }
                                browser.is_told(gone());
                            }
                            false
                        },
                    )
                    .unwrap_err();
                let why = if is_closed {
                    "The connection to Chrome has ended."
                } else {
                    LET_GO
                };
                assert!(error.contains(why), "{error}");
                assert!(opens(&chrome) == 0 && answers(&chrome).is_empty());
            }
        }
    }

    #[test]
    fn who_answers_in_the_tab_is_not_asked_any_more() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for accepted in [true, false] {
            let mut client = client(|_| false);
            client.user.waits = true;
            let both = vec![
                dialog("confirm", "Sure?"),
                json!({"event": "closed", "dialog": 3, "accepted": accepted}),
            ];
            let page = do_while_all(&mut client, &mut chrome, both).unwrap();
            let end = if accepted {
                "has said yes"
            } else {
                "has not said yes"
            };
            assert!(said(&page)[0].contains(end), "{page}");
        }
    }

    #[test]
    fn a_tab_that_cannot_be_attached_says_why() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for why in [
            "Cannot access a chrome-extension:// URL of different extension",
            "Chrome has let the tab go.",
        ] {
            chrome.heard.clear();
            let mut client = client(|question| panic!("{question}"));
            let target = Target::Number(chrome.number(7));
            let error = client.call(&mut chrome, target, None, |browser, command| {
                let is_it = command["cmd"] == "attach";
                if is_it {
                    browser.is_told(json!({"id": command["id"], "error": why}));
                }
                is_it
            });
            assert_eq!(error.unwrap_err(), LET_GO);
            assert_eq!(chrome.commands(), ["tabs", "attach", "idle"], "tried once");
        }
    }

    #[test]
    fn go_from_unsaved_text_opens_a_new_tab() {
        let place = Place::new();
        let mut chrome = shop(&place);
        let mut client = client(|_| true);
        let next = "https://shop.example/next";
        let target = Target::Number(chrome.number(7));
        let error = client
            .call(
                &mut chrome,
                target,
                steps(json!([{"go": next}, {"press": "Save"}])),
                |browser, command| {
                    match command["cmd"].as_str().unwrap() {
                        "go" if command["tab"] == 7 => {
                            browser.is_told(json!({"id": command["id"], "error": "unsaved"}))
                        }
                        "open" => {
                            browser
                                .tabs
                                .push((NEW, "about:blank".into(), String::new()));
                            browser.fake.answer(command, json!({"tab": NEW}));
                        }
                        _ => return false,
                    }
                    true
                },
            )
            .unwrap_err();
        let number = chrome.number(NEW);
        assert!(
            error.contains(&format!(
                "{UNSAVED} The address was opened in the new tab {number} instead, so go on there."
            )),
            "{error}"
        );
        assert!(chrome
            .heard
            .iter()
            .any(|c| c["cmd"] == "go" && c["tab"] == NEW && c["url"] == next));
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn a_stop_during_a_question_of_the_page_ends_everything() {
        let place = Place::new();
        let mut chrome = shop(&place);
        for event in [
            dialog("confirm", "Sure?"),
            dialog("beforeunload", ""),
            held(SHOP, true),
            popup(NEWS),
        ] {
            chrome.heard.clear();
            let mut client = client(|_| {
                stop::stop();
                true
            });
            let result = do_while(&mut client, &mut chrome, event);
            assert_eq!(result.unwrap_err(), "Stopped by the user.");
            assert_eq!(chrome.commands().last(), Some(&"stop"), "nothing after it");
        }
    }
}
