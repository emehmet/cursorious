//! Cursorious: quick hands for AI agents on macOS.
#[cfg(not(target_os = "macos"))]
compile_error!("Cursorious runs on macOS only.");

mod ax;
mod chrome;
mod consent;
mod cover;
mod cursor;
mod direct;
mod guard;
mod hands;
mod history;
mod image;
mod keys;
mod launch;
mod lock;
mod mouse;
mod notes;
mod owners;
mod policy;
mod presence;
mod server;
mod setup;
mod show;
mod stop;
mod tap;

use objc2::{
    define_class, msg_send, rc::Retained, runtime::AnyObject, sel, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSImage, NSMenu, NSMenuItem, NSStatusBar,
};
use objc2_core_graphics::{CGEvent, CGEventField};
use objc2_foundation::{ns_string, NSActivityOptions, NSLocale, NSObject, NSProcessInfo, NSString};
use std::{ptr::NonNull, sync::OnceLock};

pub const BUNDLE_ID: &str = "io.github.emehmet.cursorious";

/// Questions appear in Turkish on a Turkish system, otherwise in English.
pub fn turkish() -> bool {
    static TURKISH: OnceLock<bool> = OnceLock::new();
    *TURKISH.get_or_init(|| {
        NSLocale::preferredLanguages()
            .iter()
            .next()
            .is_some_and(|l| l.to_string().starts_with("tr"))
    })
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Menu;

    impl Menu {
        #[unsafe(method(stopNow:))]
        fn stop_now(&self, _sender: Option<&AnyObject>) {
            stop::stop();
        }
        #[unsafe(method(toggleAllowAll:))]
        fn toggle_allow_all(&self, _sender: Option<&AnyObject>) {
            consent::toggle_allow_all();
        }
        #[unsafe(method(toggleImages:))]
        fn toggle_images(&self, _sender: Option<&AnyObject>) {
            image::toggle();
        }
        #[unsafe(method(toggleShow:))]
        fn toggle_show(&self, _sender: Option<&AnyObject>) {
            show::toggle();
        }
        #[unsafe(method(toggleChrome:))]
        fn toggle_chrome(&self, _sender: Option<&AnyObject>) {
            chrome::host::toggle();
        }
        #[unsafe(method(editNotes:))]
        fn edit_notes(&self, _sender: Option<&AnyObject>) {
            std::thread::spawn(notes::edit);
        }
        #[unsafe(method(showHistory:))]
        fn show_history(&self, _sender: Option<&AnyObject>) {
            history::show(self.mtm());
        }
        #[unsafe(method(copySetup:))]
        fn copy_setup(&self, _sender: Option<&AnyObject>) {
            setup::copy();
        }
        #[unsafe(method(openReleases:))]
        fn open_releases(&self, _sender: Option<&AnyObject>) {
            setup::open_releases();
        }
        /// Called for each item right before the menu opens.
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            if item.action() == Some(sel!(toggleAllowAll:)) {
                item.setState(consent::allow_all() as isize);
            }
            if item.action() == Some(sel!(toggleImages:)) {
                item.setState(image::enabled() as isize);
            }
            if item.action() == Some(sel!(toggleShow:)) {
                item.setState(show::enabled() as isize);
            }
            if item.action() == Some(sel!(toggleChrome:)) {
                let title = chrome::host::title(chrome::host::is_connected(), turkish());
                item.setTitle(&NSString::from_str(title));
            }
            true
        }
    }
);

