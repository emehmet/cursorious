//! macOS Accessibility: reading a window and pressing its controls without
//! moving the pointer. Derived from OpenDive.
use objc2_core_foundation::CGRect;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::{c_char, c_void, CStr, CString},
    ptr,
    time::{Duration, Instant},
};

type Ref = *const c_void;
const OK: i32 = 0;
const UTF8: u32 = 0x0800_0100;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Pair(f64, f64);

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    static kAXTrustedCheckOptionPrompt: Ref;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, attribute: Ref, value: Ref) -> i32;
    fn AXUIElementPerformAction(element: Ref, action: Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementCopyElementAtPosition(app: Ref, x: f32, y: f32, element: *mut Ref) -> i32;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn _AXUIElementGetWindow(element: Ref, id: *mut u32) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> Ref;
    fn CGSessionCopyCurrentDictionary() -> Ref;
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    fn CGRectMakeWithDictionaryRepresentation(dictionary: Ref, out: *mut [f64; 4]) -> u8;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut c_void) -> u8;
    fn AXValueCreate(kind: u32, value: *const c_void) -> Ref;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
}

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: Ref;
    static kCFBooleanFalse: Ref;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        alloc: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Ref;
    fn CFStringCreateWithCString(alloc: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFStringGetCString(text: Ref, out: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFStringGetLength(text: Ref) -> isize;
    fn CFStringGetTypeID() -> usize;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFArrayGetTypeID() -> usize;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFBooleanGetValue(value: Ref) -> u8;
    fn CFURLGetTypeID() -> usize;
    fn CFURLGetString(url: Ref) -> Ref;
    fn CFBooleanGetTypeID() -> usize;
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFEqual(a: Ref, b: Ref) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: Ref, kind: isize, out: *mut c_void) -> u8;
    fn CFRetain(value: Ref) -> Ref;
    fn CFRelease(value: Ref);
}

/// An owned Core Foundation reference, never null.
struct Cf(Ref);
impl Cf {
    fn owned(value: Ref) -> Option<Self> {
        (!value.is_null()).then_some(Self(value))
    }
    /// A second reference to the same thing.
    fn again(&self) -> Self {
        Self(unsafe { CFRetain(self.0) })
    }
    fn text(s: &str) -> Option<Self> {
        let s = CString::new(s).ok()?;
        Self::owned(unsafe { CFStringCreateWithCString(ptr::null(), s.as_ptr(), UTF8) })
    }
    fn get(&self, attribute: &str) -> Option<Cf> {
        let key = Cf::text(attribute)?;
        let mut out = ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(self.0, key.0, &mut out) };
        if err == OK {
            Cf::owned(out)
        } else {
            None
        }
    }
    fn is(&self, kind: usize) -> bool {
        unsafe { CFGetTypeID(self.0) == kind }
    }
    fn string(&self, attribute: &str) -> Option<String> {
        self.get(attribute)?.to_text()
    }
    /// What a text or an address holds.
    fn to_text(&self) -> Option<String> {
        let value = self;
        unsafe {
            if value.is(CFURLGetTypeID()) {
                return Cf::owned(CFRetain(CFURLGetString(value.0)))?.to_text();
            }
            if !value.is(CFStringGetTypeID()) {
                return None;
            }
            // Up to four bytes per UTF-16 unit. Very long text is skipped.
            let length = CFStringGetLength(value.0);
            if length > 20_000 {
                return None;
            }
            let mut buf = vec![0u8; length as usize * 4 + 1];
            (CFStringGetCString(value.0, buf.as_mut_ptr().cast(), buf.len() as isize, UTF8) != 0)
                .then(|| {
                    CStr::from_ptr(buf.as_ptr().cast())
                        .to_string_lossy()
                        .into_owned()
                })
        }
    }
    fn filled(&self, attribute: &str) -> Option<String> {
        self.string(attribute).filter(|s| !s.trim().is_empty())
    }
    fn flag(&self, attribute: &str) -> Option<bool> {
        let value = self.get(attribute)?;
        unsafe {
            value
                .is(CFBooleanGetTypeID())
                .then(|| CFBooleanGetValue(value.0) != 0)
        }
    }
    /// What a field or switch currently holds.
    fn value(&self, role: &str) -> Option<String> {
        if matches!(role, "CheckBox" | "RadioButton") {
            let value = self.get("AXValue")?;
            let mut n = 0i64;
            let on = unsafe {
                if value.is(CFBooleanGetTypeID()) {
                    CFBooleanGetValue(value.0) != 0
                } else if value.is(CFNumberGetTypeID()) {
                    // 4: a signed 64-bit integer.
                    CFNumberGetValue(value.0, 4, (&mut n as *mut i64).cast()) != 0 && n != 0
                } else {
                    return None;
                }
            };
            return Some(if on { "on" } else { "off" }.into());
        }
        matches!(role, "TextField" | "TextArea" | "ComboBox" | "PopUpButton")
            .then(|| self.string("AXValue"))
            .flatten()
            .map(|v| visible(&v))
    }
    fn rect(&self) -> Option<Rect> {
        let read = |attribute, kind| {
            let value = self.get(attribute)?;
            let mut pair = Pair::default();
            unsafe {
                (value.is(AXValueGetTypeID())
                    && AXValueGetValue(value.0, kind, (&mut pair as *mut Pair).cast()) != 0)
                    .then_some(pair)
            }
        };
        let (Pair(x, y), Pair(w, h)) = (read("AXPosition", 1)?, read("AXSize", 2)?);
        (w > 1.0 && h > 1.0).then_some(Rect { x, y, w, h })
    }
    fn move_to(&self, x: f64, y: f64) -> bool {
        let at = Pair(x, y);
        let at = Cf::owned(unsafe { AXValueCreate(1, (&at as *const Pair).cast()) });
        let (Some(key), Some(at)) = (Cf::text("AXPosition"), at) else {
            return false;
        };
        unsafe { AXUIElementSetAttributeValue(self.0, key.0, at.0) == OK }
    }
    fn reveal(&self) -> bool {
        Cf::text("AXScrollToVisible")
            .is_some_and(|a| unsafe { AXUIElementPerformAction(self.0, a.0) } == OK)
    }
    /// Whether something around it ends before its center, as a list does when
    /// it has been scrolled. Pages report a position all the same.
    fn is_clipped(&self) -> bool {
        let Some((x, y)) = self.rect().map(|r| r.center()) else {
            return false;
        };
        let mut around = self.get("AXParent");
        for _ in 0..16 {
            let Some(node) = around else { break };
            if let Some(r) = node.rect() {
                if x < r.x || y < r.y || x > r.x + r.w || y > r.y + r.h {
                    return true;
                }
            }
            around = node.get("AXParent");
        }
        false
    }
    fn children(&self) -> Vec<Cf> {
        self.elements("AXChildren")
    }
    fn elements(&self, attribute: &str) -> Vec<Cf> {
        let Some(list) = self.get(attribute) else {
            return vec![];
        };
        unsafe {
            if !list.is(CFArrayGetTypeID()) {
                return vec![];
            }
            (0..CFArrayGetCount(list.0).min(4000))
                .filter_map(|i| {
                    let child = CFArrayGetValueAtIndex(list.0, i);
                    (!child.is_null() && CFGetTypeID(child) == AXUIElementGetTypeID())
                        .then(|| Cf(CFRetain(child)))
                })
                .collect()
        }
    }
    /// The window server's number of the window this belongs to.
    fn window(&self) -> Option<u32> {
        let mut id = 0;
        (unsafe { _AXUIElementGetWindow(self.0, &mut id) } == OK && id != 0).then_some(id)
    }
    fn set(&self, attribute: &str, on: bool) -> bool {
        let value = unsafe {
            if on {
                kCFBooleanTrue
            } else {
                kCFBooleanFalse
            }
        };
        Cf::text(attribute).is_some_and(|key| {
            let code = unsafe { AXUIElementSetAttributeValue(self.0, key.0, value) };
            code == OK
        })
    }
    fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        (unsafe { AXUIElementGetPid(self.0, &mut pid) } == OK && pid > 0).then_some(pid)
    }
    fn name(&self) -> String {
        ["AXTitle", "AXDescription", "AXPlaceholderValue"]
            .iter()
            .find_map(|a| self.filled(a))
            .unwrap_or_default()
            .trim()
            .to_string()
    }
}
impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

