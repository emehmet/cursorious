//! The user in the very tab the agent works in. They come first: the agent waits
//! until they have stopped clicking and typing there, but not without end.
use super::*;
use crate::presence;

/// They have finished when nothing has come from them for so long.
const QUIET: Duration = or_in_tests(2000, 200);
/// All waits of a call together.
const LONGEST: Duration = or_in_tests(10_000, 700);
/// They may go elsewhere meanwhile.
const LOOK: Duration = or_in_tests(100, 10);
const AT_WORK: &str = "The user is working in this tab.";

#[cfg(not(test))]
use direct::in_front;
#[cfg(test)]
fn in_front(pid: i32) -> bool {
    tests::FRONT.load(std::sync::atomic::Ordering::SeqCst) == pid
}

impl Run<'_> {
    /// Before every input. Says whether it had to wait, as what was looked at before
    /// may be another one then.
    pub(super) fn give_way(&mut self) -> Result<bool, String> {
        let mut has_waited = false;
        loop {
            let quiet = presence::quiet_for();
            let is_beside = || {
                let channel = &self.tab.channel;
                channel.is_shown(self.tab.chrome_tab) && in_front(channel.pid())
            };
            if quiet >= QUIET || !is_beside() {
                return Ok(has_waited);
            }
            if self.waited >= LONGEST {
                return Err(AT_WORK.into());
            }
            has_waited = true;
            let (started, away) = (Instant::now(), self.away);
            self.listen((QUIET - quiet).min(LOOK))?;
            // A question to them meanwhile is no work of theirs, and was counted already.
            let asked = self.away - away;
            let waited = started.elapsed().saturating_sub(asked);
            self.waited += waited;
            self.away += waited;
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::chrome::{
        channel::tests::Place,
        run::tests::{control, page_of, run_steps, worker, Browser},
    };
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};

    /// The process of the application in front.
    pub static FRONT: AtomicI32 = AtomicI32::new(0);

    /// The user looks at the tab 7. Afterwards nobody is there again.
    struct Looks;
    impl Looks {
        fn at(chrome: &mut Browser) -> Self {
            chrome.fake.shows(7, 1);
            FRONT.store(chrome.fake.channel.pid(), SeqCst);
            Self
        }
    }
    impl Drop for Looks {
        fn drop(&mut self) {
            FRONT.store(0, SeqCst);
        }
    }
    /// Meanwhile they type without a pause, once `types` says so.
    fn typing<T>(types: &AtomicBool, work: impl FnOnce() -> T) -> T {
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.store(true, SeqCst);
            }
        }
        let is_over = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !is_over.load(SeqCst) {
                    if types.load(SeqCst) {
                        presence::seen(false);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            let _over = Over(&is_over);
            work()
        })
    }
    fn note(place: &Place) -> Browser {
        let controls = ["Message", "Other"].map(|name| control("TextArea", name));
        page_of(place, controls.into())
    }
    fn long() -> Value {
        json!([{"type": "x".repeat(300)}])
    }

    #[test]
    fn the_agent_waits_for_the_user() {
        let place = Place::new();
        let mut chrome = note(&place);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let looks = Looks::at(&mut chrome);
        let mut paused = Vec::new();
        presence::seen(false);
        for what in [
            json!([{"press": "Message"}]),
            json!([{"scroll": [1, 1, 1]}]),
            long(),
        ] {
            run_steps(&mut client, &mut chrome, what, |_, command| {
                let cmd = command["cmd"].as_str().unwrap();
                if ["press", "scroll", "insert"].contains(&cmd) {
                    // The input goes out only in a pause of theirs.
                    paused.push(presence::quiet_for());
                    presence::seen(false);
                }
                false
            })
            .unwrap();
        }
        assert_eq!(paused.len(), 4);
        assert!(paused.iter().all(|quiet| *quiet >= QUIET), "{paused:?}");

        // They begin after the first part and do not stop.
        std::thread::sleep(QUIET);
        let types = AtomicBool::new(false);
        let error = typing(&types, || {
            run_steps(&mut client, &mut chrome, long(), |_, command| {
                if command["cmd"] == "insert" {
                    presence::seen(false);
                    types.store(true, SeqCst);
                }
                false
            })
            .unwrap_err()
        });
        let says = "The user is working in this tab. 200 of 300 characters were typed before.";
        assert!(error.contains(says), "{error}");
        assert!(error.contains("The page now: "), "reading goes on");

        // In another tab, or in another application, they are in nobody's way.
        let press = || json!([{"press": "Message"}]);
        typing(&types, || {
            run_steps(&mut client, &mut chrome, press(), |_, _| false)
        })
        .unwrap_err();
        chrome.fake.shows(1, 7);
        typing(&types, || {
            run_steps(&mut client, &mut chrome, press(), |_, _| false)
        })
        .unwrap();
        chrome.fake.shows(7, 1);
        drop(looks);
        typing(&types, || {
            run_steps(&mut client, &mut chrome, press(), |_, _| false)
        })
        .unwrap();
    }

    #[test]
    fn focus_that_moved_during_the_wait_ends_typing() {
        let place = Place::new();
        let mut chrome = note(&place);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let _looks = Looks::at(&mut chrome);
        let error = run_steps(&mut client, &mut chrome, long(), |browser, command| {
            let is_part = command["cmd"] == "insert";
            if is_part {
                browser.answer(command);
                // The user clicks into the other field.
                presence::seen(true);
                browser.focus = 1;
            }
            is_part
        })
        .unwrap_err();
        assert!(error.contains("The keyboard is elsewhere now"), "{error}");
        assert!(error.contains("200 of 300 characters"), "{error}");
        assert_eq!(chrome.acts().len(), 1);
    }

    #[test]
    fn a_stop_ends_the_wait_at_once() {
        let place = Place::new();
        let mut chrome = note(&place);
        let mut client = worker(|question| panic!("{question}"), &chrome);
        let _looks = Looks::at(&mut chrome);
        let types = AtomicBool::new(true);
        presence::seen(false);
        let error = typing(&types, || {
            let stopping = std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                stop::stop();
            });
            let what = json!([{"press": "Message"}]);
            let result = run_steps(&mut client, &mut chrome, what, |_, _| false);
            stopping.join().unwrap();
            result.unwrap_err()
        });
        assert_eq!(error, "Stopped by the user.");
        assert!(chrome.acts().is_empty());
    }

    #[test]
    fn the_click_on_allow_is_no_work_in_the_tab() {
        let place = Place::new();
        let mut delete = control("Button", "Delete");
        delete["text"] = json!("Delete");
        let mut chrome = page_of(&place, vec![delete]);
        // As the dialog does it.
        let says = |_: &str| {
            let before = presence::Before::now();
            presence::seen(true);
            before.take_back();
            true
        };
        let mut client = worker(says, &chrome);
        let _looks = Looks::at(&mut chrome);
        let what = json!(vec![json!({"press": "Delete"}); 7]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        assert_eq!((client.user.asked.len(), chrome.acts().len()), (7, 7));
    }

    #[test]
    fn a_question_is_no_work_in_the_tab() {
        let place = Place::new();
        let mut delete = control("Button", "Delete");
        delete["text"] = json!("Delete");
        let mut chrome = page_of(&place, vec![control("TextArea", "Message"), delete]);
        // They think for longer than the agent would wait, and click on "Allow".
        let says = |_: &str| {
            std::thread::sleep(LONGEST + Duration::from_millis(100));
            presence::seen(true);
            true
        };
        let mut client = worker(says, &chrome);
        let _looks = Looks::at(&mut chrome);
        let what = json!([{"press": "Delete"}]);
        run_steps(&mut client, &mut chrome, what, |_, _| false).unwrap();
        // The page asks something while the agent waits for the user.
        let what = json!([{"type": "x".repeat(300)}]);
        run_steps(&mut client, &mut chrome, what, |browser, command| {
            if command["cmd"] == "insert" && command["text"].as_str().unwrap().len() == 200 {
                presence::seen(false);
                browser.answer(command);
                browser.is_told(json!({"event": "dialog", "tab": 7, "dialog": 3, "kind": "confirm", "text": "Sure?", "answered": false, "site": "https://shop.example", "page": "L"}));
                return true;
            }
            false
        })
        .unwrap();
        assert_eq!(client.user.asked.len(), 2);
        assert_eq!(chrome.acts().len(), 3);
    }
}
