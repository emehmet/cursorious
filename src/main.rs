//! Cursorious: quick hands for AI agents on macOS.
#[cfg(not(target_os = "macos"))]
compile_error!("Cursorious runs on macOS only.");

mod ax;
mod background;
mod consent;
mod cover;
mod focus_guard;
mod hands;
mod image;
mod keys;
mod launch;
mod lock;
mod mouse;
mod notes;
mod policy;
mod server;
mod show;
mod stop;

use objc2::{
    define_class, msg_send, rc::Retained, runtime::AnyObject, sel, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSImage, NSMenu,
    NSMenuItem, NSStatusBar,
};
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
        #[unsafe(method(toggleBackground:))]
        fn toggle_background(&self, _sender: Option<&AnyObject>) {
            lock::toggle();
        }
        #[unsafe(method(editNotes:))]
        fn edit_notes(&self, _sender: Option<&AnyObject>) {
            std::thread::spawn(notes::edit);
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
            if item.action() == Some(sel!(toggleBackground:)) {
                item.setState(lock::in_background() as isize);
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

/// Listens for Escape without taking it from the application in front.
fn watch_escape() {
    const ESCAPE: u16 = 53;
    let handler = block2::RcBlock::new(|event: NonNull<NSEvent>| {
        let event = unsafe { event.as_ref() };
        if event.keyCode() == ESCAPE && !event.isARepeat() && stop::escape_pressed() {
            eprintln!("Stopped with a double Escape.");
        }
    });
    let monitor =
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler);
    // It lives as long as the application.
    std::mem::forget(monitor);
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--mcp") => std::process::exit(server::bridge()),
        Some("--version") => return println!("cursorious {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    keys::learn_layout();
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

    let (stop_title, back_title, allow_title, image_title, show_title, notes_title, quit_title) =
        if turkish() {
            (
                "Durdur ve izinleri geri al (Esc Esc)",
                "Arkada çalış, ekranı bana bırak",
                "Hepsine izin ver, sorma",
                "Pencere görüntüsüne izin ver",
                "Çalıştığı pencereyi ve imlecini göster",
                "Uygulama notlarını düzenle…",
                "Cursorious’tan Çık",
            )
        } else {
            (
                "Stop and withdraw approvals (Esc Esc)",
                "Work in the background",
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
    let back_item = item(back_title, sel!(toggleBackground:));
    unsafe { back_item.setTarget(Some(&target)) };
    menu.addItem(&back_item);
    let allow_item = item(allow_title, sel!(toggleAllowAll:));
    unsafe { allow_item.setTarget(Some(&target)) };
    menu.addItem(&allow_item);
    let image_item = item(image_title, sel!(toggleImages:));
    unsafe { image_item.setTarget(Some(&target)) };
    menu.addItem(&image_item);
    let show_item = item(show_title, sel!(toggleShow:));
    unsafe { show_item.setTarget(Some(&target)) };
    menu.addItem(&show_item);
    let notes_item = item(notes_title, sel!(editNotes:));
    unsafe { notes_item.setTarget(Some(&target)) };
    menu.addItem(&notes_item);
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

    std::thread::spawn(|| {
        let result = tokio::runtime::Runtime::new().and_then(|rt| rt.block_on(server::serve()));
        eprintln!("The server stopped: {result:?}");
        std::process::exit(1);
    });
    app.run();
    drop((status, target, awake));
}
