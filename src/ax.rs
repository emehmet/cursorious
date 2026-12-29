//! macOS Accessibility: reading a window and pressing its controls without
//! moving the pointer. Derived from OpenDive.
use crate::{
    chrome::window::{self, Areas, Element, Filter, Node, Part, Picked, View, Within},
    direct,
    hands::Pages,
    owners::{self, Owner, Seen},
};
use objc2_core_foundation::CGRect;
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::{c_char, c_void, CStr, CString},
    ptr,
    rc::Rc,
    sync::{Mutex, MutexGuard},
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
    fn CGRectMakeWithDictionaryRepresentation(dictionary: Ref, out: *mut [f64; 4]) -> u8;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut c_void) -> u8;
    fn AXValueCreate(kind: u32, value: *const c_void) -> Ref;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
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
    static kCFURLIsAliasFileKey: Ref;
    fn CFURLCreateWithString(allocator: Ref, text: Ref, base: Ref) -> Ref;
    fn CFURLCopyResourcePropertyForKey(url: Ref, key: Ref, out: *mut Ref, error: *mut Ref) -> u8;
    fn CFURLCreateBookmarkDataFromFile(allocator: Ref, url: Ref, error: *mut Ref) -> Ref;
    fn CFURLCreateByResolvingBookmarkData(
        allocator: Ref,
        data: Ref,
        options: usize,
        relative: Ref,
        properties: Ref,
        is_stale: *mut u8,
        error: *mut Ref,
    ) -> Ref;
    fn CFURLCreateFilePathURL(allocator: Ref, url: Ref, error: *mut Ref) -> Ref;
    fn CFBooleanGetTypeID() -> usize;
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFEqual(a: Ref, b: Ref) -> u8;
    fn CFNumberCreate(alloc: Ref, kind: isize, value: *const c_void) -> Ref;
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
    /// The address of a file by its folders. Measured: a panel for files tells it by a
    /// number, as in `file:///.file/id=1.2`.
    fn to_file_address(&self) -> Option<String> {
        let is_url = unsafe { self.is(CFURLGetTypeID()) };
        let path =
            is_url.then(|| unsafe { CFURLCreateFilePathURL(ptr::null(), self.0, ptr::null_mut()) });
        Cf::owned(path?)?.to_text()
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
            // Measured: nothing in a list of files knows that action, neither in a panel nor
            // in the Finder.
            || (in_panel(self) || row_around(self).is_some_and(|row| file_in(&row).is_some()))
                && self.scroll_to_middle().is_some()
    }
    /// Moves the scroll bar around it until it is in the middle.
    fn scroll_to_middle(&self) -> Option<()> {
        let (_, y) = self.rect()?.center();
        self.scroll_bar(|view| y - view.center().1)
    }
    /// Moves the content of the scroll area around it. Measured: input does not reach a
    /// panel behind other windows, but its scroll bar takes a value. `down`: by how many
    /// points, from where that area is.
    fn scroll_bar(&self, down: impl FnOnce(&Rect) -> f64) -> Option<()> {
        let (mut content, mut area) = (self.again(), self.get("AXParent")?);
        for _ in 0..8 {
            if area.role() == "AXScrollArea" {
                break;
            }
            let next = area.get("AXParent")?;
            content = std::mem::replace(&mut area, next);
        }
        let bar = area.get("AXVerticalScrollBar")?;
        let (content, view) = (content.rect()?, area.rect()?);
        let share = share_of(&content, &view, down(&view))?;
        // 13: a double.
        let share =
            Cf::owned(unsafe { CFNumberCreate(ptr::null(), 13, (&share as *const f64).cast()) })?;
        let key = Cf::text("AXValue")?;
        (unsafe { AXUIElementSetAttributeValue(bar.0, key.0, share.0) } == OK).then_some(())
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
        self.elements_up_to(attribute, 4000)
    }
    fn number(&self, attribute: &str) -> Option<i64> {
        let value = self.get(attribute)?;
        let mut n = 0i64;
        // 4: a signed number of 64 bits.
        let is_one = value.is(unsafe { CFNumberGetTypeID() })
            && unsafe { CFNumberGetValue(value.0, 4, (&mut n as *mut i64).cast()) } != 0;
        is_one.then_some(n)
    }
    fn elements_up_to(&self, attribute: &str, most: isize) -> Vec<Cf> {
        let Some(list) = self.get(attribute) else {
            return vec![];
        };
        unsafe {
            if !list.is(CFArrayGetTypeID()) {
                return vec![];
            }
            (0..CFArrayGetCount(list.0).min(most))
                .filter_map(|i| {
                    let child = CFArrayGetValueAtIndex(list.0, i);
                    (!child.is_null() && CFGetTypeID(child) == AXUIElementGetTypeID())
                        .then(|| Cf(CFRetain(child)))
                })
                .collect()
        }
    }
    /// What to read of a list, and how many rows that leaves out. Only rows of files are
    /// left out, as `files` finds them again. Measured: 1200 rows take over 4 s, and all
    /// of them come before the first name.
    fn rows_to_read(&self, role: &str, in_panel: bool) -> (Vec<Cf>, usize) {
        let most = if in_panel { 60 } else { 30 };
        let mut children = self.elements_up_to("AXChildren", MOST_ROWS);
        if children.len() <= most {
            return (children, 0);
        }
        // The menu of a row belongs to the list and comes after all of its rows. It is read
        // first, as nothing else can be used meanwhile.
        let last = children.len().saturating_sub(12);
        let menu = (last..children.len()).find(|i| children[*i].role() == "AXMenu");
        let menu = menu.map(|i| children.remove(i));
        // Not asked of a table, as a sheet of LibreOffice has a million rows.
        if in_panel || role == "AXOutline" {
            let count = self.elements_up_to("AXRows", MOST_ROWS).len();
            let rows = self.elements("AXVisibleRows");
            let of_files = || rows.iter().take(3).any(|row| file_in(row).is_some());
            if count > most && (in_panel || of_files()) {
                let left_out = count.saturating_sub(rows.len());
                let all = menu.into_iter().chain(rows).chain(self.get("AXHeader"));
                return (all.collect(), left_out);
            }
        }
        children.truncate(4000);
        children.splice(0..0, menu);
        (children, 0)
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
impl Clone for Cf {
    fn clone(&self) -> Self {
        self.again()
    }
}
impl Node for Cf {
    fn role(&self) -> String {
        self.string("AXRole").unwrap_or_default()
    }
    fn subrole(&self) -> String {
        self.string("AXSubrole").unwrap_or_default()
    }
    fn identifier(&self) -> String {
        self.string("AXIdentifier").unwrap_or_default()
    }
    fn told_identifier(&self) -> Option<String> {
        let key = Cf::text("AXIdentifier")?;
        let mut out = ptr::null();
        match unsafe { AXUIElementCopyAttributeValue(self.0, key.0, &mut out) } {
            OK => Cf::owned(out)?.to_text(),
            // It has none.
            -25205 | -25212 => Some(String::new()),
            _ => None,
        }
    }
    fn address(&self) -> Option<String> {
        self.string("AXURL")
    }
    fn inner(&self) -> Vec<Self> {
        self.children()
    }
    fn place(&self) -> Option<Rect> {
        self.rect()
    }
    fn name(&self) -> String {
        Cf::name(self)
    }
    fn text(&self) -> String {
        self.string("AXValue").unwrap_or_default()
    }
    fn outer(&self) -> Option<Self> {
        self.get("AXParent")
    }
    fn is_default_in(&self, window: &Self) -> bool {
        // Measured: a panel for files does not tell its default button.
        let is_it = |b: Cf| unsafe { CFEqual(b.0, self.0) } != 0;
        window.get("AXDefaultButton").is_some_and(is_it)
    }
}

/// The value of a scroll bar once the content has moved up by `down` more points in the
/// part that shows it. `None`: all of it is shown.
fn share_of(content: &Rect, view: &Rect, down: f64) -> Option<f64> {
    let hidden = content.h - view.h;
    (hidden > 0.0).then(|| ((view.y - content.y + down) / hidden).clamp(0.0, 1.0))
}

/// Screen position and size in points.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(test, derive(Default))]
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
    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
    /// The part that both have.
    pub fn common(&self, other: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        self.overlaps(other).then(|| Rect {
            x,
            y,
            w: (self.x + self.w).min(other.x + other.w) - x,
            h: (self.y + self.h).min(other.y + other.h) - y,
        })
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

/// The line above a LibreOffice sheet. It holds what is really in the selected
/// cell, while the cell itself tells only the result of a formula.
pub struct InputLine(Cf);
impl InputLine {
    pub fn find(pid: i32) -> Option<Self> {
        let mut next = vec![front_window(&application(pid)?)?];
        let mut inside = false;
        for _ in 0..1000 {
            let node = next.pop()?;
            match node.string("AXRole").as_deref() {
                Some("AXTable") => continue,
                Some("AXTextArea") if inside => return Some(Self(node)),
                _ => {}
            }
            let children = node.children();
            if node.string("AXIdentifier").as_deref() == Some("InputBar") {
                inside = true;
                next.clear();
            }
            next.extend(children);
        }
        None
    }
    pub fn text(&self) -> String {
        self.0.string("AXValue").unwrap_or_default()
    }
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

/// The element at a point in a window whose number `is_it`. Only the topmost window of the
/// application answers for a point, but a panel for files can be looked into without that.
fn found_at(app: &Cf, (x, y): (f64, f64), is_it: impl Fn(Option<u32>) -> bool) -> Option<Cf> {
    let mut out = ptr::null();
    let err = unsafe { AXUIElementCopyElementAtPosition(app.0, x as f32, y as f32, &mut out) };
    let hit = (err == OK).then(|| Cf::owned(out)).flatten();
    let hit = hit.filter(|hit| is_it(window_around(hit)));
    let panel = || {
        let panel = panel_in_front(app).filter(|p| is_it(p.window()))?;
        panel.rect()?.contains((x, y)).then_some(panel)
    };
    Some(within_panel(hit.or_else(panel)?, x, y))
}
/// What one application has at a screen point, even if another window covers it.
/// `None` when that is in another window than `number`.
pub fn inside(pid: i32, number: Option<u32>, x: f64, y: f64) -> Option<Control> {
    let app = application(pid)?;
    let is_chosen = with_choice(Some(pid), |_| ()).is_some();
    let element = found_at(&app, (x, y), |n| !is_chosen || n == number)?;
    let role = role_name(&element.string("AXRole")?).unwrap_or("Other");
    Some(Control {
        role,
        name: element.name(),
        enabled: element.flag("AXEnabled").unwrap_or(true),
        value: None,
        tool: false,
        is_file: false,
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
    /// The name of a file in a list, which is a field as it can be changed there.
    pub is_file: bool,
}

#[derive(Debug, PartialEq)]
pub enum Press {
    Done,
    /// There is no press action, so the control needs a real click.
    Unsupported(i32),
    /// No answer. The application may or may not have reacted.
    Unclear(i32),
}
impl Press {
    pub fn of(code: i32) -> Self {
        match code {
            OK => Press::Done,
            -25205 | -25206 | -25208 => Press::Unsupported(code),
            _ => Press::Unclear(code),
        }
    }
}

impl Control {
    pub fn again(&self) -> Self {
        Control {
            element: self.element.again(),
            name: self.name.clone(),
            value: self.value.clone(),
            ..*self
        }
    }
    pub fn press(&self) -> Press {
        let Some(action) = Cf::text("AXPress") else {
            return Press::Unsupported(0);
        };
        Press::of(unsafe { AXUIElementPerformAction(self.element.0, action.0) })
    }
    pub fn rect(&self) -> Option<Rect> {
        self.element.rect()
    }
    pub fn read_value(&self) -> Option<String> {
        self.element.value(self.role)
    }
    /// Whether the application still has it. Pages replace a whole list when
    /// one entry of it changes.
    pub fn exists(&self) -> bool {
        self.element.string("AXRole").is_some()
    }
    /// What stands in it, such as the caption of a button that has no name itself, and
    /// its explanation.
    pub fn texts_inside(&self) -> Vec<String> {
        let mut texts = Vec::new();
        let mut next = vec![self.element.again()];
        for _ in 0..60 {
            let Some(node) = next.pop() else { break };
            let told = ["AXTitle", "AXDescription", "AXValue", "AXHelp"];
            texts.extend(told.iter().filter_map(|a| node.filled(a)));
            next.extend(node.children());
        }
        texts
    }
    /// Asks the application to scroll until it can be seen.
    pub fn reveal(&self) -> bool {
        self.element.reveal()
    }
    pub fn is_clipped(&self) -> bool {
        self.element.is_clipped()
    }
    /// Changes the text without any key press.
    pub fn set_value(&self, text: &str) {
        if let (Some(key), Some(text)) = (Cf::text("AXValue"), Cf::text(text)) {
            unsafe { AXUIElementSetAttributeValue(self.element.0, key.0, text.0) };
        }
    }
    pub fn request_focus(&self) {
        if let Some(key) = Cf::text("AXFocused") {
            unsafe { AXUIElementSetAttributeValue(self.element.0, key.0, kCFBooleanTrue) };
        }
    }
    /// Only for Chrome: what is around it.
    pub fn element(&self) -> Element {
        describe(self.element.again(), false)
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

#[cfg_attr(test, derive(Default))]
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
    /// The rows of long lists of files that are not in view.
    pub rows_left_out: usize,
    /// Those lists.
    long_lists: Vec<Cf>,
    /// What a name stands for that is not to be looked up again among the rows in view.
    pub meant: Option<Rc<Meant>>,
    /// There was more than could be read in time.
    pub cut: bool,
    /// Nothing was left out. A large window is read only in part.
    pub complete: bool,
    /// The sites of frames that were left out, as the user has not been asked about
    /// them. Only in Chrome.
    pub frames: Vec<String>,
    /// A question of the page is open, which is not read. Only in Chrome.
    pub asks: bool,
    /// A PDF has not described all of itself yet. Only in Chrome.
    pub unfinished: bool,
    /// How many sheets a PDF has, and whether it was read only in part. Only in Chrome.
    pub pdf: Option<(usize, bool)>,
    /// It shows a new tab, whose page is not read. Only in Chrome.
    pub new_tab: bool,
}

impl Window {
    /// Asks the application to scroll until that text can be seen.
    pub fn reveal_text(&self, index: usize) -> bool {
        self.text_elements.get(index).is_some_and(Cf::reveal)
    }
    pub fn is_text_clipped(&self, index: usize) -> bool {
        self.text_elements.get(index).is_some_and(Cf::is_clipped)
    }
    /// Whether a long list may hold several files with one name. Not in a plain folder of
    /// the Finder, whose path ends with the title of the window, unless folders in it are
    /// open. Measured: a search has another title, and the levels of 1100 rows take 24 ms.
    pub fn may_repeat(&self) -> bool {
        let mut texts = self.texts.iter().enumerate();
        let is_folder = texts.any(|(i, (text, _))| *text == self.title && self.is_in_path(i));
        let is_inner = |row: &Cf| row.number("AXDisclosureLevel") != Some(0);
        let lists = || self.long_lists.iter();
        !is_folder || lists().any(|l| l.elements_up_to("AXRows", MOST_ROWS).iter().any(is_inner))
    }
    /// The text at that place, also once this window is read anew.
    pub fn text_control(&self, index: usize) -> Option<Control> {
        let element = self.text_elements.get(index)?.again();
        Some(Control {
            role: "Text",
            name: String::new(),
            enabled: true,
            value: None,
            tool: false,
            is_file: false,
            element,
        })
    }
    /// Whether that text is in the bar of the Finder that shows where the chosen file is.
    pub fn is_in_path(&self, index: usize) -> bool {
        let around = self
            .text_elements
            .get(index)
            .and_then(|t| t.get("AXParent"));
        around.is_some_and(|a| a.role() == "AXList")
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
    /// The client has named none, so this was the front one. Once it is closed
    /// the next one follows.
    unnamed: bool,
    /// The user may be working in another window of the same application.
    shared: bool,
    /// The one before `claim_chosen`. It counts again once a dialog has closed.
    before: Option<Cf>,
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

/// The open windows with their numbers, which stay while titles change.
pub fn window_numbers(pid: i32) -> Vec<(u32, String)> {
    let Some(app) = application(pid) else {
        return vec![];
    };
    open_windows(&app)
        .iter()
        .map(|(number, w)| (*number, w.string("AXTitle").unwrap_or_default()))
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
        unnamed: false,
        shared: false,
        before: None,
    }));
    Some(Chosen(()))
}

fn sheets(window: &Cf) -> impl Iterator<Item = Cf> {
    let all = window.children().into_iter();
    all.filter(|c| c.string("AXRole").as_deref() == Some("AXSheet"))
}
/// The user may stay in the application. From now on it is noted for every window
/// whether it is theirs or the agent's.
pub fn share_chosen(pid: i32) {
    let own = with_choice(Some(pid), |c| {
        let sheets = sheets(&c.window).filter_map(|s| s.window());
        let own: Vec<u32> = [c.number].into_iter().chain(sheets).collect();
        (own, c.known.clone())
    });
    let (own, known) = own.unwrap_or_else(|| {
        let known = window_numbers(pid).into_iter().map(|(n, _)| n);
        (window_number(pid).into_iter().collect(), known.collect())
    });
    let theirs = known.into_iter().chain(on_other_desktops(pid));
    let theirs = theirs.filter(|n| !own.contains(n)).collect();
    let focused = application(pid).and_then(|app| focused_window(&app)?.window());
    owners::begin(pid, own, theirs, focused, direct::in_front(pid));
    CHOICE.with_borrow_mut(|c| c.iter_mut().for_each(|c| c.shared = true));
    // Already here, as they may leave before the first step.
    remember_windows(pid);
}

/// The whole screen belongs to the agent from now on, so there is no window of the
/// user to stay away from. The one it works in now becomes the chosen one, which may
/// be a dialog that its steps have opened.
pub fn claim_chosen(pid: i32) {
    let Some(app) = application(pid) else {
        return;
    };
    let now = front_window(&app);
    let list = open_windows(&app);
    let mut known: Vec<u32> = list.iter().map(|(number, _)| *number).collect();
    known.extend(focused_window(&app).and_then(|w| w.window()));
    let number = now.as_ref().and_then(|w| w.window());
    // A sheet is not listed itself.
    let is_it = |(n, w): &(u32, Cf)| {
        Some(*n) == number || sheets(w).any(|s| number.is_some() && s.window() == number)
    };
    let found = list.into_iter().find(is_it);
    let found = found.or_else(|| Some((number?, now?)));
    CHOICE.with_borrow_mut(|choice| {
        let Some(choice) = choice.as_mut().filter(|c| c.pid == pid) else {
            return;
        };
        choice.shared = false;
        if let Some((number, window)) = found {
            if choice.number != number {
                choice.before = Some(std::mem::replace(&mut choice.window, window));
            }
            (choice.number, choice.known) = (number, known);
        }
    });
}

/// The title of a dialog that has to be finished before any other window of the
/// application reacts, if that is not the chosen one.
pub fn blocking_dialog(pid: i32) -> Option<String> {
    let window = focused_window(&application(pid)?)?;
    let modal = window.flag("AXModal") == Some(true)
        && window.string("AXRole").as_deref() == Some("AXWindow");
    if !modal || window.window() == window_number(pid) {
        return None;
    }
    window.filled("AXTitle").or(Some("(no title)".into()))
}

/// Stays with the window that is the front one now, even if the user goes to
/// another one of the same application.
pub fn choose_front(pid: i32) -> Option<Chosen> {
    let number = window_number(pid)?;
    let list = open_windows(&application(pid)?);
    let is_it = |(n, w): &(u32, Cf)| {
        // A sheet is not listed itself.
        *n == number || sheets(w).any(|s| s.window() == Some(number))
    };
    let chosen = choose(pid, list.iter().position(is_it)?);
    CHOICE.with_borrow_mut(|c| c.iter_mut().for_each(|c| c.unnamed = true));
    chosen
}

/// Puts the chosen window above all others. The keyboard does not move.
pub fn lift_chosen(pid: i32) {
    let current = application(pid).and_then(|app| newest(&mut open_windows(&app), pid));
    with_choice(Some(pid), |c| {
        if let Some(action) = Cf::text("AXRaise") {
            let window = current.as_ref().unwrap_or(&c.window);
            unsafe { AXUIElementPerformAction(window.0, action.0) };
        }
    });
}

/// Shows the windows of a hidden application again, without activating it.
pub fn unhide(pid: i32) {
    use objc2_app_kit::NSRunningApplication;
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid);
    if let Some(app) = app.filter(|app| app.isHidden()) {
        app.unhide();
    }
}

/// Whether the window can only be seen once the application or the window is shown.
pub fn is_out_of_sight(pid: i32) -> bool {
    use objc2_app_kit::NSRunningApplication;
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid);
    let window = application(pid).and_then(|app| front_window(&app));
    app.is_some_and(|app| app.isHidden())
        || window.is_some_and(|w| w.flag("AXMinimized") == Some(true))
}

/// Brings a minimized window back.
pub fn restore_chosen(pid: i32) {
    with_choice(Some(pid), |c| {
        if c.window.flag("AXMinimized") == Some(true) {
            c.window.set("AXMinimized", false);
        }
    });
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
    let is_closed = with_choice(Some(pid), |c| c.window.rect().is_none()) == Some(true);
    // The agent may have gone on in another one.
    if is_closed
        && application(pid)
            .and_then(|app| front_window(&app))
            .is_none()
    {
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
    let started = Instant::now();
    let passed = |ms| started.elapsed() > Duration::from_millis(ms);
    while !has_keys(pid) {
        if passed(1000) {
            return false;
        }
        // It may be one that never takes the keyboard.
        if passed(150) && floats(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Why that has failed. Mostly a dialog of the same application is in the way.
/// `named`: its title may be told.
pub fn what_blocks(pid: i32, named: bool) -> String {
    let title = application(pid)
        .and_then(|app| focused_window(&app))
        .filter(|w| w.window() != window_number(pid))
        .and_then(|w| w.string("AXTitle"))
        .filter(|t| named && !t.is_empty());
    match title {
        Some(title) => format!("The chosen window cannot come to the front, as \"{title}\" of the same application stays there. Finish or close that one first."),
        None => "The chosen window could not be brought to the front.".into(),
    }
}

/// Whether keys sent to the application reach the chosen window. Always true
/// when none was chosen.
pub fn has_keys(pid: i32) -> bool {
    if with_choice(Some(pid), |_| ()).is_none() {
        return true;
    }
    let (Some(app), Some(wanted)) = (application(pid), window_number(pid)) else {
        return false;
    };
    let element = app.get("AXFocusedUIElement").and_then(|e| e.window());
    let is_listed = |n: &u32| with_choice(Some(pid), |c| c.known.contains(n)) == Some(true);
    match element {
        Some(number) if number == wanted => true,
        Some(number) if is_listed(&number) => false,
        // The content of an open or save dialog has a hidden window of its own.
        _ => focused_window(&app).and_then(|w| w.window()) == Some(wanted),
    }
}

/// Whether something like a menu is open. Lists of suggestions look the same from here.
pub fn has_popup(pid: i32) -> bool {
    // The level of menus.
    let is_one = |w: &Listed| w.owner == i64::from(pid) && w.visible && w.level == 101;
    window_list(1 | 16, 0).iter().any(is_one)
}

/// Whether the chosen window stays above all normal ones, as notifications and
/// palettes do. Such a window can be used without having the keyboard.
pub fn floats(pid: i32) -> bool {
    let number = with_choice(Some(pid), |_| ()).and_then(|()| window_number(pid));
    number.is_some_and(|number| {
        let mut list = window_list(1 | 16, 0).into_iter();
        list.any(|w| w.number == i64::from(number) && w.visible && w.level > 0)
    })
}

/// The open windows of the application that have nothing to do with the one the
/// agent works in.
pub fn others(pid: i32) -> Vec<u32> {
    let list = application(pid).map(|app| open_windows(&app));
    let list = list.unwrap_or_default();
    let mut own: Vec<u32> = with_choice(Some(pid), |c| c.number).into_iter().collect();
    // The agent may have gone on in another one.
    if let Some(number) = window_number(pid) {
        let has_sheet = |w: &Cf| sheets(w).any(|s| s.window() == Some(number));
        let base = list.iter().find(|(_, w)| has_sheet(w)).map(|(n, _)| *n);
        own.extend(base.into_iter().chain([number]));
    }
    let known = with_choice(Some(pid), |c| c.known.clone())
        .unwrap_or_else(|| list.iter().map(|(n, _)| *n).collect());
    known.into_iter().filter(|n| !own.contains(n)).collect()
}

/// The windows of the application on other desktops, which Accessibility does
/// not list.
fn on_other_desktops(pid: i32) -> Vec<u32> {
    let here = window_list(1, 0);
    let is_here = |w: &Listed| here.iter().any(|h| h.number == w.number);
    let all = window_list(0, 0).into_iter();
    all.filter(|w| w.owner == i64::from(pid) && w.level == 0 && !is_here(w))
        .filter_map(|w| u32::try_from(w.number).ok())
        .filter(|n| direct::is_on_a_desktop(*n))
        .collect()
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
        None => "The application has no open window here. One on another desktop is not listed. To reach it, send do with \"front\": true, for which the user is asked.".into(),
    }
}

fn focused_window(app: &Cf) -> Option<Cf> {
    app.get("AXFocusedWindow")
        .or_else(|| app.get("AXMainWindow"))
}

fn seen(pid: i32, window: &Cf) -> Option<Seen> {
    Some(Seen {
        number: window.window()?,
        parent: window.get("AXParent").and_then(|p| p.window()),
        is_plain: window.string("AXSubrole").as_deref() == Some("AXStandardWindow")
            && window.flag("AXModal") != Some(true),
        in_front: direct::in_front(pid),
    })
}

/// The window, or its sheet, which has to be finished first.
fn with_sheet(window: &Cf) -> Cf {
    sheets(window).next().unwrap_or_else(|| window.again())
}

/// The chosen window, or the one the application itself considers the front.
fn front_window(app: &Cf) -> Option<Cf> {
    let focused = focused_window(app);
    let chosen = with_choice(app.pid(), |choice| {
        if choice.shared {
            return shared_window(app, choice, focused.as_ref());
        }
        // A dialog that has opened since then comes first.
        let is_new = |w: &Cf| w.window().is_some_and(|n| !choice.known.contains(&n));
        if let Some(new) = focused.as_ref().filter(|w| is_new(w)) {
            return Some(new.again());
        }
        let mut own = [Some(&choice.window), choice.before.as_ref()]
            .into_iter()
            .flatten();
        own.find(|w| w.rect().is_some()).map(with_sheet)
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

/// The window the agent has come to last, of those that are still open.
fn newest(list: &mut Vec<(u32, Cf)>, pid: i32) -> Option<Cf> {
    let mut own = owners::of_agent(pid).into_iter().rev();
    let at = own.find_map(|number| list.iter().position(|(n, _)| *n == number))?;
    Some(list.swap_remove(at).1)
}

/// Brings the window the agent works in to the front, for the user to see. False
/// when it is not found. Another window of the application, which may be the
/// user's, does not come instead.
pub fn come_to_agent(pid: i32) -> bool {
    let Some(app) = application(pid) else {
        return false;
    };
    unhide(pid);
    let mut list = open_windows(&app);
    // One on another desktop is not listed, but its number is known.
    let elsewhere = on_other_desktops(pid);
    let mut away = elsewhere.clone();
    if list.is_empty() {
        // A busy application does not answer, but macOS knows what is there.
        let here = window_list(1, 0).into_iter();
        let here = here.filter(|w| w.owner == i64::from(pid) && w.level == 0);
        away.extend(here.filter_map(|w| u32::try_from(w.number).ok()));
    }
    let listed: Vec<u32> = list.iter().map(|(n, _)| *n).collect();
    let Some(number) = latest(&owners::of_agent(pid), &listed, &away) else {
        return false;
    };
    let at = listed.iter().position(|n| *n == number);
    let mut number = number;
    let window = match at {
        Some(at) => Some(list.swap_remove(at).1),
        // Only raising it takes the user to another desktop. A sheet is not among
        // those that are remembered, but its window is.
        None if elsewhere.contains(&number) => {
            let Some((found, window)) = remembered_on(pid, &elsewhere) else {
                return false;
            };
            number = found;
            Some(window)
        }
        None => None,
    };
    if let Some(window) = &window {
        if window.flag("AXMinimized") == Some(true) {
            window.set("AXMinimized", false);
        }
    }
    // One that is there already keeps its focus, such as a sheet.
    if at.is_none() || !direct::in_front(pid) || focused_owner(pid) != Some(Owner::Agent) {
        direct::give_front(pid, number);
    }
    // This is also what takes them to another desktop.
    if let (Some(window), Some(action)) = (window, Cf::text("AXRaise")) {
        unsafe { AXUIElementPerformAction(window.0, action.0) };
    }
    true
}
/// A window for any thread. Accessibility may be asked from all of them.
struct Shared(Cf);
unsafe impl Send for Shared {}
/// The windows of the agent as they were last listed: application, number and
/// window. Once the user is on another desktop they are not listed any more.
static REMEMBERED: Mutex<Vec<(i32, u32, Shared)>> = Mutex::new(Vec::new());
fn remembered() -> MutexGuard<'static, Vec<(i32, u32, Shared)>> {
    REMEMBERED.lock().unwrap_or_else(|e| e.into_inner())
}
fn remember(pid: i32, number: u32, window: Cf) {
    let mut kept = remembered();
    kept.retain(|(of, n, _)| *of == pid && *n != number);
    kept.push((pid, number, Shared(window)));
}
/// Keeps the windows of the agent for when the user is on another desktop.
pub fn remember_windows(pid: i32) {
    let own = owners::of_agent(pid);
    let list = application(pid).map(|app| open_windows(&app));
    remembered().retain(|(of, number, _)| *of == pid && own.contains(number));
    for (number, window) in list.into_iter().flatten().filter(|(n, _)| own.contains(n)) {
        remember(pid, number, window);
    }
}
/// The newest window of the agent among these, which are not listed.
fn remembered_on(pid: i32, away: &[u32]) -> Option<(u32, Cf)> {
    let own = owners::of_agent(pid);
    let kept: Vec<(u32, Cf)> = {
        // Not held while the application is asked.
        let kept = remembered();
        let of_pid = kept.iter().filter(|(of, ..)| *of == pid);
        of_pid.map(|(_, n, w)| (*n, w.0.again())).collect()
    };
    let is_open = |n: u32| {
        let (_, window) = kept.iter().find(|(kept, _)| *kept == n)?;
        (away.contains(&n) && window.rect().is_some()).then(|| (n, window.again()))
    };
    own.into_iter().rev().find_map(is_open)
}
/// The newest window of the agent that is still open.
fn latest(own: &[u32], listed: &[u32], away: &[u32]) -> Option<u32> {
    let is_open = |n: &&u32| listed.contains(n) || away.contains(n);
    own.iter().rev().find(is_open).copied()
}

/// The title of a window that has opened meanwhile and may be the user's.
pub fn unclear(pid: i32) -> Option<String> {
    let number = owners::unclear(pid)?;
    let mut list = window_numbers(pid).into_iter();
    list.find(|(n, _)| *n == number).map(|(_, title)| title)
}

/// The window the agent has come to last while the user is in one of theirs. It
/// may be on another desktop. An older one must not take its input.
fn current(app: &Cf, choice: &Choice) -> Option<Cf> {
    let pid = choice.pid;
    let mut list = open_windows(app);
    let own = owners::of_agent(pid);
    let listed = |n: &u32| list.iter().any(|(number, _)| number == n);
    let is_newest_listed = own.last().is_some_and(listed);
    if !is_newest_listed && remembered().iter().any(|(_, n, _)| !listed(n)) {
        let newer = |n: u32| own.iter().rev().take_while(|o| !listed(o)).any(|o| *o == n);
        let away = on_other_desktops(pid).into_iter().filter(|n| newer(*n));
        if let Some((_, window)) = remembered_on(pid, &away.collect::<Vec<_>>()) {
            return Some(window);
        }
    }
    let there = || choice.window.rect().is_some();
    newest(&mut list, pid).or_else(|| there().then(|| choice.window.again()))
}

/// The window the agent works in, while the user may be in another one of the
/// same application.
fn shared_window(app: &Cf, choice: &Choice, focused: Option<&Cf>) -> Option<Cf> {
    let pid = choice.pid;
    let owner = focused.and_then(|w| owners::see(pid, seen(pid, w)?));
    let own = match focused.filter(|_| owner == Some(Owner::Agent)) {
        Some(window) => {
            // A sheet is not listed later either, so its window is kept by the steps.
            let is_window = window.string("AXRole").as_deref() == Some("AXWindow");
            if let Some(number) = window.window().filter(|_| is_window) {
                remember(pid, number, window.again());
            }
            Some(window.again())
        }
        None => current(app, choice),
    };
    let own = own.or_else(|| {
        // The window is closed, and the client has named none. The next one
        // follows, unless the user is there or has opened it meanwhile.
        let is_next = |n: &u32| choice.known.contains(n) && !direct::in_front(pid);
        let next = focused.filter(|_| choice.unnamed)?;
        next.window().filter(is_next)?;
        Some(next.again())
    })?;
    let window = with_sheet(&own);
    if let Some(number) = window.window() {
        owners::adopt(pid, number);
    }
    Some(window)
}

/// Whether that window was already open when the call began.
pub fn was_open(pid: i32, number: u32) -> bool {
    with_choice(Some(pid), |c| c.known.contains(&number)) == Some(true)
}

/// Whose window has the keyboard inside the application.
pub fn focused_owner(pid: i32) -> Option<Owner> {
    let window = focused_window(&application(pid)?)?;
    owners::see(pid, seen(pid, &window)?)
}

/// Finds the sheets of the agent's windows, which open without the keyboard
/// while the user is in another window of the application.
pub fn note_sheets(pid: i32) {
    let own = owners::of_agent(pid);
    let list = application(pid).map(|app| open_windows(&app));
    for (_, window) in list.into_iter().flatten().filter(|(n, _)| own.contains(n)) {
        for number in sheets(&window).filter_map(|s| s.window()) {
            owners::adopt(pid, number);
        }
    }
}

/// The title of the window that has the keyboard inside its application.
pub fn focused_title(pid: i32) -> Option<String> {
    focused_window(&application(pid)?)?.filled("AXTitle")
}

/// The application with the keyboard. Spotlight and the like take it without
/// coming to the front. Some applications do not answer.
pub fn focused_pid() -> Option<i32> {
    let system = Cf::owned(unsafe { AXUIElementCreateSystemWide() })?;
    system.get("AXFocusedApplication")?.pid()
}

/// Whether the application itself believes that it is the active one. `None`
/// when it does not answer.
pub fn believes_active(pid: i32) -> Option<bool> {
    application(pid)?.flag("AXFrontmost")
}

/// The window of the application that input at that point reaches, and where it
/// is. `None` when that is not the chosen one or something that belongs to it,
/// such as a popover.
pub fn reached_at(pid: i32, x: f64, y: f64) -> Option<(u32, (f64, f64))> {
    let holds =
        |[left, top, w, h]: [f64; 4]| (left..left + w).contains(&x) && (top..top + h).contains(&y);
    let mut list = window_list(1 | 16, 0).into_iter();
    let found = list.find(|w| w.owner == i64::from(pid) && w.visible && holds(w.bounds))?;
    let number = u32::try_from(found.number).ok()?;
    let current = window_number(pid);
    let is_other =
        (was_open(pid, number) || owners::owner(pid, number).is_some()) && current != Some(number);
    (!is_other).then_some((number, (found.bounds[0], found.bounds[1])))
}

/// The application that a window belongs to, and its level.
pub fn window_owner(number: isize) -> Option<(i32, i64)> {
    let number = u32::try_from(number).ok().filter(|n| *n != 0)?;
    // 8: only this window.
    let list = window_list(8, number);
    let found = list.first()?;
    Some((i32::try_from(found.owner).ok()?, found.level))
}

/// The normal windows on the screen, front to back.
fn normal_windows() -> impl Iterator<Item = Listed> {
    let list = window_list(1 | 16, 0).into_iter();
    list.filter(|w| w.level == 0 && w.visible)
}
/// The uppermost window of an application.
pub fn top_window(pid: i32) -> Option<u32> {
    let found = normal_windows().find(|w| w.owner == i64::from(pid))?;
    u32::try_from(found.number).ok()
}
/// Whether a window of `pid` lies above all those of `other`, if it has any.
pub fn is_above(pid: i32, other: i32) -> bool {
    let (pid, other) = (i64::from(pid), i64::from(other));
    let mut order = normal_windows().map(|w| w.owner);
    order.find(|w| *w == pid || *w == other) == Some(pid) && order.any(|w| w == other)
}
/// Brings the uppermost window of an application above all others. The keyboard
/// does not move.
pub fn raise_top(pid: i32) {
    let (Some(number), Some(app)) = (top_window(pid), application(pid)) else {
        return;
    };
    let window = open_windows(&app).into_iter().find(|(n, _)| *n == number);
    if let (Some((_, window)), Some(action)) = (window, Cf::text("AXRaise")) {
        unsafe { AXUIElementPerformAction(window.0, action.0) };
    }
}

/// Selects the row of a list at that point without a click. False when the list
/// does not take it.
pub fn select_row(pid: i32, x: f64, y: f64) -> bool {
    let Some(row) = around(pid, x, y, &["AXRow"]) else {
        return false;
    };
    row.set("AXSelected", true) && row.flag("AXSelected") == Some(true)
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

/// Points of the screens that no window covers, well apart from each other, and the
/// screen of each.
fn free_points() -> Vec<((f64, f64), Rect)> {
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
    let mut points: Vec<((f64, f64), Rect)> = Vec::new();
    for display in &displays[..count as usize] {
        let CGRect { origin, size } = objc2_core_graphics::CGDisplayBounds(*display);
        let (left, top, width, height) = (origin.x, origin.y, size.width, size.height);
        let screen = Rect {
            x: left,
            y: top,
            w: width,
            h: height,
        };
        // Below the menu bar.
        for row in 2..(height / STEP) as u32 {
            for column in 1..(width / STEP) as u32 {
                let x = left + STEP * f64::from(column);
                let y = top + STEP * f64::from(row);
                let room = free(x, y) && free(x + STEP / 2.0, y + STEP / 2.0);
                let apart = |(a, b): &(f64, f64)| (a - x).abs().max((b - y).abs()) > 300.0;
                if room && points.iter().all(|(p, _)| apart(p)) {
                    points.push(((x, y), screen));
                }
            }
        }
    }
    points
}

/// Where a window has to stand to show at a point, with as much of it as possible on the
/// screen. Any part of it may be the one that shows.
fn showing_at((x, y): (f64, f64), window: &Rect, screen: &Rect) -> (f64, f64) {
    let start =
        |at: f64, size: f64, from: f64, all: f64| (at - 12.0).min(from + all - size).max(from);
    (
        start(x, window.w, screen.x, screen.w),
        start(y, window.h, screen.y, screen.h),
    )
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
/// Their order does not change. `None` when there is no such place. `whole`: as much of
/// it as possible stays on the screen, as no application tells what is at a point
/// outside of that.
pub fn glimpse(pid: i32, whole: bool) -> Option<Glimpse> {
    let window = front_window(&application(pid)?)?;
    let rect = window.rect()?;
    let home = (rect.x, rect.y);
    let now = home;
    let mut glimpse = Glimpse { window, home, now };
    for ((x, y), screen) in free_points().into_iter().take(4) {
        let (x, y) = match whole {
            true => showing_at((x, y), &rect, &screen),
            false => (x - 12.0, y - 12.0),
        };
        if !glimpse.window.move_to(x, y) {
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

/// Waits until the window stands where it says. Measured: Chrome glides back after a
/// glimpse for 0.25 s and tells the end of that at once, but the places in its page are
/// those on the way.
pub fn wait_for_rest(pid: i32) {
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        let (Some(number), Some(told)) = (window_number(pid), window_rect(pid)) else {
            return;
        };
        let list = window_list(1 | 16, 0);
        // One that is not on the screen does not move.
        let Some(window) = list.iter().find(|w| w.number == i64::from(number)) else {
            return;
        };
        let [x, y, ..] = window.bounds;
        if (x - told.x).abs() < 0.5 && (y - told.y).abs() < 0.5 {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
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

struct Listed {
    owner: i64,
    level: i64,
    number: i64,
    visible: bool,
    bounds: [f64; 4],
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

/// The element at the point or around it that has one of these roles.
fn around(pid: i32, x: f64, y: f64, roles: &[&str]) -> Option<Cf> {
    let mut node = inside(pid, window_number(pid), x, y)?.element;
    for _ in 0..8 {
        if roles.contains(&node.string("AXRole")?.as_str()) {
            return Some(node);
        }
        node = node.get("AXParent")?;
    }
    None
}

/// The whole row of a list at that point.
pub fn row_rect(pid: i32, x: f64, y: f64) -> Option<Rect> {
    around(pid, x, y, &["AXRow"])?.rect()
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

/// A menu or an item in one.
pub trait Item: Sized {
    fn title(&self) -> String;
    /// How it is listed. `None`: a line between others.
    fn shown(&self) -> Option<String>;
    fn items(&self) -> Vec<Self>;
}
impl Item for Cf {
    fn title(&self) -> String {
        self.string("AXTitle").unwrap_or_default()
    }
    fn shown(&self) -> Option<String> {
        let name = self.filled("AXTitle")?;
        let off = self.flag("AXEnabled") == Some(false);
        Some(if off {
            format!("{name} (disabled)")
        } else {
            name
        })
    }
    fn items(&self) -> Vec<Self> {
        let mut inner = self.children().into_iter();
        let menu = inner.find(|c| c.string("AXRole").as_deref() == Some("AXMenu"));
        menu.map(|m| m.children()).unwrap_or_default()
    }
}

const MENU_LIST: &str = "That is a menu. It has: ";
const NO_ITEM: &str = "No menu item is named ";
/// Whether `item_at` has told what a menu holds, or that something is not in it.
pub fn is_menu_told(answer: &str) -> bool {
    answer.starts_with(MENU_LIST) || answer.starts_with(NO_ITEM)
}

/// An item by its path. `items`: the menus without the Apple menu. With `private`
/// the menus of Chrome that hold titles of pages are not listed.
pub fn item_at<T: Item>(mut items: Vec<T>, path: &[String], private: bool) -> Result<T, String> {
    let plain = |name: &str| {
        let name = name.trim().trim_end_matches('…').trim_end_matches("...");
        name.trim().to_lowercase()
    };
    let list = |items: &[T]| {
        let names = items.iter().filter_map(Item::shown);
        names.collect::<Vec<_>>().join(", ")
    };
    let count = items.len() + 1;
    let mut found: Option<T> = None;
    let mut unlisted = false;
    for name in path {
        if found.is_some() && items.is_empty() {
            if unlisted {
                return Err(window::PRIVATE_MENU.into());
            }
            return Err(format!("\"{name}\" is not in a submenu."));
        }
        let at = items
            .iter()
            .position(|i| plain(&i.title()) == plain(name))
            .ok_or_else(|| match unlisted {
                true => window::PRIVATE_MENU.into(),
                false => format!("{NO_ITEM}\"{name}\". There are: {}.", list(&items)),
            })?;
        if found.is_none() {
            unlisted = private && window::is_private_menu(at + 1, count);
        }
        let item = items.swap_remove(at);
        // Services belong to other applications.
        if ["services", "servisler", "hizmetler"].contains(&plain(name).as_str()) {
            return Err("Services are not available to these tools.".into());
        }
        items = item.items();
        found = Some(item);
    }
    let item = found.ok_or("Name a menu and an item.")?;
    if !items.is_empty() || path.len() < 2 {
        if unlisted {
            return Err(window::PRIVATE_MENU.into());
        }
        return Err(format!("{MENU_LIST}{}.", list(&items)));
    }
    Ok(item)
}

/// An item of the menu bar by its path, such as File, Save. No menu opens.
/// `private`: see `item_at`.
pub fn menu_item(pid: i32, path: &[String], private: bool) -> Result<Control, String> {
    let app = application(pid).ok_or("That application cannot be read.")?;
    let bar = app
        .get("AXMenuBar")
        .ok_or("The application has no menu bar.")?;
    // The first one is the Apple menu, which does not belong to it.
    let items = bar.children().into_iter().skip(1).collect();
    let item = item_at(items, path, private)?;
    Ok(Control {
        role: "MenuItem",
        name: item.name(),
        enabled: item.flag("AXEnabled").unwrap_or(true),
        value: None,
        tool: false,
        is_file: false,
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

/// The addresses of the pages in the window of Chrome that this call works with,
/// and whether a question is open there.
pub fn page_view(pid: i32) -> View {
    let Some(app) = application(pid) else {
        return View::default();
    };
    let Some(front) = front_window(&app) else {
        return View::default();
    };
    let parent = sheet_parent(&front);
    let number = parent.as_ref().unwrap_or(&front).window();
    // A question is a window of its own as well, see `is_question`.
    let others = open_windows(&app).into_iter().map(|(_, w)| w);
    let others = others.filter(|w| w.window() != number).collect();
    window::view_of(front, parent, others, || {
        let chosen = with_choice(Some(pid), |c| c.window.again());
        let behind = chosen.or_else(|| app.get("AXMainWindow"));
        behind.filter(|w| w.window() != number && w.rect().is_some())
    })
}

/// The window that a sheet lies over.
fn sheet_parent<N: Node>(window: &N) -> Option<N> {
    let is_sheet = window.role() == "AXSheet";
    is_sheet.then(|| window.outer()).flatten()
}
/// The panel for files, if that is the front window.
fn panel_in_front(app: &Cf) -> Option<Cf> {
    front_window(app).filter(|w| part_of_panel(w) == Some(Part::Itself))
}
pub fn panel_number(pid: i32) -> Option<u32> {
    panel_in_front(&application(pid)?)?.window()
}
fn part_of_panel(window: &impl Node) -> Option<Part> {
    window::part_of_panel(window, sheet_parent(window).as_ref())
}
/// Measured: at every point of a panel for files Accessibility only finds the panel
/// itself. This goes on to the innermost element there.
fn within_panel(found: Cf, x: f64, y: f64) -> Cf {
    if !is_window(&found.role()) || part_of_panel(&found).is_none() {
        return found;
    }
    let mut at = found;
    for _ in 0..30 {
        let inner = match &*at.role() {
            role if is_list_of_rows(role) => at.elements("AXVisibleRows"),
            _ => at.children(),
        };
        // Measured: the part with the files says that it reaches below the one at the
        // side.
        let inner = inner.into_iter().filter_map(|c| {
            let rect = c.rect().filter(|r| r.contains((x, y)))?;
            Some((rect.w * rect.h, c))
        });
        match inner.min_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((_, next)) => at = next,
            None => break,
        }
    }
    at
}
/// The row of a file or folder around something in a panel.
fn row_around(node: &Cf) -> Option<Cf> {
    let mut at = node.again();
    for _ in 0..8 {
        match &*at.role() {
            "AXRow" => return Some(at),
            role if is_window(role) => return None,
            _ => at = at.get("AXParent")?,
        }
    }
    None
}
/// The name of the file in a row of a list. It is in the first cell, behind the picture.
fn file_in(row: &Cf) -> Option<(String, Cf)> {
    let cell = row.children().into_iter().next()?;
    let mut inner = cell.children().into_iter().rev();
    inner.find_map(|n| Some((visible(&n.filled("AXFilename")?), n)))
}
/// More are not looked at.
const MOST_ROWS: isize = 100_000;
/// What a name was found to stand for.
pub struct Meant {
    pub name: String,
    /// The name of the file, if it is one.
    pub file: Option<String>,
    pub control: Control,
}
impl Meant {
    /// A list that has changed may have another file there.
    pub fn is_still(&self) -> bool {
        let now = || self.control.element.filled("AXFilename");
        self.file.is_none() || now().map(|n| visible(&n)) == self.file
    }
}
/// A file in a list.
pub struct File {
    pub name: String,
    row: Cf,
    field: Cf,
}
impl File {
    pub fn is_in_view(&self) -> bool {
        !self.field.is_clipped()
    }
    /// Scrolls to it.
    pub fn show(&self) -> bool {
        self.row.reveal()
    }
    pub fn meant(self, name: &str) -> Meant {
        Meant {
            name: name.into(),
            file: Some(self.name),
            control: Control {
                role: "TextField",
                name: String::new(),
                enabled: true,
                value: None,
                tool: false,
                is_file: true,
                element: self.field,
            },
        }
    }
}
/// The files in the lists of the window, also those that are not in view and so not read,
/// and whether these are all. Measured: 3 s for 1100 of them. `is_enough` is asked with
/// each name.
pub fn files(
    pid: i32,
    is_enough: impl Fn(&str) -> Result<bool, String>,
) -> Result<(Vec<File>, bool), String> {
    const LONGEST: Duration = Duration::from_secs(12);
    let started = Instant::now();
    let window = application(pid).and_then(|app| front_window(&app));
    let mut queue: VecDeque<Cf> = window.into_iter().collect();
    let mut files = Vec::new();
    for _ in 0..600 {
        let Some(node) = queue.pop_front() else { break };
        if !is_list_of_rows(&node.role()) {
            queue.extend(node.children());
            continue;
        }
        for row in node.elements_up_to("AXRows", MOST_ROWS) {
            // Every question to the application counts here.
            let file = file_in(&row);
            let is_last = is_enough(file.as_ref().map_or("", |(name, _)| name))?;
            files.extend(file.map(|(name, field)| File { name, row, field }));
            if is_last {
                return Ok((files, true));
            }
            if started.elapsed() > LONGEST {
                return Ok((files, false));
            }
        }
    }
    Ok((files, true))
}
/// Scrolls what is at that point of a panel for files. `None`: that is not in front.
pub fn scroll_in_panel(pid: i32, at: (f64, f64), lines: i32) -> Option<Result<(), String>> {
    /// As high as a row.
    const LINE: f64 = 20.0;
    let node = inside(pid, Some(panel_number(pid)?), at.0, at.1);
    let moved = node.and_then(|n| n.element.scroll_bar(|_| f64::from(lines) * LINE));
    let nothing = "There is nothing to scroll at that point of the window for files.";
    Some(moved.ok_or(nothing.into()))
}
/// What tells the address in such a row, and that.
fn item_within(row: &Cf) -> Option<(Cf, String)> {
    let mut queue = VecDeque::from([row.again()]);
    for _ in 0..12 {
        let node = queue.pop_front()?;
        if let Some(address) = node.get("AXURL") {
            return Some((node, address.to_file_address()?));
        }
        queue.extend(node.children());
    }
    None
}
/// Does in a panel for files what clicks there would. Measured: input does not reach a
/// panel behind other windows, but Accessibility selects, presses and opens there. Its
/// answers say nothing, as the panel may be gone before it can give them. `named`: what
/// may be opened.
pub fn act_in_panel(pid: i32, at: (f64, f64), count: i64, named: &Picked) -> Result<(), String> {
    const NOWHERE: &str =
        "That point of the window for files could not be clicked. Press what is there by name.";
    let control = inside(pid, window_number(pid), at.0, at.1).ok_or(NOWHERE)?;
    let perform = |node: &Cf, action: &str| {
        let action = Cf::text(action);
        let sent = action.map(|a| unsafe { AXUIElementPerformAction(node.0, a.0) });
        sent.is_some()
    };
    if control.role == "Button" {
        let sent = control.enabled && perform(&control.element, "AXPress");
        return sent.then_some(()).ok_or(NOWHERE.into());
    }
    if count == 1 {
        let sent = select_row(pid, at.0, at.1);
        return sent.then_some(()).ok_or(NOWHERE.into());
    }
    // What opens has to be what is chosen, and that what the user was asked about.
    let row = row_around(&control.element).ok_or(NOWHERE)?;
    row.set("AXSelected", true);
    for _ in 0..10 {
        let item = item_within(&row).filter(|(_, address)| {
            Picked::of(&[Some(address.clone())]) == *named && chosen_files(pid) == *named
        });
        if let Some((item, _)) = item {
            perform(&item, "AXOpen");
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    Err(window::OTHER_FILES.into())
}
/// Where an alias of the Finder leads. `None`: it is none. `Some(None)`: that could not
/// be found out.
pub fn alias_target(path: &str) -> Option<Option<String>> {
    // Neither a question nor another disk: 1 << 8 and 1 << 9.
    const QUIET: usize = 0x300;
    let address = Cf::text(url::Url::from_file_path(path).ok()?.as_str())?;
    let none = ptr::null();
    let link = Cf::owned(unsafe { CFURLCreateWithString(none, address.0, none) })?;
    let mut is_alias = none;
    let told = unsafe {
        CFURLCopyResourcePropertyForKey(
            link.0,
            kCFURLIsAliasFileKey,
            &mut is_alias,
            ptr::null_mut(),
        )
    };
    let is_alias = (told != 0).then(|| Cf::owned(is_alias)).flatten();
    if unsafe { CFBooleanGetValue(is_alias?.0) } == 0 {
        return None;
    }
    let target = || {
        let data =
            Cf::owned(unsafe { CFURLCreateBookmarkDataFromFile(none, link.0, ptr::null_mut()) })?;
        let mut is_old = 0;
        let found = Cf::owned(unsafe {
            CFURLCreateByResolvingBookmarkData(
                none,
                data.0,
                QUIET,
                none,
                none,
                &mut is_old,
                ptr::null_mut(),
            )
        })?;
        let found = url::Url::parse(&found.to_file_address()?).ok()?;
        found
            .to_file_path()
            .ok()?
            .into_os_string()
            .into_string()
            .ok()
    };
    Some(target())
}
/// What is chosen in the panel for files in front.
pub fn chosen_files(pid: i32) -> Picked {
    let panel = application(pid).and_then(|app| front_window(&app));
    let Some(panel) = panel.filter(window::is_panel) else {
        return Picked::Unknown;
    };
    let is_save = panel.identifier() == "save-panel";
    let (mut addresses, mut name, mut folder) = (Vec::new(), None, None);
    let mut queue = VecDeque::from([panel]);
    for _ in 0..600 {
        let Some(node) = queue.pop_front() else {
            return match (is_save, name.zip(folder)) {
                (false, _) => Picked::of(&addresses),
                (true, Some((name, folder))) => Picked::Save(name, folder),
                (true, None) => Picked::Unknown,
            };
        };
        let role = node.role();
        match (&*role, &*node.identifier()) {
            ("AXTextField", "saveAsNameTextField") => name = Some(node.text()),
            ("AXPopUpButton", "where popup") => folder = Some(node.text()),
            // The one at the side is no list of files.
            ("AXOutline", id) if id != "ListView" => {}
            ("AXOutline" | "AXTable" | "AXList" | "AXGrid" | "AXCollection", _) => {
                let mut chosen = node.elements("AXSelectedRows");
                if chosen.is_empty() {
                    chosen = node.elements("AXSelectedChildren");
                }
                addresses.extend(chosen.iter().map(|row| Some(item_within(row)?.1)));
            }
            _ => queue.extend(node.children()),
        }
    }
    Picked::Unknown
}
/// Whether the nearest window around something is a panel for files, see `describe`.
fn in_panel(node: &Cf) -> bool {
    let mut at = Some(node.again());
    for _ in 0..DEEPEST {
        let Some(node) = at else { break };
        if is_window(&node.role()) {
            return part_of_panel(&node).is_some();
        }
        at = node.get("AXParent");
    }
    false
}
fn is_list_of_rows(role: &str) -> bool {
    matches!(role, "AXOutline" | "AXTable")
}
fn is_window(role: &str) -> bool {
    matches!(role, "AXWindow" | "AXSheet" | "AXApplication")
}
/// Pages nest deeply.
const DEEPEST: usize = 300;

/// What it is and everything around it that matters for a page. `places`: also where
/// that is.
pub fn describe<N: Node>(node: N, places: bool) -> Element {
    let role = node.role();
    let is_text = window::is_field(&role);
    let subrole = match is_text {
        true => node.subrole(),
        false => String::new(),
    };
    let (mut in_toolbar, mut in_panel) = (false, false);
    let mut element = Element {
        name: node.name(),
        text: is_text.then(|| node.text()),
        place: places.then(|| node.place()).flatten(),
        role,
        ..Element::default()
    };
    let mut around = window::Around::default();
    let first = node.clone();
    let mut at = Some(node);
    for _ in 0..DEEPEST {
        let Some(node) = at else { break };
        let role = node.role();
        around.add(&role, || node.address());
        // What a page draws as one is left behind with the page itself.
        element.in_dialog |= around.is_empty() && window::is_question(&node, &role);
        match &*role {
            "AXWebArea" => {
                (element.in_list, element.is_bookmark) = (false, false);
                element.in_dialog = false;
                if places {
                    element.page = node.place();
                }
            }
            "AXList" => element.in_list = true,
            "AXToolbar" => {
                in_toolbar = true;
                element.is_bookmark = !is_text && window::holds_bookmarks(&node);
            }
            role if is_window(role) => {
                element.is_whole = true;
                // What a page draws as one is in a page.
                element.panel = around.is_empty().then(|| part_of_panel(&node)).flatten();
                in_panel = is_text && element.panel.is_some();
                element.in_list &= element.panel.is_none();
                element.chooses = element.panel == Some(Part::Itself)
                    && element.role == "AXButton"
                    && (first
                        .told_identifier()
                        .is_none_or(|name| name == "OKButton")
                        || first.is_default_in(&node));
                break;
            }
            _ => {}
        }
        at = node.outer();
    }
    (element.around, element.outside) = around.addresses();
    element.is_other = is_text && window::is_other_field(&subrole, in_toolbar, in_panel);
    element
}
/// What has the keyboard inside an application.
pub fn focused_element(pid: i32) -> Option<Element> {
    let node = application(pid)?.get("AXFocusedUIElement")?;
    Some(describe(node, false))
}
/// What `number` has at a point of the screen. `None` when that is in another
/// window of the application.
pub fn element_at(pid: i32, number: Option<u32>, x: f64, y: f64) -> Option<Element> {
    let node = found_at(&application(pid)?, (x, y), |n| n == number)?;
    let mut element = describe(node.again(), true);
    if element.panel.is_some() {
        element.item = row_around(&node).and_then(|row| Some(item_within(&row)?.1));
    }
    Some(element)
}

/// Whether a name surely means the address bar of the window. It looks into no page.
pub fn means_bar(pid: i32, name: &str) -> bool {
    let window = application(pid).and_then(|app| front_window(&app));
    // A panel for files has none, but may list many files as fields.
    let window = window.filter(|w| part_of_panel(w).is_none());
    let mut queue: VecDeque<Cf> = window.into_iter().collect();
    let mut fields = Vec::new();
    // As much as `page_view` looks through.
    for _ in 0..600 {
        let Some(node) = queue.pop_front() else {
            return window::means_bar(&fields, name);
        };
        let role = node.role();
        if window::is_field(&role) {
            fields.push((node.name(), describe(node, false).is_address_bar()));
        } else if !matches!(&*role, "AXWebArea" | "AXTabGroup" | "AXList") {
            queue.extend(node.children());
        }
    }
    false
}

/// Where the pages are, and the frames that may not be used. `closed`: see `Areas::of`.
pub fn page_areas(pid: i32, pages: Pages, closed: bool) -> Result<Areas, String> {
    let window = application(pid).and_then(|app| front_window(&app));
    let window = window.ok_or_else(|| no_window(pid))?;
    if part_of_panel(&window).is_some() {
        // There is no page in it.
        return Ok(Areas {
            is_all: true,
            ..Areas::default()
        });
    }
    Areas::of(window, pages, closed, Duration::from_millis(1500))
}

/// Reads the front window of one application without bringing it forward. `pages`:
/// it is one of Chrome, and nothing is read of a page that may not be used.
pub fn read_window(pid: i32, limit: Duration, pages: Option<Pages>) -> Result<Window, String> {
    let Some(pages) = pages else {
        return read_once(pid, limit, None);
    };
    // While another page opens there is none for a moment.
    let until = Instant::now() + Duration::from_millis(700);
    loop {
        match read_once(pid, limit, Some(Filter::new(pages))) {
            Err(e) if e == window::NO_ADDRESS && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(40));
            }
            result => return result,
        }
    }
}

fn read_once(pid: i32, limit: Duration, mut filter: Option<Filter<Cf>>) -> Result<Window, String> {
    if !is_trusted() {
        return Err("Cursorious has no Accessibility permission. Turn it on in System Settings > Privacy & Security > Accessibility.".into());
    }
    let app = application(pid).ok_or("That application cannot be read.")?;
    let window = front_window(&app).ok_or_else(|| no_window(pid))?;
    let rect = window.rect().ok_or("The window has no position.")?;
    let mut title = window.string("AXTitle").unwrap_or_default();
    if let Some(filter) = &mut filter {
        filter.needs_page = window::needs_page(&window);
        filter.in_panel = part_of_panel(&window).is_some();
    }
    let (mut tabs, mut own_texts) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let (mut controls, mut texts, mut areas) = (Vec::new(), Vec::new(), Vec::new());
    let (mut cells, mut url) = (Vec::new(), None);
    let mut text_elements = Vec::new();
    let mut queue = VecDeque::from([(window, 0, "", (false, false), Within::Chrome)]);
    let mut visited = 0;
    let (mut rows_left_out, mut long_lists) = (0, Vec::new());
    let is_panel = filter.as_ref().is_some_and(|f| f.in_panel);
    let mut complete = true;
    // Something may not have been entered.
    let mut is_cut = false;
    let mut cut = false;
    // What of a PDF comes last: the small pictures of its sheets, as those of a long one
    // would leave no room for the text, and the sheets before the one in view.
    let mut later = VecDeque::new();
    let (mut sheets, mut is_part) = (None::<window::Sheets>, false);
    let mut is_split = false;
    loop {
        let (next, is_late) = match queue.pop_front() {
            Some(next) => (next, false),
            None => match later.pop_front() {
                Some(next) => (next, true),
                None => break,
            },
        };
        let (node, depth, parent, (tool, marks), at) = next;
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
            is_cut = !is_late;
            cut = !is_late && at != Within::Paper;
            is_part |=
                at == Within::Paper || queue.iter().chain(&later).any(|n| n.4 == Within::Paper);
            complete = false;
            break;
        }
        // Nothing more of the paper would be told.
        if at == Within::Paper && texts.len() >= 500 {
            is_part = true;
            complete = false;
            continue;
        }
        let role = node.string("AXRole").unwrap_or_default();
        let (node, at) = match &mut filter {
            Some(filter) => match filter.enter(node, &role, at) {
                Ok(entered) => entered,
                Err(()) => continue,
            },
            None => (node, at),
        };
        // Chrome names tabs after their pages, and other things after tabs.
        let hides = filter.is_some() && !at.is_page();
        // Those of its bookmarks bar are private as well.
        let marks = marks || hides && role == "AXToolbar" && window::holds_bookmarks(&node);
        if role == "AXWebArea" && url.is_none() {
            url = node.get("AXURL").and_then(|u| u.to_text());
        }
        if role == "AXSecureTextField"
            || (role == "AXTextField"
                && node.string("AXSubrole").as_deref() == Some("AXSecureTextField"))
        {
            continue;
        }
        // Labels beside the address bar complete what it holds.
        if role == "AXStaticText" && hides && tool && !marks && !in_panel(&node) {
            continue;
        }
        let mut is_text = false;
        if role == "AXStaticText" && texts.len() < 500 {
            let text = node.filled("AXValue").or_else(|| node.filled("AXTitle"));
            if let Some(mut text) = text.map(|t| visible(&t)).filter(|t| !t.is_empty()) {
                if marks {
                    text = window::BOOKMARK.into();
                } else if hides {
                    own_texts.push(texts.len());
                }
                texts.push((text, node.rect()));
                is_text = true;
            }
        }
        if role == "AXGroup" && areas.len() < 40 && !hides {
            let name = node.name();
            if !name.is_empty() {
                areas.push((name, node.rect()));
            }
        }
        if depth < 45 {
            let parent = if role == "AXTable" { "table" } else { "" };
            let tool = tool || role == "AXToolbar";
            // Chrome's own lists are read as they are, except for those of a panel.
            let is_list = is_list_of_rows(&role) && (is_panel || filter.is_none());
            let (children, left_out) = match is_list {
                true => node.rows_to_read(&role, is_panel),
                false => (node.children(), 0),
            };
            rows_left_out += left_out;
            if left_out > 0 {
                long_lists.push(node.again());
            }
            if at == Within::Paper && sheets.is_none() {
                sheets = window::Sheets::of(&node.name(), &children);
            }
            let last = match &sheets {
                Some(sheets) if at == Within::Paper && !is_split => {
                    is_split = true;
                    sheets.later()
                }
                _ => 0..0,
            };
            let children = children
                .into_iter()
                .map(|c| (c, depth + 1, parent, (tool, marks), at));
            if at == Within::Viewer && role == "AXTabGroup" {
                later.extend(children);
            } else if at == Within::Paper {
                // One sheet after the other, or a long PDF would have only sheets and no text.
                let (late, now): (Vec<_>, Vec<_>) =
                    children.enumerate().partition(|(i, _)| last.contains(i));
                for (_, child) in now.into_iter().rev() {
                    queue.push_front(child);
                }
                for (_, child) in late.into_iter().rev() {
                    later.push_front(child);
                }
            } else {
                queue.extend(children);
            }
        } else {
            is_cut = true;
            complete = false;
        }
        if texts.len() >= 500 || areas.len() >= 40 {
            complete = false;
        }
        if is_text {
            text_elements.push(node);
        } else if let Some(role) = role_name(&role) {
            let mut name = node.name();
            // Not measured: Chrome calls it a tab itself, and
            // ax_platform_node_cocoa.mm makes a radio button of that.
            if marks && !name.is_empty() {
                name = window::BOOKMARK.into();
            } else if hides && role == "RadioButton" && !name.is_empty() {
                tabs.push(std::mem::replace(&mut name, window::HIDDEN.into()));
            }
            if hides && role == "TextField" && name.is_empty() {
                // The files of a panel are fields, as they can be renamed elsewhere.
                let is_file = filter.as_ref().is_some_and(|f| f.in_panel);
                if let Some(file) = node.filled("AXFilename").filter(|_| is_file) {
                    own_texts.push(texts.len());
                    texts.push((visible(&file), node.rect()));
                    text_elements.push(node);
                    continue;
                }
            }
            let is_file = role == "TextField" && name.is_empty() && !hides;
            controls.push(Control {
                role,
                is_file: is_file && node.filled("AXFilename").is_some(),
                name,
                enabled: node.flag("AXEnabled").unwrap_or(true),
                value: match hides {
                    // By the same rule as `fill`.
                    true => window::told(node.value(role), &node.role(), || {
                        describe(node.again(), false).is_other
                    }),
                    false => node.value(role),
                },
                tool,
                element: node,
            });
        }
    }
    cells.sort_by(|a, b| a.at.cmp(&b.at));
    for node in filter.iter().flat_map(Filter::told) {
        if let Some(text) = node.filled("AXValue").map(|t| visible(&t)) {
            own_texts.push(texts.len());
            texts.push((text, node.rect()));
            text_elements.push(node);
        }
    }
    // Resting the pointer on a tab shows its title once more.
    for i in own_texts {
        let text: &mut String = &mut texts[i].0;
        if tabs.iter().any(|tab| window::is_of_tab(text, tab)) {
            *text = window::HIDDEN.into();
        }
    }
    let (mut frames, mut asks, mut new_tab) = (Vec::new(), false, false);
    let mut unfinished = false;
    if let Some(filter) = filter {
        if let Some(problem) = filter.problem() {
            return Err(problem);
        }
        if filter.needs_page && filter.is_empty() {
            if !filter.asks() {
                return Err(window::NO_ADDRESS.into());
            }
            // It is that of its page.
            title = window::HIDDEN.into();
        }
        (asks, new_tab) = (filter.asks(), filter.new_tab);
        unfinished = filter.is_unfinished(is_cut);
        frames.extend(filter.frames.into_iter().map(|(site, _)| site));
    }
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
        rows_left_out,
        long_lists,
        meant: None,
        cut,
        // Of another list what is left out is not in view, so nothing at a point is missing.
        complete: complete && !(is_panel && rows_left_out > 0),
        frames,
        asks,
        unfinished,
        // Chrome may not have described all of them yet.
        pdf: sheets.map(|s| (s.total, is_part || s.count < s.total)),
        new_tab,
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
    fn the_newest_open_window_of_the_agent_comes() {
        // 3 has been closed, 2 is on another desktop.
        assert_eq!(latest(&[1, 2, 3], &[1, 9], &[2]), Some(2));
        assert_eq!(latest(&[1, 2], &[1, 2, 9], &[]), Some(2));
        // 9 is of the user.
        assert_eq!(latest(&[3], &[9], &[]), None);
    }
    #[test]
    fn a_covered_window_stays_on_the_screen_while_a_bit_of_it_shows() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let (window, screen) = (
            rect(60.0, 120.0, 900.0, 650.0),
            rect(0.0, 0.0, 1496.0, 967.0),
        );
        // Measured: free was a strip at the lower end, where most of the page was below the
        // screen and no point in it could be checked.
        for free in [
            (24.0, 848.0),
            (1450.0, 848.0),
            (24.0, 48.0),
            (1450.0, 48.0),
            (744.0, 480.0),
        ] {
            let (x, y) = showing_at(free, &window, &screen);
            let now = rect(x, y, window.w, window.h);
            assert!(now.contains(free), "{free:?}");
            assert_eq!(now.common(&screen), Some(now), "{free:?}");
        }
        // As before where there is room, also on a screen left of the first one.
        assert_eq!(showing_at((24.0, 48.0), &window, &screen), (12.0, 36.0));
        let left = rect(-1920.0, 0.0, 1920.0, 1080.0);
        assert_eq!(showing_at((-1896.0, 48.0), &window, &left), (-1908.0, 36.0));
        // One that is larger than the screen shows as much as it can.
        let large = rect(0.0, 0.0, 1600.0, 900.0);
        assert_eq!(showing_at((24.0, 48.0), &large, &screen), (0.0, 36.0));
        // Free is a place in the middle, and the window nearly as large as the screen.
        let large = rect(0.0, 0.0, 1400.0, 900.0);
        assert_eq!(showing_at((744.0, 48.0), &large, &screen), (96.0, 36.0));
    }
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
    fn a_scroll_bar_goes_where_a_row_is_in_view() {
        // Measured: a list of 1200 files, scrolled to its beginning.
        let view = Rect {
            x: 570.0,
            y: 302.0,
            w: 670.0,
            h: 318.0,
        };
        let list = |y| Rect {
            x: 569.0,
            y,
            w: 655.0,
            h: 24037.0,
        };
        let share = |y, down| share_of(&list(y), &view, down).unwrap();
        assert_eq!(share(302.0, 0.0), 0.0);
        let far = share(302.0, 20000.0);
        assert!((far - 20000.0 / 23719.0).abs() < 1e-9);
        // The same place from further down, as the list has moved up by then.
        assert!((share(302.0 - 15000.0, 5000.0) - far).abs() < 1e-9);
        // Rows at both ends cannot be in the middle.
        assert_eq!((share(302.0, -150.0), share(302.0, 24000.0)), (0.0, 1.0));
        // All of it is in view.
        assert_eq!(share_of(&view, &view, 20.0), None);
    }
    #[test]
    fn direction_marks_are_removed() {
        assert_eq!(visible("\u{200E}63 "), "63");
    }
}
