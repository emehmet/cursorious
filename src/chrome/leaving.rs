//! Chrome shows a bar while the extension is attached to a tab, and the page is not
//! quite as it is without us. So a tab is let go when no call has come for it for a
//! while, also one that was only read.
use super::channel::Channel;
use std::{
    cell::Cell,
    sync::{Arc, Mutex, MutexGuard, Weak},
    thread::{sleep, spawn},
    time::{Duration, Instant},
};

/// The agent thinks between two calls. The same as for a window, see `lock`.
const AFTER: Duration = Duration::from_secs(8);
/// So long after an input the extension catches new tabs that come of it, see
/// `ACTIVE` in wants.js. A tab that is let go could open one in front of the user.
const CATCHES: Duration = Duration::from_secs(5);

/// A tab that no call uses now.
struct Rest {
    channel: Weak<Channel>,
    tab: i64,
    ends: Instant,
}
/// Held while a tab is let go, so a call either comes before that or attaches anew.
static RESTS: Mutex<Vec<Rest>> = Mutex::new(Vec::new());

fn rests() -> MutexGuard<'static, Vec<Rest>> {
    RESTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A call uses this tab as long as this exists, the questions to the user included.
/// It has to be there before the first command of the call.
pub struct Stay {
    channel: Arc<Channel>,
    tab: i64,
    is_last: bool,
    input: Cell<Option<Instant>>,
}
impl Stay {
    pub fn begin(channel: &Arc<Channel>, tab: i64, is_last: bool) -> Self {
        let is_it =
            |r: &Rest| r.tab == tab && std::ptr::eq(r.channel.as_ptr(), Arc::as_ptr(channel));
        rests().retain(|rest| !is_it(rest));
        Self {
            channel: channel.clone(),
            tab,
            is_last,
            input: Cell::new(None),
        }
    }
    /// A key or a click was sent to the page.
    pub fn has_input(&self) {
        self.input.set(Some(Instant::now()));
    }
}
impl Drop for Stay {
    fn drop(&mut self) {
        let now = Instant::now();
        let ends = match (self.is_last, self.input.get()) {
            (false, _) => now + AFTER,
            (true, Some(input)) => input + CATCHES,
            (true, None) => now,
        };
        let mut rests = rests();
        if ends <= now {
            return self.channel.release(self.tab);
        }
        rests.push(Rest {
            channel: Arc::downgrade(&self.channel),
            tab: self.tab,
            ends,
        });
        spawn(move || {
            sleep(ends.saturating_duration_since(Instant::now()));
            let_go(Instant::now());
        });
    }
}

