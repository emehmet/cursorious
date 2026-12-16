//! The question shown to the user. macOS draws it in a separate process, so
//! neither these tools nor the application being controlled can answer it.
use crate::stop;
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
const ALTERNATE: usize = 1;
const WAIT: Duration = Duration::from_secs(45);

/// Blocks until the user answers, 45 seconds pass or the user stops everything.
/// Return presses the default button, which refuses. macOS ignores Escape in
/// this dialog, so it is watched here: one press refuses and closes it.
pub fn ask(header: &str, message: &str, allow: &str, deny: &str, ticket: u64) -> bool {
    let escapes = stop::escapes();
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
            return false;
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
            return false;
        }
        let until = Instant::now() + WAIT;
        let mut allowed = false;
        loop {
            stop::keep_awake();
            let mut flags = 0;
            if CFUserNotificationReceiveResponse(dialog, 0.1, &mut flags) == 0 {
                allowed = flags & 3 == ALTERNATE;
                break;
            }
            if stop::escapes() != escapes || stop::count() != ticket || Instant::now() > until {
                CFUserNotificationCancel(dialog);
                break;
            }
        }
        CFRelease(dialog);
        if allowed {
            // The key press is reported separately and may arrive a little later.
            std::thread::sleep(Duration::from_millis(150));
        }
        allowed && stop::count() == ticket && stop::escapes() == escapes
    }
}
