//! The question shown to the user. macOS draws it in a separate process, so
//! neither these tools nor the application being controlled can answer it.
use crate::{presence, stop, turkish};
use objc2_foundation::{NSString, NSUserDefaults};
use std::{
    ffi::{c_char, c_void, CString},
    ptr,
    time::{Duration, Instant},
};

type Ref = *const c_void;
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFUserNotificationAlertHeaderKey: Ref;
    static kCFUserNotificationAlertMessageKey: Ref;
    static kCFUserNotificationDefaultButtonTitleKey: Ref;
    static kCFUserNotificationAlternateButtonTitleKey: Ref;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFStringCreateWithCString(alloc: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFDictionaryCreate(
        alloc: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Ref;
    fn CFUserNotificationCreate(
        alloc: Ref,
        timeout: f64,
        flags: usize,
        error: *mut i32,
        dictionary: Ref,
    ) -> Ref;
    fn CFUserNotificationReceiveResponse(n: Ref, timeout: f64, flags: *mut usize) -> i32;
    fn CFUserNotificationCancel(n: Ref) -> i32;
    fn CFRelease(value: Ref);
}
const ALL: &str = "allowAll";
/// The user knows that the setting above is also about the sites in Chrome.
const SITES: &str = "allowAllSites";
const NO_ANSWER: &str = "Nothing was done, as the user has not answered whether “Allow everything” includes the sites in Chrome. The next call asks again.";
fn is_on(key: &str) -> bool {
    NSUserDefaults::standardUserDefaults().boolForKey(&NSString::from_str(key))
}
fn set(key: &str, on: bool) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(on, &NSString::from_str(key));
}

/// True when the user has switched the questions off in the menu. Only the menu
/// can turn this on; there is no tool for it. Stopping turns it off again.
pub fn allow_all() -> bool {
    if crate::server::answers().is_some() {
        return false;
    }
    is_on(ALL)
}
/// The same for the sites in Chrome.
pub fn allow_all_sites() -> bool {
    allow_all() && is_on(SITES)
}
pub fn set_allow_all(on: bool) {
    // Every stop comes here. The tests stop too, and would leave a file of
    // settings behind.
    if on != allow_all() {
        set(ALL, on);
    }
}