/// Every tab whose time is over. A tab that is not attached at all is left as it is.
fn let_go(now: Instant) {
    rests().retain(|rest| {
        let is_over = rest.ends <= now;
        if let Some(channel) = rest.channel.upgrade().filter(|_| is_over) {
            channel.release(rest.tab);
        }
        !is_over
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{
        channel::tests::{wait_for, Place},
        run::tests::{control, page_of, run_steps, worker, Browser, Client, SHOP},
        run::Target,
    };
    use serde_json::{json, Value};

    /// Those that were told to let go by now, in their order.
    fn released(chrome: &mut Browser) -> Vec<Value> {
        // Everything sent before this has come when this has.
        chrome.fake.channel.stop();
        wait_for("the stop", || {
            chrome.heard.extend(chrome.fake.poll());
            chrome.commands().last() == Some(&"stop")
        });
        let all = chrome.heard.iter().filter(|c| c["cmd"] == "release");
        all.map(|c| c["tab"].clone()).collect()
    }
    fn later() -> Instant {
        Instant::now() + AFTER
    }
    fn two(place: &Place) -> (Browser, Client<'static>) {
        let chrome = Browser::new(place, &[(7, SHOP, "Cart"), (8, SHOP, "Other")]);
        (chrome, Client::that_may(SHOP))
    }

    #[test]
    fn a_tab_that_was_only_read_is_let_go() {
        let place = Place::new();
        let (mut chrome, mut client) = two(&place);
        client.look(&mut chrome, 7).unwrap();
        let_go(later() - Duration::from_secs(1));
        assert_eq!(released(&mut chrome), [0; 0], "not at once");
        let_go(later());
        assert_eq!(released(&mut chrome), [7]);
        let_go(later());
        assert_eq!(released(&mut chrome), [7], "once");
    }

    #[test]
    fn two_tabs_are_both_let_go() {
        let place = Place::new();
        let (mut chrome, mut client) = two(&place);
        for tab in [7, 8] {
            client.look(&mut chrome, tab).unwrap();
        }
        let_go(later());
        assert_eq!(released(&mut chrome), [7, 8]);
    }

    #[test]
    fn a_second_long_call_keeps_the_tab() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        Client::that_may(SHOP).look(&mut chrome, 7).unwrap();
        // Time passes with each command and with the question.
        let mut client = Client::new(|_| {
            let_go(later());
            true
        });
        let target = Target::Number(chrome.number(7));
        let result = client.call(&mut chrome, target, None, |_, _| {
            let_go(later());
            false
        });
        result.unwrap();
        assert_eq!(client.user.asked.len(), 1);
        assert_eq!(released(&mut chrome), [0; 0]);
        let_go(later());
        assert_eq!(released(&mut chrome), [7]);
    }

    #[test]
    fn a_last_call_lets_go_at_once() {
        let place = Place::new();
        let (mut chrome, mut client) = two(&place);
        client.look(&mut chrome, 7).unwrap();
        client.is_last = true;
        client.look(&mut chrome, 8).unwrap();
        assert_eq!(released(&mut chrome), [8]);
        // Also when it fails, and only after the page rests.
        client.allowed.sites.clear();
        client.user = Client::new(|_| false).user;
        client.look(&mut chrome, 8).unwrap_err();
        assert_eq!(released(&mut chrome), [8, 8]);
        let place_of = |cmd| chrome.commands().iter().rposition(|c| *c == cmd);
        assert!(place_of("idle") < place_of("release"));
    }

    #[test]
    fn after_an_input_the_last_call_still_catches_new_tabs() {
        let place = Place::new();
        let mut chrome = page_of(&place, vec![control("Button", "Bold")]);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        client.is_last = true;
        let what = json!([{"press": "Bold"}, {"wait_ms": 300}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        let_go(Instant::now() + Duration::from_secs(4));
        assert_eq!(released(&mut chrome), [0; 0]);
        // Counted from the input, not from the end of the call.
        let_go(Instant::now() + Duration::from_millis(4800));
        assert_eq!(released(&mut chrome), [7]);
        // Nothing can come of a call without one.
        run_steps(&mut client, &mut chrome, json!([{"wait_ms": 1}]), |_, _| {
            false
        })
        .unwrap();
        assert_eq!(released(&mut chrome), [7, 7]);
    }

    #[test]
    fn a_tab_that_a_page_has_opened_is_let_go_too() {
        let place = Place::new();
        let mut chrome = Browser::new(&place, &[(7, SHOP, "Cart")]);
        let mut client = Client::that_may(SHOP);
        client.allowed.tabs.insert(chrome.number(7));
        let popup = json!({"event": "popup", "tab": 7, "url": SHOP, "sized": false, "post": false, "page": "L", "extra": false, "late": false});
        let target = Target::Number(chrome.number(7));
        let mut is_told = false;
        let result = client.call(&mut chrome, target, Some(vec![]), |browser, command| {
            if command["cmd"] == "read" && !std::mem::replace(&mut is_told, true) {
                browser.is_told(popup.clone());
            }
            false
        });
        assert!(result.unwrap()["page_said"].is_array());
        let_go(later());
        assert_eq!(released(&mut chrome), [50, 7]);
    }

    #[test]
    fn what_came_between_two_calls_is_told_after_letting_go() {
        let place = Place::new();
        let (mut chrome, mut client) = two(&place);
        client.look(&mut chrome, 7).unwrap();
        let_go(later());
        let dialog = json!({"event": "dialog", "tab": 7, "dialog": 3, "kind": "alert", "text": "Saved", "answered": true, "site": "https://shop.example", "page": "L"});
        chrome.is_told(dialog);
        let said = client.look(&mut chrome, 7).unwrap()["page_said"].to_string();
        assert!(said.contains("Between two calls a page"), "{said}");
    }
}