impl Menu {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

/// Whether the agent has clicked or typed this, not the user.
fn is_own(event: &NSEvent) -> bool {
    let sender = CGEventField::EventSourceUnixProcessID;
    event.CGEvent().is_some_and(|e| {
        CGEvent::integer_value_field(Some(&e), sender) == i64::from(std::process::id())
    })
}

/// Listens for Escape, and for when the user types or clicks, without taking
/// anything from the application in front.
fn watch_escape() {
    const ESCAPE: u16 = 53;
    let handler = block2::RcBlock::new(|event: NonNull<NSEvent>| {
        let event = unsafe { event.as_ref() };
        let is_key = event.r#type() == NSEventType::KeyDown;
        let leads_away = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
        if !is_own(event) {
            presence::seen(!is_key || event.modifierFlags().intersects(leads_away));
        }
        // AppKit raises an exception when a click is asked for its key.
        if is_key && event.keyCode() == ESCAPE && !event.isARepeat() && stop::escape_pressed() {
            eprintln!("Stopped with a double Escape.");
        }
    });
    let kinds = NSEventMask::KeyDown
        | NSEventMask::LeftMouseDown
        | NSEventMask::RightMouseDown
        | NSEventMask::OtherMouseDown;
    let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(kinds, &handler);
    // It lives as long as the application.
    std::mem::forget(monitor);
}

fn serve() {
    let result = tokio::runtime::Runtime::new().and_then(|rt| rt.block_on(server::serve()));
    eprintln!("The server stopped: {result:?}");
    std::process::exit(1);
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some(arg) if chrome::bridge::is_ours(arg) => std::process::exit(chrome::bridge::run()),
        Some("--mcp") => std::process::exit(server::bridge()),
        Some("--version") => return println!("cursorious {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    // Steps in a window need the main thread, and show the sign for the user.
    let is_test = server::answers().is_some();
    if is_test && !std::env::args().any(|arg| arg == "--windows") {
        return serve();
    }
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    keys::learn_layout();
    if is_test {
        std::thread::spawn(serve);
        return app.run();
    }
    let trusted = ax::ask_for_permission();
    eprintln!(
        "Cursorious {} started, accessibility: {trusted}",
        env!("CARGO_PKG_VERSION")
    );
    watch_escape();
    // Without windows macOS would put the application to sleep (App Nap), and
    // every short pause between two presses would stretch.
    let awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep
            | NSActivityOptions::LatencyCritical,
        ns_string!("Answering an MCP client"),
    );

    let (stop_title, allow_title, image_title, show_title, notes_title, quit_title) = if turkish() {
        (
            "Durdur ve izinleri geri al (Esc Esc)",
            "Hepsine izin ver, sorma",
            "Pencere görüntüsüne izin ver",
            "Çalıştığı pencereyi ve imlecini göster",
            "Uygulama notlarını düzenle…",
            "Cursorious’tan Çık",
        )
    } else {
        (
            "Stop and withdraw approvals (Esc Esc)",
            "Allow everything, don’t ask",
            "Allow window pictures",
            "Show its window and pointer",
            "Edit app notes…",
            "Quit Cursorious",
        )
    };
    let target = Menu::new(mtm);
    let menu = NSMenu::new(mtm);
    let item = |title: &str, action| unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            ns_string!(""),
        )
    };
    let stop_item = item(stop_title, sel!(stopNow:));
    unsafe { stop_item.setTarget(Some(&target)) };
    menu.addItem(&stop_item);
    let allow_item = item(allow_title, sel!(toggleAllowAll:));
    unsafe { allow_item.setTarget(Some(&target)) };
    menu.addItem(&allow_item);
    let image_item = item(image_title, sel!(toggleImages:));
    unsafe { image_item.setTarget(Some(&target)) };
    menu.addItem(&image_item);
    let show_item = item(show_title, sel!(toggleShow:));
    unsafe { show_item.setTarget(Some(&target)) };
    menu.addItem(&show_item);
    // It says what it does right before the menu opens.
    let chrome_item = item(chrome::host::title(false, turkish()), sel!(toggleChrome:));
    unsafe { chrome_item.setTarget(Some(&target)) };
    menu.addItem(&chrome_item);
    let notes_item = item(notes_title, sel!(editNotes:));
    unsafe { notes_item.setTarget(Some(&target)) };
    menu.addItem(&notes_item);
    let history_item = item(history::title(turkish()), sel!(showHistory:));
    unsafe { history_item.setTarget(Some(&target)) };
    menu.addItem(&history_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let setup_item = item(setup::title(turkish()), sel!(copySetup:));
    unsafe { setup_item.setTarget(Some(&target)) };
    menu.addItem(&setup_item);
    let version_item = item(&setup::version_title(turkish()), sel!(openReleases:));
    unsafe { version_item.setTarget(Some(&target)) };
    menu.addItem(&version_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    menu.addItem(&item(quit_title, sel!(terminate:)));
    let status = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
    if let Some(button) = status.button(mtm) {
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("cursorarrow.motionlines"),
            Some(ns_string!("Cursorious")),
        );
        match icon {
            Some(icon) => button.setImage(Some(&icon)),
            None => button.setTitle(ns_string!("Cu")),
        }
    }
    status.setMenu(Some(&menu));

    chrome::host::update();
    std::thread::spawn(serve);
    app.run();
    drop((status, target, awake));
}