/// Before the first call for a site. Before version 1.2 the setting was not about
/// sites, so whoever had switched it on then is asked once. Fails without an answer.
pub fn ask_about_sites(ask: impl FnOnce(&str, &str) -> Option<bool>) -> Result<(), String> {
    let get = |key: &str| match key {
        ALL => allow_all(),
        _ => is_on(key),
    };
    let (header, message) = sites_question(turkish());
    let answer = covers_sites(get, set, || ask(header, message));
    answer.map(|_| ()).ok_or(NO_ANSWER.into())
}
/// A no brings all questions back. Without an answer nothing changes, as nobody may be
/// there, or Esc was meant for something else. Then the next call asks again.
fn covers_sites(
    get: impl Fn(&str) -> bool,
    set: impl Fn(&'static str, bool),
    ask: impl FnOnce() -> Option<bool>,
) -> Option<bool> {
    if !get(ALL) || get(SITES) {
        return Some(get(ALL));
    }
    let is_yes = ask()?;
    set(SITES, true);
    if !is_yes {
        set(ALL, false);
    }
    Some(is_yes)
}
fn sites_question(turkish: bool) -> (&'static str, &'static str) {
    if turkish {
        (
            "“Hepsine izin ver” Chrome’daki siteler için de geçerli olsun mu?",
            "Bu ayar açık. İzin verirsen yapay zekâ Chrome’daki bütün siteleri, Chrome’da gösterilen bütün dosyaları ve senin sekmelerini de sormadan okuyup kullanabilir. İzin vermezsen ayar kapanır ve sorular geri gelir. Yanıt verene kadar sorulur.",
        )
    } else {
        (
            "Should “Allow everything” include the sites in Chrome?",
            "This setting is on. If you allow it, the AI agent can also read and use every site, every file shown in Chrome and your own tabs without asking. If you don’t, the setting is switched off and the questions come back. You are asked until you answer.",
        )
    }
}

/// The menu item. Switching the questions off is itself a question.
pub fn toggle_allow_all() {
    if allow_all() {
        return set_allow_all(false);
    }
    let (header, message, allow, deny) = allow_all_question(turkish());
    // The answer takes a while and the main thread has to stay free for Escape.
    std::thread::spawn(move || {
        if ask(header, message, allow, deny, stop::count(), &|| false) {
            set(SITES, true);
            set_allow_all(true);
        }
    });
}
type Texts = (&'static str, &'static str, &'static str, &'static str);
fn allow_all_question(turkish: bool) -> Texts {
    if turkish {
        (
            "Bundan sonra hiç sorulmasın mı?",
            "Yapay zekâ izinli olan bütün uygulamaları, Chrome’daki bütün siteleri ve Chrome’da gösterilen bütün dosyaları okuyabilir; silme, gönderme ve ödeme düğmelerine de sormadan basabilir. Bütün ekranı kullanmadan önce ve bir siteye anahtar ya da parola içerebilecek gizli bir dosya vermeden önce yine sorulur. Terminal, parola yöneticileri ve Sistem Ayarları yine kapalı kalır. Esc’e iki kez basınca sorular geri gelir.",
            "Sorma",
            "Vazgeç",
        )
    } else {
        (
            "Stop asking from now on?",
            "The AI agent can read every available application, every site in Chrome and every file shown in Chrome, and press delete, send and pay buttons without asking. You are still asked before it uses the whole screen, and before a site gets a hidden file, which may hold keys or passwords. Terminals, password managers and System Settings stay off limits. Pressing Esc twice brings the questions back.",
            "Stop Asking",
            "Cancel",
        )
    }
}

const ALTERNATE: usize = 1;
const WAIT: Duration = Duration::from_secs(45);
/// A yes that comes sooner was meant for the question before, or for a window.
const SOON: Duration = Duration::from_millis(700);
/// For something to read and do, not a question.
const READING: Duration = Duration::from_secs(30 * 60);

/// Shows a text until the user closes it or `is_over`. True if they chose the `other`
/// button.
pub fn explain(
    header: &str,
    message: &str,
    ok: &str,
    other: Option<&str>,
    is_over: &dyn Fn() -> bool,
) -> bool {
    let (other, ticket) = (other.unwrap_or_default(), stop::count());
    // The window an agent works in stays with it, as this text lies beside that.
    if crate::lock::screen().is_some() {
        crate::lock::release_for_question();
    }
    let limits = (READING, Duration::ZERO);
    show(header, message, other, ok, ticket, is_over, limits) == Some(true)
}

/// Blocks until the user answers, 45 seconds pass, the user stops everything or
/// `is_over` says that there is nothing left to ask about.
/// A yes that comes at once does not count, and the question is shown again.
/// Return presses the default button, which refuses. macOS ignores Escape in
/// this dialog, so it is watched here: one press refuses and closes it.
pub fn ask(
    header: &str,
    message: &str,
    allow: &str,
    deny: &str,
    ticket: u64,
    is_over: &dyn Fn() -> bool,
) -> bool {
    answer(header, message, allow, deny, ticket, is_over) == Some(true)
}

/// The same for a question with two good answers: `None` when there was none.
pub fn answer(
    header: &str,
    message: &str,
    allow: &str,
    deny: &str,
    ticket: u64,
    is_over: &dyn Fn() -> bool,
) -> Option<bool> {
    // Nobody could click the answer.
    crate::lock::release_for_question();
    show(header, message, allow, deny, ticket, is_over, (WAIT, SOON))
}

/// Asks `once` again while its yes comes too `soon`, for `wait` in total. `once` gets the
/// time that is left, and returns the answer and how long it was open until then.
fn insist(
    wait: Duration,
    soon: Duration,
    passed: impl Fn() -> Duration,
    is_over: impl Fn() -> bool,
    mut once: impl FnMut(Duration) -> Option<(bool, Duration)>,
) -> Option<bool> {
    loop {
        // Without a time limit macOS would leave it open.
        let left = wait.checked_sub(passed()).filter(|left| !left.is_zero())?;
        let (is_yes, after) = once(left)?;
        if !is_yes || after >= soon {
            return Some(is_yes);
        }
        if is_over() {
            return None;
        }
    }
}

/// An empty `allow` leaves that button out. The limits are `wait` and `soon` of `insist`.
fn show(
    header: &str,
    message: &str,
    allow: &str,
    deny: &str,
    ticket: u64,
    is_over: &dyn Fn() -> bool,
    (wait, soon): (Duration, Duration),
) -> Option<bool> {
    let escapes = stop::escapes();
    let mut before = presence::Before::now();
    // The application may be showing a question of its own at the same time.
    let header = &format!("Cursorious: {header}");
    let texts = [header, message, deny, allow];
    unsafe {
        let keys = [
            kCFUserNotificationAlertHeaderKey,
            kCFUserNotificationAlertMessageKey,
            kCFUserNotificationDefaultButtonTitleKey,
            kCFUserNotificationAlternateButtonTitleKey,
        ];
        let mut values = [ptr::null(); 4];
        for (slot, text) in values.iter_mut().zip(texts) {
            let text = CString::new(text.replace('\0', "")).unwrap_or_default();
            *slot = CFStringCreateWithCString(ptr::null(), text.as_ptr(), 0x0800_0100);
        }
        if values.iter().any(|v| v.is_null()) {
            return None;
        }
        let dictionary = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            if allow.is_empty() { 3 } else { 4 },
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        for value in values {
            CFRelease(value);
        }
        let is_stopped = || stop::escapes() != escapes || stop::count() != ticket;
        let is_done = || is_stopped() || is_over();
        let once = |left: Duration| {
            let (is_yes, after) = open(dictionary, left, &mut before, &is_done)?;
            // The key press is reported separately and may arrive a little later. Also a
            // click that does not count was none in a tab.
            std::thread::sleep(Duration::from_millis(150));
            before.take_back();
            Some((is_yes, after))
        };
        let start = Instant::now();
        let answer = insist(wait, soon, || start.elapsed(), is_done, once);
        if !dictionary.is_null() {
            CFRelease(dictionary);
        }
        answer.filter(|_| !is_stopped())
    }
}

/// Shows the question once. Returns the answer and how long after the question it came.
unsafe fn open(
    dictionary: Ref,
    wait: Duration,
    before: &mut presence::Before,
    is_over: &dyn Fn() -> bool,
) -> Option<(bool, Duration)> {
    unsafe {
        let mut error = 0;
        // 1: caution icon.
        let dialog =
            CFUserNotificationCreate(ptr::null(), wait.as_secs_f64(), 1, &mut error, dictionary);
        if dialog.is_null() || error != 0 {
            return None;
        }
        let made = Instant::now();
        let mut answer = None;
        loop {
            stop::keep_awake();
            before.follow();
            let mut flags = 0;
            if CFUserNotificationReceiveResponse(dialog, 0.1, &mut flags) == 0 {
                answer = match flags & 3 {
                    ALTERNATE => Some((true, made.elapsed())),
                    0 => Some((false, made.elapsed())),
                    _ => None,
                };
                break;
            }
            if is_over() || made.elapsed() > wait {
                CFUserNotificationCancel(dialog);
                break;
            }
        }
        CFRelease(dialog);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashSet,
    };

    /// The settings that are on, without those of this Mac.
    struct Kept(RefCell<HashSet<&'static str>>);
    impl Kept {
        fn sites(&self, ask: impl FnOnce() -> Option<bool>) -> Option<bool> {
            let get = |key: &str| self.0.borrow().contains(key);
            let set = |key: &'static str, on: bool| {
                match on {
                    true => self.0.borrow_mut().insert(key),
                    false => self.0.borrow_mut().remove(key),
                };
            };
            covers_sites(get, set, ask)
        }
    }

    #[test]
    fn allow_all_is_asked_again_once_for_sites() {
        let never = || panic!("asked");
        let kept = Kept(RefCell::new(HashSet::new()));
        assert_eq!(kept.sites(never), Some(false), "the setting is off");
        assert!(kept.0.borrow().is_empty());

        kept.0.borrow_mut().insert("allowAll");
        assert_eq!(kept.sites(|| Some(true)), Some(true));
        assert_eq!(
            *kept.0.borrow(),
            HashSet::from(["allowAll", "allowAllSites"])
        );
        assert_eq!(kept.sites(never), Some(true), "only once");

        let kept = Kept(RefCell::new(HashSet::from(["allowAll"])));
        // Nobody has answered, or Esc was pressed for something else.
        assert_eq!(kept.sites(|| None), None);
        assert_eq!(*kept.0.borrow(), HashSet::from(["allowAll"]));
        assert_eq!(kept.sites(|| Some(false)), Some(false));
        assert_eq!(*kept.0.borrow(), HashSet::from(["allowAllSites"]));
        assert_eq!(kept.sites(never), Some(false));
        // Switching it on again says that it is about sites too.
        for turkish in [true, false] {
            assert!(allow_all_question(turkish).1.contains("Chrome"));
            let screen = [
                "still asked before it uses the whole screen, and before a site gets a hidden file",
                "Bütün ekranı kullanmadan önce ve bir siteye anahtar ya da parola içerebilecek gizli bir dosya vermeden önce yine sorulur",
            ][usize::from(turkish)];
            assert!(allow_all_question(turkish).1.contains(screen));
            let question = sites_question(turkish).1;
            assert!(question.contains("Chrome"));
            let until = ["until you answer", "Yanıt verene kadar"][usize::from(turkish)];
            assert!(
                question.contains(until),
                "without an answer it is asked again"
            );
        }
    }

    /// Answers one question with each of `clicks`: a yes or no, and how many
    /// milliseconds after it was made. Returns also how long each could stay open.
    fn clicked(
        soon: Duration,
        over_after: usize,
        clicks: &[(bool, u64)],
    ) -> (Option<bool>, Vec<u64>) {
        let (passed, left) = (Cell::new(Duration::ZERO), RefCell::new(Vec::new()));
        let answer = insist(
            WAIT,
            soon,
            || passed.get(),
            || left.borrow().len() >= over_after,
            |wait| {
                let click = clicks.get(left.borrow().len());
                left.borrow_mut().push(wait.as_millis() as u64);
                let (is_yes, after) = *click?;
                let after = Duration::from_millis(after);
                if after > wait {
                    return None;
                }
                passed.set(passed.get() + after);
                Some((is_yes, after))
            },
        );
        (answer, left.into_inner())
    }

    #[test]
    fn a_yes_that_comes_too_soon_is_asked_again() {
        let never = usize::MAX;
        let (yes, no) = (Some(true), Some(false));
        for (clicks, answer, left) in [
            // The second click of a double click, or two of them, and then an answer.
            (&[(true, 200), (true, 700)][..], yes, &[45_000, 44_800][..]),
            (
                &[(true, 699), (true, 0), (false, 900)],
                no,
                &[45_000, 44_301, 44_301],
            ),
            // The others count at once.
            (&[(true, 700)], yes, &[45_000]),
            (&[(false, 0)], no, &[45_000]),
            (&[(true, 100), (false, 100)], no, &[45_000, 44_900]),
            // Nobody answers the second time.
            (&[(true, 100)], None, &[45_000, 44_900]),
        ] {
            assert_eq!(clicked(SOON, never, clicks), (answer, left.to_vec()));
        }
        // Whoever only clicks fast does not keep it open longer than one question.
        let (answer, left) = clicked(SOON, never, &[(true, 600); 100]);
        assert_eq!((answer, left.len()), (None, 75));
        // A stop, Esc or the end of what it is about: it does not come back.
        let clicks = [(true, 100), (true, 900)];
        assert_eq!(clicked(SOON, 1, &clicks), (None, vec![45_000]));
        // Something to read is closed by any click.
        assert_eq!(clicked(Duration::ZERO, never, &clicks), (yes, vec![45_000]));
    }
}