/// Screen position and size in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Rect {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

pub fn is_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// macOS lists an application under Accessibility only after it has asked.
pub fn ask_for_permission() -> bool {
    unsafe {
        let options = CFDictionaryCreate(
            ptr::null(),
            &kAXTrustedCheckOptionPrompt,
            &kCFBooleanTrue,
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let options = Cf::owned(options);
        AXIsProcessTrustedWithOptions(options.as_ref().map_or(ptr::null(), |o| o.0)) != 0
    }
}

fn own(pid: i32) -> bool {
    u32::try_from(pid) == Ok(std::process::id())
}

/// Never our own process: AppKit may only be queried on the main thread.
fn application(pid: i32) -> Option<Cf> {
    if own(pid) {
        return None;
    }
    let app = Cf::owned(unsafe { AXUIElementCreateApplication(pid) })?;
    unsafe { AXUIElementSetMessagingTimeout(app.0, 1.5) };
    Some(app)
}

pub fn has_focus(pid: i32) -> bool {
    let system = Cf::owned(unsafe { AXUIElementCreateSystemWide() });
    system
        .and_then(|s| s.get("AXFocusedApplication")?.pid())
        .is_some_and(|front| front == pid)
}

fn activate(pid: i32) -> bool {
    let (Some(app), Some(key)) = (application(pid), Cf::text("AXFrontmost")) else {
        return false;
    };
    unsafe { AXUIElementSetAttributeValue(app.0, key.0, kCFBooleanTrue) == OK }
}

/// Asks for the front and gives the window a moment to come out.
pub fn come_forward(pid: i32) {
    if has_focus(pid) || !activate(pid) {
        return;
    }
    let until = Instant::now() + Duration::from_millis(400);
    while Instant::now() < until && !has_focus(pid) {
        if window_number(pid).is_some() && !is_covered(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Activation is asynchronous, so this waits until the application has focus.
pub fn bring_to_front(pid: i32) -> bool {
    if has_focus(pid) {
        return true;
    }
    if !activate(pid) {
        return false;
    }
    let until = Instant::now() + Duration::from_millis(700);
    while Instant::now() < until {
        if has_focus(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Focus {
    Other,
    Text,
    /// A password field.
    Secret,
}

/// What would receive typed text.
pub fn focus_in(pid: i32) -> Focus {
    let Some(element) = application(pid).and_then(|a| a.get("AXFocusedUIElement")) else {
        return Focus::Other;
    };
    let role = element.string("AXRole").unwrap_or_default();
    let subrole = element.string("AXSubrole").unwrap_or_default();
    match (role.as_str(), subrole.as_str()) {
        ("AXSecureTextField", _) | (_, "AXSecureTextField") => Focus::Secret,
        (_, "AXSearchField") => Focus::Other,
        ("AXTextField" | "AXTextArea" | "AXComboBox", _) => Focus::Text,
        _ => Focus::Other,
    }
}

/// The address of the cell that has the keyboard, if it is one.
pub fn focused_cell(pid: i32) -> Option<String> {
    let element = application(pid)?.get("AXFocusedUIElement")?;
    let name = element.filled("AXTitle")?;
    let table = element.get("AXParent")?.string("AXRole")? == "AXTable";
    (table && cell_address(&name).is_some()).then_some(name)
}

/// The text of the field that has the keyboard. `None` for anything else, a cell
/// of a spreadsheet too.
pub fn focused_text(pid: i32) -> Option<String> {
    let element = application(pid)?.get("AXFocusedUIElement")?;
    let role = element.string("AXRole")?;
    let is_text = matches!(role.as_str(), "AXTextArea" | "AXTextField" | "AXComboBox");
    (is_text && focused_cell(pid).is_none())
        .then(|| element.string("AXValue"))
        .flatten()
}

/// The number of the window an element is in. What a web page holds does not
/// know it, only what is around the page.
fn window_around(element: &Cf) -> Option<u32> {
    let mut node = element.again();
    // Pages nest deeply.
    for _ in 0..100 {
        if let Some(number) = node.window() {
            return Some(number);
        }
        node = node.get("AXParent")?;
    }
    None
}

/// What one application has at a screen point, even if another window covers it.
/// `None` when that is another window than the chosen one.
pub fn inside(pid: i32, x: f64, y: f64) -> Option<Control> {
    let app = application(pid)?;
    let mut out = ptr::null();
    let err = unsafe { AXUIElementCopyElementAtPosition(app.0, x as f32, y as f32, &mut out) };
    let element = (err == OK).then(|| Cf::owned(out)).flatten()?;
    if with_choice(Some(pid), |_| ()).is_some() && window_around(&element) != window_number(pid) {
        return None;
    }
    let role = role_name(&element.string("AXRole")?).unwrap_or("Other");
    Some(Control {
        role,
        name: element.name(),
        enabled: element.flag("AXEnabled").unwrap_or(true),
        value: None,
        tool: false,
        element,
    })
}

/// Owner and name of what is visible at a screen point. A dialog or another
/// window may cover the application there.
pub fn at(x: f64, y: f64) -> Option<(i32, String)> {
    let system = Cf::owned(unsafe { AXUIElementCreateSystemWide() })?;
    let mut out = ptr::null();
    let err = unsafe { AXUIElementCopyElementAtPosition(system.0, x as f32, y as f32, &mut out) };
    let element = (err == OK).then(|| Cf::owned(out)).flatten()?;
    let pid = element.pid()?;
    let name = if own(pid) {
        String::new()
    } else {
        element.name()
    };
    Some((pid, name))
}

/// One control. The element stays live, so its position is read again right
/// before it is used.
pub struct Control {
    element: Cf,
    pub role: &'static str,
    pub name: String,
    pub enabled: bool,
    pub value: Option<String>,
    /// Part of a toolbar.
    pub tool: bool,
}

#[derive(Debug, PartialEq)]
pub enum Press {
    Done,
    /// There is no press action, so the control needs a real click.
    Unsupported,
    /// No answer. The application may or may not have reacted.
    Unclear(i32),
}

impl Control {
    pub fn press(&self) -> Press {
        let Some(action) = Cf::text("AXPress") else {
            return Press::Unsupported;
        };
        match unsafe { AXUIElementPerformAction(self.element.0, action.0) } {
            OK => Press::Done,
            -25205 | -25206 | -25208 => Press::Unsupported,
            code => Press::Unclear(code),
        }
    }
    pub fn rect(&self) -> Option<Rect> {
        self.element.rect()
    }
    pub fn read_value(&self) -> Option<String> {
        self.element.value(self.role)
    }
    /// Changes the text without any key press.
    pub fn set_value(&self, text: &str) {
        if let (Some(key), Some(text)) = (Cf::text("AXValue"), Cf::text(text)) {
            unsafe { AXUIElementSetAttributeValue(self.element.0, key.0, text.0) };
        }
    }
    /// Whether the application still has it. Pages replace a whole list when
    /// one entry of it changes.
    pub fn exists(&self) -> bool {
        self.element.string("AXRole").is_some()
    }
    /// Asks the application to scroll until it can be seen.
    pub fn reveal(&self) -> bool {
        self.element.reveal()
    }
    pub fn is_clipped(&self) -> bool {
        self.element.is_clipped()
    }
    pub fn request_focus(&self) {
        if let Some(key) = Cf::text("AXFocused") {
            unsafe { AXUIElementSetAttributeValue(self.element.0, key.0, kCFBooleanTrue) };
        }
    }
    /// Some controls give the focus to an element inside them.
    pub fn is_focused(&self, pid: i32) -> bool {
        let Some(focus) = application(pid).and_then(|a| a.get("AXFocusedUIElement")) else {
            return false;
        };
        if !has_keys(pid) {
            return false;
        }
        if unsafe { CFEqual(focus.0, self.element.0) } != 0 {
            return true;
        }
        let (Some(outer), Some(inner)) = (self.rect(), focus.rect()) else {
            return false;
        };
        let (x, y) = inner.center();
        inner.w <= outer.w + 8.0
            && inner.h <= outer.h + 8.0
            && (outer.x..=outer.x + outer.w).contains(&x)
            && (outer.y..=outer.y + outer.h).contains(&y)
    }
}

pub struct Window {
    pub title: String,
    pub rect: Rect,
    pub controls: Vec<Control>,
    pub texts: Vec<(String, Option<Rect>)>,
    /// The element of every text, except for recognized ones.
    text_elements: Vec<Cf>,
    /// Named areas. They cannot be pressed, but the pointer can rest on them.
    pub areas: Vec<(String, Option<Rect>)>,
    /// The cells of a spreadsheet, the empty ones too.
    pub cells: Vec<Cell>,
    /// The address of a web page.
    pub url: Option<String>,
    /// The texts were recognized in a picture.
    pub seen: bool,
}

impl Window {
    /// Asks the application to scroll until that text can be seen.
    pub fn reveal_text(&self, index: usize) -> bool {
        self.text_elements.get(index).is_some_and(Cf::reveal)
    }
    pub fn is_text_clipped(&self, index: usize) -> bool {
        self.text_elements.get(index).is_some_and(Cf::is_clipped)
    }
}

/// One cell of a spreadsheet, named after its address.
pub struct Cell {
    element: Cf,
    /// Row first, so that cells sort the way they are read.
    pub at: (u32, usize, String),
    pub value: String,
}
impl Cell {
    pub fn name(&self) -> String {
        format!("{}{}", self.at.2, self.at.0)
    }
    pub fn rect(&self) -> Option<Rect> {
        self.element.rect()
    }
}

/// Splits an address such as `G8`.
pub fn cell_address(name: &str) -> Option<(u32, usize, String)> {
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let (column, row) = name.split_at(digits);
    let letters =
        (1..=3).contains(&column.len()) && column.bytes().all(|b| b.is_ascii_alphabetic());
    let row: u32 = (letters && !row.starts_with('0'))
        .then(|| row.parse().ok())
        .flatten()?;
    Some((row, column.len(), column.to_ascii_uppercase()))
}

fn role_name(role: &str) -> Option<&'static str> {
    Some(match role {
        "AXButton" => "Button",
        "AXTextField" => "TextField",
        "AXTextArea" => "TextArea",
        "AXComboBox" => "ComboBox",
        "AXCheckBox" => "CheckBox",
        "AXRadioButton" => "RadioButton",
        "AXMenuItem" => "MenuItem",
        "AXMenuButton" => "MenuButton",
        "AXPopUpButton" => "PopUpButton",
        "AXLink" => "Link",
        "AXSlider" => "Slider",
        "AXImage" => "Image",
        _ => return None,
    })
}

/// The window a client has named. A call runs on one thread from beginning to
/// end, and its choice ends with it.
struct Choice {
    pid: i32,
    window: Cf,
    number: u32,
    /// The windows that were there when it was chosen.
    known: Vec<u32>,
}
thread_local! {
    static CHOICE: RefCell<Option<Choice>> = const { RefCell::new(None) };
}

/// The choice lasts until this is dropped.
pub struct Chosen(());
impl Drop for Chosen {
    fn drop(&mut self) {
        CHOICE.take();
    }
}

/// Runs `read` with the choice for that application, if there is one.
fn with_choice<T>(pid: Option<i32>, read: impl FnOnce(&Choice) -> T) -> Option<T> {
    CHOICE.with_borrow(|c| c.as_ref().filter(|c| Some(c.pid) == pid).map(read))
}

/// The windows of an application in the order they were opened. Any other order
/// would change while working with them.
fn open_windows(app: &Cf) -> Vec<(u32, Cf)> {
    let mut list: Vec<_> = app
        .elements("AXWindows")
        .into_iter()
        .filter_map(|w| Some((w.window()?, w)))
        .collect();
    list.sort_by_key(|(number, _)| *number);
    list
}

/// The numbers of all windows of the application, the focused one included.
pub fn window_numbers(pid: i32) -> Vec<u32> {
    let Some(app) = application(pid) else {
        return vec![];
    };
    let focused = focused_window(&app).and_then(|w| w.window());
    let listed = open_windows(&app).into_iter().map(|(number, _)| number);
    listed.chain(focused).collect()
}

/// The window the user would type into, whichever one was chosen.
pub fn focused_number(pid: i32) -> Option<u32> {
    focused_window(&application(pid)?)?.window()
}

/// Like `choose`, by the number of the window.
pub fn choose_number(pid: i32, number: u32) -> Option<Chosen> {
    let list = open_windows(&application(pid)?);
    choose(pid, list.iter().position(|(n, _)| *n == number)?)
}

/// Takes the user to a window, also when it is minimized.
pub fn show_window(pid: i32, number: Option<u32>) {
    activate(pid);
    let _chosen = number.and_then(|number| choose_number(pid, number));
    raise_chosen(pid);
}

pub fn is_running(pid: i32) -> bool {
    // Signal 0 only asks.
    unsafe { kill(pid, 0) == 0 }
}

/// Title and whether it is minimized, for every window of the application.
pub fn windows(pid: i32) -> Vec<(String, bool)> {
    let Some(app) = application(pid) else {
        return vec![];
    };
    open_windows(&app)
        .iter()
        .map(|(_, w)| {
            let title = w.string("AXTitle").unwrap_or_default();
            (title, w.flag("AXMinimized") == Some(true))
        })
        .collect()
}

/// From now on that window counts as the front window of the application.
/// `index` is its place in `windows`.
pub fn choose(pid: i32, index: usize) -> Option<Chosen> {
    let app = application(pid)?;
    let mut list = open_windows(&app);
    let mut known: Vec<u32> = list.iter().map(|(number, _)| *number).collect();
    known.extend(focused_window(&app).and_then(|w| w.window()));
    if index >= list.len() {
        return None;
    }
    let (number, window) = list.swap_remove(index);
    CHOICE.set(Some(Choice {
        pid,
        window,
        number,
        known,
    }));
    Some(Chosen(()))
}

/// Pinta describes the same window by a new element once it has come to the
/// front, and the old one no longer answers.
pub fn renew_chosen(pid: i32) {
    let lost = with_choice(Some(pid), |c| c.window.rect().is_none().then_some(c.number));
    let (Some(number), Some(app)) = (lost.flatten(), application(pid)) else {
        return;
    };
    let mut list = open_windows(&app).into_iter();
    if let Some((_, window)) = list.find(|(n, _)| *n == number) {
        CHOICE.with_borrow_mut(|c| {
            if let Some(choice) = c {
                choice.window = window;
            }
        });
    }
}

/// Forgets a chosen window that has been closed.
pub fn forget_closed(pid: i32) {
    renew_chosen(pid);
    if with_choice(Some(pid), |c| c.window.rect().is_none()) == Some(true) {
        CHOICE.take();
    }
}

/// Brings the chosen window above the others of its application, which has to
/// be in front already. True when no window was chosen.
pub fn raise_chosen(pid: i32) -> bool {
    let raise = |c: &Choice| {
        if c.window.flag("AXMinimized") == Some(true) {
            c.window.set("AXMinimized", false);
        }
        if let Some(action) = Cf::text("AXRaise") {
            unsafe { AXUIElementPerformAction(c.window.0, action.0) };
        }
        c.window.set("AXMain", true);
    };
    if with_choice(Some(pid), raise).is_none() {
        return true;
    }
    let until = Instant::now() + Duration::from_millis(1000);
    while !has_keys(pid) {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Whether keys sent to the application reach the chosen window. Always true
/// when none was chosen.
pub fn has_keys(pid: i32) -> bool {
    if with_choice(Some(pid), |_| ()).is_none() {
        return true;
    }
    let number = application(pid).and_then(|app| {
        app.get("AXFocusedUIElement")
            .and_then(|e| e.window())
            .or_else(|| focused_window(&app)?.window())
    });
    number.is_some() && number == window_number(pid)
}

/// Whether that point of the chosen window is free of other windows of the same
/// application. Always true when none was chosen.
pub fn is_clear(pid: i32, x: f64, y: f64) -> bool {
    with_choice(Some(pid), |_| ()).is_none() || uppermost(pid, x, y) == window_number(pid)
}

/// The other windows of the application, if one was chosen.
pub fn others(pid: i32) -> Vec<u32> {
    let list = |c: &Choice| c.known.iter().copied().filter(|n| *n != c.number).collect();
    with_choice(Some(pid), list).unwrap_or_default()
}

/// Behind the lock screen macOS describes no windows to other programs.
pub fn screen_locked() -> bool {
    let session = Cf::owned(unsafe { CGSessionCopyCurrentDictionary() });
    let (Some(session), Some(key)) = (session, Cf::text("CGSSessionScreenIsLocked")) else {
        return false;
    };
    unsafe {
        let found = CFDictionaryGetValue(session.0, key.0);
        !found.is_null()
            && CFGetTypeID(found) == CFBooleanGetTypeID()
            && CFBooleanGetValue(found) != 0
    }
}

/// Why there is no window to work with.
pub fn no_window(pid: i32) -> String {
    match with_choice(Some(pid), |_| ()) {
        Some(()) => "The chosen window is not open any more.".into(),
        None => "The application has no open window.".into(),
    }
}

fn focused_window(app: &Cf) -> Option<Cf> {
    app.get("AXFocusedWindow")
        .or_else(|| app.get("AXMainWindow"))
}

/// The chosen window, or the one the application itself considers the front.
fn front_window(app: &Cf) -> Option<Cf> {
    let focused = focused_window(app);
    let chosen = with_choice(app.pid(), |choice| {
        // A dialog that has opened since then comes first.
        let is_new = |w: &Cf| w.window().is_some_and(|n| !choice.known.contains(&n));
        if let Some(new) = focused.as_ref().filter(|w| is_new(w)) {
            return Some(new.again());
        }
        choice.window.rect()?;
        let sheet = choice.window.children().into_iter();
        let mut sheet = sheet.filter(|c| c.string("AXRole").as_deref() == Some("AXSheet"));
        Some(sheet.next().unwrap_or_else(|| choice.window.again()))
    });
    match chosen {
        Some(window) => window,
        // One that was started in the background may not have a focus yet.
        None => focused.or_else(|| {
            let mut list = open_windows(app).into_iter().map(|(_, w)| w);
            list.find(|w| w.flag("AXMinimized") != Some(true))
        }),
    }
}

/// Owner and level of every window on the screen, front to back.
fn windows_on_screen() -> Vec<(i64, i64)> {
    // 1: on-screen windows only. 16: without the desktop.
    window_list(1 | 16, 0)
        .into_iter()
        .map(|w| (w.owner, w.level))
        .collect()
}

/// Whether windows of other applications hide the whole window. Chromium stops
/// handling the keyboard then.
pub fn is_covered(pid: i32) -> bool {
    let Some(number) = window_number(pid) else {
        return false;
    };
    let mut above = Vec::new();
    for w in window_list(1 | 16, 0) {
        let [left, top, width, height] = w.bounds;
        if w.number != i64::from(number) {
            // Our own drawing is clear and hides nothing.
            if w.level == 0 && w.visible && w.owner != i64::from(std::process::id()) {
                above.push(w.bounds);
            }
            continue;
        }
        let hidden = |x: f64, y: f64| {
            above
                .iter()
                .any(|[l, t, w, h]| x >= *l && y >= *t && x < l + w && y < t + h)
        };
        let points = |from: f64, size: f64| {
            (0..(size / 12.0) as u32).map(move |i| from + 6.0 + 12.0 * f64::from(i))
        };
        return points(top, height).all(|y| points(left, width).all(|x| hidden(x, y)));
    }
    false
}

/// Points of the screens that no window covers, well apart from each other.
fn free_points() -> Vec<(f64, f64)> {
    const STEP: f64 = 24.0;
    let mut displays = [0u32; 8];
    let mut count = 0;
    unsafe { CGGetActiveDisplayList(8, displays.as_mut_ptr(), &mut count) };
    let windows: Vec<[f64; 4]> = window_list(1 | 16, 0)
        .into_iter()
        .filter(|w| w.level == 0 && w.visible && w.owner != i64::from(std::process::id()))
        .map(|w| w.bounds)
        .collect();
    let free = |x: f64, y: f64| {
        !windows
            .iter()
            .any(|[l, t, w, h]| x >= *l && y >= *t && x < l + w && y < t + h)
    };
    let mut points: Vec<(f64, f64)> = Vec::new();
    for display in &displays[..count as usize] {
        let CGRect { origin, size } = objc2_core_graphics::CGDisplayBounds(*display);
        let (left, top, width, height) = (origin.x, origin.y, size.width, size.height);
        // Below the menu bar.
        for row in 2..(height / STEP) as u32 {
            for column in 1..(width / STEP) as u32 {
                let x = left + STEP * f64::from(column);
                let y = top + STEP * f64::from(row);
                let room = free(x, y) && free(x + STEP / 2.0, y + STEP / 2.0);
                let apart = |(a, b): &(f64, f64)| (a - x).abs().max((b - y).abs()) > 300.0;
                if room && points.iter().all(apart) {
                    points.push((x, y));
                }
            }
        }
    }
    points
}

/// A window that was moved goes back when this is dropped.
pub struct Glimpse {
    window: Cf,
    home: (f64, f64),
    now: (f64, f64),
}
impl Drop for Glimpse {
    fn drop(&mut self) {
        // Unless the user has moved it in the meantime.
        if self.window.rect().is_some_and(|r| (r.x, r.y) == self.now) {
            self.window.move_to(self.home.0, self.home.1);
        }
    }
}

/// Chromium puts a page to sleep while other windows cover it completely. This
/// moves the window to where a bit of it shows between the windows of the user.
/// Their order does not change. `None` when there is no such place.
pub fn glimpse(pid: i32) -> Option<Glimpse> {
    let window = front_window(&application(pid)?)?;
    let home = window.rect()?;
    let home = (home.x, home.y);
    let now = home;
    let mut glimpse = Glimpse { window, home, now };
    for (x, y) in free_points().into_iter().take(4) {
        if !glimpse.window.move_to(x - 12.0, y - 12.0) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(60));
        // macOS keeps the title bar on the screen, so it may stand elsewhere.
        let rect = glimpse.window.rect()?;
        glimpse.now = (rect.x, rect.y);
        if !is_covered(pid) {
            return Some(glimpse);
        }
    }
    None
}

/// Where a window is on the screen.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub number: i64,
    pub level: i64,
    pub rect: Rect,
    /// The panel stands directly above it.
    pub below_panel: bool,
}

/// `None` when nothing of it is on the screen.
pub fn place_of(number: u32, panel: i64) -> Option<Place> {
    let list = window_list(1 | 16, 0);
    let i = list.iter().position(|w| w.number == i64::from(number))?;
    let [x, y, w, h] = list[i].bounds;
    Some(Place {
        number: list[i].number,
        level: list[i].level,
        rect: Rect { x, y, w, h },
        below_panel: i > 0 && list[i - 1].number == panel,
    })
}

/// The title of the window that has the keyboard inside its application.
pub fn focused_title(pid: i32) -> Option<String> {
    focused_window(&application(pid)?)?.filled("AXTitle")
}

/// Which window of the application is uppermost at that point.
fn uppermost(pid: i32, x: f64, y: f64) -> Option<u32> {
    let holds =
        |[left, top, w, h]: [f64; 4]| (left..left + w).contains(&x) && (top..top + h).contains(&y);
    let mut list = window_list(1 | 16, 0).into_iter();
    let found = list.find(|w| w.owner == i64::from(pid) && w.visible && holds(w.bounds))?;
    u32::try_from(found.number).ok()
}

/// The window that a click at that point reaches. `through` is one that lets
/// it through.
pub fn window_at(x: f64, y: f64, through: i64) -> Option<(i32, u32)> {
    // The window of the Dock covers the whole screen, and is in the way only
    // where it shows something.
    const DOCK: i64 = 20;
    let holds =
        |[left, top, w, h]: [f64; 4]| (left..left + w).contains(&x) && (top..top + h).contains(&y);
    let mut dock = None;
    let found = window_list(1 | 16, 0).into_iter().find(|w| {
        if !w.visible || w.number == through || !holds(w.bounds) {
            return false;
        }
        if w.level == DOCK {
            dock = Some(w.owner);
            return false;
        }
        true
    })?;
    if dock.is_some() && at(x, y).is_some_and(|(pid, _)| Some(i64::from(pid)) == dock) {
        return None;
    }
    Some((
        i32::try_from(found.owner).ok()?,
        u32::try_from(found.number).ok()?,
    ))
}

struct Listed {
    owner: i64,
    level: i64,
    number: i64,
    visible: bool,
    bounds: [f64; 4],
}

/// The application that a window belongs to.
pub fn window_owner(number: isize) -> Option<i32> {
    let number = u32::try_from(number).ok().filter(|n| *n != 0)?;
    // 8: only this window.
    i32::try_from(window_list(8, number).first()?.owner).ok()
}

fn window_list(options: u32, window: u32) -> Vec<Listed> {
    let number = |dictionary: Ref, key: &Cf| unsafe {
        let mut n = 0i64;
        let value = CFDictionaryGetValue(dictionary, key.0);
        (!value.is_null() && CFNumberGetValue(value, 4, (&mut n as *mut i64).cast()) != 0)
            .then_some(n)
    };
    let list = Cf::owned(unsafe { CGWindowListCopyWindowInfo(options, window) });
    let keys = [
        "kCGWindowOwnerPID",
        "kCGWindowLayer",
        "kCGWindowNumber",
        "kCGWindowBounds",
        "kCGWindowAlpha",
    ];
    let keys: Vec<Cf> = keys.into_iter().filter_map(Cf::text).collect();
    let (Some(list), [owner, layer, id, bounds, alpha]) = (list, keys.as_slice()) else {
        return vec![];
    };
    (0..unsafe { CFArrayGetCount(list.0) })
        .filter_map(|i| {
            let window = unsafe { CFArrayGetValueAtIndex(list.0, i) };
            let mut place = [0f64; 4];
            let mut opacity = 1f64;
            unsafe {
                let found = CFDictionaryGetValue(window, bounds.0);
                if !found.is_null() {
                    CGRectMakeWithDictionaryRepresentation(found, &mut place);
                }
                let found = CFDictionaryGetValue(window, alpha.0);
                if !found.is_null() {
                    // 6: a 64-bit floating point number.
                    CFNumberGetValue(found, 6, (&mut opacity as *mut f64).cast());
                }
            }
            Some(Listed {
                owner: number(window, owner)?,
                level: number(window, layer)?,
                number: number(window, id)?,
                visible: opacity > 0.0,
                bounds: place,
            })
        })
        .collect()
}

/// Whether a drag and drop session of this application is on the screen.
pub fn is_dragging(pid: i32) -> bool {
    // 500: the level of the dragged picture.
    windows_on_screen().contains(&(i64::from(pid), 500))
}

/// The application that has the keyboard focus.
pub fn focused_pid() -> Option<i32> {
    Cf::owned(unsafe { AXUIElementCreateSystemWide() })?
        .get("AXFocusedApplication")?
        .pid()
}

/// Puts the user's window back on top if a window of another application has
/// come above it. Applications raise themselves when they open a dialog, even
/// in the background. The keyboard focus has not moved, so only the order is
/// restored. Everything slow is prepared beforehand.
pub struct Order {
    target: (i64, i64),
    user: i32,
    app: Cf,
    window: Cf,
    raise: Cf,
    front: Cf,
}

/// Whether someone has just clicked or used Command, as in Command-Tab. Only
/// the real mouse and keyboard count, not what is sent to one process.
pub fn user_switched() -> bool {
    // 1: the state of the hardware. 1: left button down. 12: modifier keys.
    [1, 12]
        .iter()
        .any(|kind| unsafe { CGEventSourceSecondsSinceLastEventType(1, *kind) } < 0.7)
}

impl Order {
    pub fn of(target: i32) -> Option<Self> {
        let user = focused_pid().filter(|user| *user != target)?;
        let app = application(user)?;
        Some(Self {
            target: (i64::from(target), 0),
            user,
            window: front_window(&app)?,
            app,
            raise: Cf::text("AXRaise")?,
            front: Cf::text("AXFrontmost")?,
        })
    }
    /// False when the user has gone to that application themselves. Then there
    /// is nothing to restore any more.
    pub fn restore(&self) -> bool {
        let user = (i64::from(self.user), 0);
        let first = windows_on_screen()
            .into_iter()
            .find(|w| *w == self.target || *w == user);
        if first != Some(self.target) {
            return true;
        }
        if has_focus(self.user) {
            unsafe { AXUIElementPerformAction(self.window.0, self.raise.0) };
            return true;
        }
        if user_switched() {
            return false;
        }
        // The application has activated itself, as Finder does now and then
        // after a drop.
        if focused_pid().map(i64::from) == Some(self.target.0) {
            unsafe { AXUIElementSetAttributeValue(self.app.0, self.front.0, kCFBooleanTrue) };
        }
        true
    }
}

/// The element at the point or around it that has one of these roles.
fn around(pid: i32, x: f64, y: f64, roles: &[&str]) -> Option<Cf> {
    let mut node = inside(pid, x, y)?.element;
    for _ in 0..8 {
        if roles.contains(&node.string("AXRole")?.as_str()) {
            return Some(node);
        }
        node = node.get("AXParent")?;
    }
    None
}

/// Whether the point is on an item that is moved by drag and drop.
pub fn is_list_item(pid: i32, x: f64, y: f64) -> bool {
    around(pid, x, y, &["AXRow", "AXTable", "AXOutline", "AXList"]).is_some()
}

/// Whether the point is in a web page, also one of an Electron application.
pub fn is_page(pid: i32, x: f64, y: f64) -> bool {
    let mut node = inside(pid, x, y).map(|c| c.element);
    for _ in 0..100 {
        let Some(element) = node else { break };
        if element.string("AXRole").as_deref() == Some("AXWebArea") {
            return true;
        }
        node = element.get("AXParent");
    }
    false
}

/// Selects the row of a list at that point without a click. False when the list
/// does not take it. A click would let the application come to the front with
/// the next thing it shows.
pub fn select_row(pid: i32, x: f64, y: f64) -> bool {
    let (Some(row), Some(key)) = (around(pid, x, y, &["AXRow"]), Cf::text("AXSelected")) else {
        return false;
    };
    let set = unsafe { AXUIElementSetAttributeValue(row.0, key.0, kCFBooleanTrue) } == OK;
    set && row.flag("AXSelected") == Some(true)
}

/// The whole row of a list at that point.
pub fn row_rect(pid: i32, x: f64, y: f64) -> Option<Rect> {
    around(pid, x, y, &["AXRow"])?.rect()
}

/// Whether the application itself believes that it is the active one. `None`
/// when it does not answer.
pub fn believes_active(pid: i32) -> Option<bool> {
    application(pid)?.flag("AXFrontmost")
}

/// Electron applications and browsers describe their pages only when they are
/// asked to. Others do not know the first attribute and ignore it. The second
/// one changes how windows move, so only browsers get it.
pub fn ask_for_page(pid: i32, browser: bool) {
    if let Some(app) = application(pid) {
        app.set("AXManualAccessibility", true);
        if browser {
            app.set("AXEnhancedUserInterface", true);
        }
    }
}

/// The names in the menu bar, without the Apple menu.
pub fn menus(pid: i32) -> Vec<String> {
    let bar = application(pid).and_then(|app| app.get("AXMenuBar"));
    let items = bar.map(|b| b.children()).unwrap_or_default();
    let names = items.iter().skip(1).filter_map(|i| i.filled("AXTitle"));
    names.take(20).collect()
}

/// An item of the menu bar by its path, such as File, Save. No menu opens.
pub fn menu_item(pid: i32, path: &[String]) -> Result<Control, String> {
    let plain = |name: &str| {
        let name = name.trim().trim_end_matches('…').trim_end_matches("...");
        name.trim().to_lowercase()
    };
    let items_of = |item: &Cf| -> Vec<Cf> {
        let mut inner = item.children().into_iter();
        let menu = inner.find(|c| c.string("AXRole").as_deref() == Some("AXMenu"));
        menu.map(|m| m.children()).unwrap_or_default()
    };
    let list = |items: &[Cf]| {
        let names = items.iter().filter_map(|i| {
            let name = i.filled("AXTitle")?;
            let off = i.flag("AXEnabled") == Some(false);
            Some(if off {
                format!("{name} (disabled)")
            } else {
                name
            })
        });
        names.collect::<Vec<_>>().join(", ")
    };
    let app = application(pid).ok_or("That application cannot be read.")?;
    let bar = app
        .get("AXMenuBar")
        .ok_or("The application has no menu bar.")?;
    // The first one is the Apple menu, which does not belong to it.
    let mut items: Vec<Cf> = bar.children().into_iter().skip(1).collect();
    let mut found: Option<Cf> = None;
    for name in path {
        if found.is_some() && items.is_empty() {
            return Err(format!("\"{name}\" is not in a submenu."));
        }
        let at = items
            .iter()
            .position(|i| plain(&i.string("AXTitle").unwrap_or_default()) == plain(name))
            .ok_or_else(|| {
                format!(
                    "No menu item is named \"{name}\". There are: {}.",
                    list(&items)
                )
            })?;
        let item = items.swap_remove(at);
        // Services belong to other applications.
        if ["services", "servisler", "hizmetler"].contains(&plain(name).as_str()) {
            return Err("Services are not available to these tools.".into());
        }
        items = items_of(&item);
        found = Some(item);
    }
    let item = found.ok_or("Name a menu and an item.")?;
    if !items.is_empty() || path.len() < 2 {
        return Err(format!("That is a menu. It has: {}.", list(&items)));
    }
    Ok(Control {
        role: "MenuItem",
        name: item.name(),
        enabled: item.flag("AXEnabled").unwrap_or(true),
        value: None,
        tool: false,
        element: item,
    })
}

/// The window server's number of the front window.
pub fn window_number(pid: i32) -> Option<u32> {
    front_window(&application(pid)?)?.window()
}

pub fn window_rect(pid: i32) -> Option<Rect> {
    front_window(&application(pid)?)?.rect()
}

/// Reads the front window of one application without bringing it forward.
pub fn read_window(pid: i32, limit: Duration) -> Result<Window, String> {
    if !is_trusted() {
        return Err("Cursorious has no Accessibility permission. Turn it on in System Settings > Privacy & Security > Accessibility.".into());
    }
    let app = application(pid).ok_or("That application cannot be read.")?;
    let window = front_window(&app).ok_or_else(|| no_window(pid))?;
    let rect = window.rect().ok_or("The window has no position.")?;
    let title = window.string("AXTitle").unwrap_or_default();
    let started = Instant::now();
    let (mut controls, mut texts, mut areas) = (Vec::new(), Vec::new(), Vec::new());
    let (mut cells, mut url) = (Vec::new(), None);
    let mut text_elements = Vec::new();
    let mut queue = VecDeque::from([(window, 0, "", false)]);
    let mut visited = 0;
    while let Some((node, depth, parent, tool)) = queue.pop_front() {
        if parent == "table" && cells.len() < 3000 {
            if let Some(at) = node.filled("AXTitle").and_then(|n| cell_address(&n)) {
                let value = node.string("AXValue").unwrap_or_default();
                cells.push(Cell {
                    element: node,
                    at,
                    value: visible(&value),
                });
                continue;
            }
        }
        visited += 1;
        if visited > 4000 || controls.len() >= 400 || started.elapsed() > limit {
            break;
        }
        let role = node.string("AXRole").unwrap_or_default();
        if role == "AXWebArea" && url.is_none() {
            url = node.get("AXURL").and_then(|u| u.to_text());
        }
        if role == "AXSecureTextField"
            || (role == "AXTextField"
                && node.string("AXSubrole").as_deref() == Some("AXSecureTextField"))
        {
            continue;
        }
        let mut is_text = false;
        if role == "AXStaticText" && texts.len() < 500 {
            let text = node.filled("AXValue").or_else(|| node.filled("AXTitle"));
            if let Some(text) = text.map(|t| visible(&t)).filter(|t| !t.is_empty()) {
                texts.push((text, node.rect()));
                is_text = true;
            }
        }
        if role == "AXGroup" && areas.len() < 40 {
            let name = node.name();
            if !name.is_empty() {
                areas.push((name, node.rect()));
            }
        }
        if depth < 45 {
            let parent = if role == "AXTable" { "table" } else { "" };
            let tool = tool || role == "AXToolbar";
            let children = node.children().into_iter();
            queue.extend(children.map(|c| (c, depth + 1, parent, tool)));
        }
        if is_text {
            text_elements.push(node);
        } else if let Some(role) = role_name(&role) {
            controls.push(Control {
                role,
                name: node.name(),
                enabled: node.flag("AXEnabled").unwrap_or(true),
                value: node.value(role),
                tool,
                element: node,
            });
        }
    }
    cells.sort_by(|a, b| a.at.cmp(&b.at));
    Ok(Window {
        title,
        rect,
        controls,
        texts,
        text_elements,
        areas,
        cells,
        url,
        seen: false,
    })
}

/// Drops invisible direction marks, which Calculator puts around its display.
fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_process_is_never_read() {
        assert!(application(std::process::id() as i32).is_none());
        assert!(!own(1) && !own(-1));
    }
    #[test]
    fn cell_addresses_are_told_from_other_names() {
        assert_eq!(cell_address("g12"), Some((12, 1, "G".into())));
        assert_eq!(cell_address("AB3"), Some((3, 2, "AB".into())));
        for other in ["", "A", "7", "A0", "Sheet1", "A1B", "RWC-184", "Ğ1"] {
            assert_eq!(cell_address(other), None, "{other}");
        }
    }
    #[test]
    fn direction_marks_are_removed() {
        assert_eq!(visible("\u{200E}63 "), "63");
    }
}
