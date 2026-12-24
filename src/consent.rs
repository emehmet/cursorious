//! The question shown to the user. macOS draws it in a separate process, so
//! neither these tools nor the application being controlled can answer it.
use crate::{presence, stop, turkish};
use objc2_foundation::{ns_string, NSUserDefaults};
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
/// True when the user has switched the questions off in the menu. Only the menu
/// can turn this on; there is no tool for it. Stopping turns it off again.
pub fn allow_all() -> bool {
    if crate::server::answers().is_some() {
        return false;
    }
    NSUserDefaults::standardUserDefaults().boolForKey(ns_string!("allowAll"))
}
pub fn set_allow_all(on: bool) {
    // Every stop comes here. The tests stop too, and would leave a file of
    // settings behind.
    if on != allow_all() {
        NSUserDefaults::standardUserDefaults().setBool_forKey(on, ns_string!("allowAll"));
    }
}

/// The menu item. Switching the questions off is itself a question.
pub fn toggle_allow_all() {
    if allow_all() {
        return set_allow_all(false);
    }
    let (header, message, allow, deny) = if turkish() {
        (
            "Bundan sonra hiç sorulmasın mı?",
            "Yapay zekâ izinli olan bütün uygulamaları okuyabilir; silme, gönderme ve ödeme düğmelerine de sormadan basabilir. Terminal, parola yöneticileri ve Sistem Ayarları yine kapalı kalır. Esc’e iki kez basınca sorular geri gelir.",
            "Sorma",
            "Vazgeç",
        )
    } else {
        (
            "Stop asking from now on?",
            "The AI agent can read every available application and press delete, send and pay buttons without asking. Terminals, password managers and System Settings stay off limits. Pressing Esc twice brings the questions back.",
            "Stop Asking",
            "Cancel",
        )
    };
    // The answer takes a while and the main thread has to stay free for Escape.
    std::thread::spawn(move || {
        if ask(header, message, allow, deny, stop::count(), &|| false) {
            set_allow_all(true);
        }
    });
}

const ALTERNATE: usize = 1;
const WAIT: Duration = Duration::from_secs(45);

/// Blocks until the user answers, 45 seconds pass, the user stops everything or
/// `is_over` says that there is nothing left to ask about.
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
    let escapes = stop::escapes();
    let switch = presence::last_switch();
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
            4,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let mut error = 0;
        // 1: caution icon.
        let dialog =
            CFUserNotificationCreate(ptr::null(), WAIT.as_secs_f64(), 1, &mut error, dictionary);
        for value in values {
            CFRelease(value);
        }
        if !dictionary.is_null() {
            CFRelease(dictionary);
        }
        if dialog.is_null() || error != 0 {
            return None;
        }
        let until = Instant::now() + WAIT;
        let mut answer = None;
        loop {
            stop::keep_awake();
            let mut flags = 0;
            if CFUserNotificationReceiveResponse(dialog, 0.1, &mut flags) == 0 {
                answer = match flags & 3 {
                    ALTERNATE => Some(true),
                    0 => Some(false),
                    _ => None,
                };
                break;
            }
            let is_stopped = stop::escapes() != escapes || stop::count() != ticket;
            if is_stopped || is_over() || Instant::now() > until {
                CFUserNotificationCancel(dialog);
                break;
            }
        }
        CFRelease(dialog);
        if answer.is_some() {
            // The key press is reported separately and may arrive a little later.
            std::thread::sleep(Duration::from_millis(150));
            presence::take_back(switch);
        }
        answer.filter(|_| stop::count() == ticket && stop::escapes() == escapes)
    }
}
