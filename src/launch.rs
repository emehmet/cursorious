//! Starts an installed application.
use crate::{ax, stop};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSFileManager, NSString};
use std::{
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant},
};

/// Only applications that are properly installed, not one in a download folder.
const FOLDERS: &[&str] = &[
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
];
const WAIT: Duration = Duration::from_secs(10);
/// Most of those never show one.
const WAIT_IN_MENU_BAR: Duration = Duration::from_secs(4);

#[derive(Debug)]
pub struct Installed {
    pub name: String,
    pub bundle: String,
    pub path: PathBuf,
}

fn folders() -> Vec<PathBuf> {
    let own = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
    FOLDERS.iter().map(PathBuf::from).chain(own).collect()
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "app")
}

/// The name in the folder, and the one Finder shows in the user's language.
fn names(path: &Path) -> Vec<String> {
    let shown = NSFileManager::defaultManager()
        .displayNameAtPath(&NSString::from_str(&path.to_string_lossy()))
        .to_string();
    let file = path.file_stem().map(|s| s.to_string_lossy().into_owned());
    file.into_iter()
        .chain([shown.trim_end_matches(".app").to_string()])
        .collect()
}

fn installed(path: PathBuf) -> Option<Installed> {
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(&path.to_string_lossy()))?;
    Some(Installed {
        name: names(&path).pop()?,
        bundle: bundle.bundleIdentifier()?.to_string(),
        path,
    })
}

/// An installed application, by name or bundle identifier.
pub fn find(query: &str) -> Result<Installed, String> {
    let wanted = query.trim().to_lowercase();
    let list = |folder: &PathBuf| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|e| e.path()).collect()
    };
    let folders = folders();
    let mut found: Vec<PathBuf> = folders
        .iter()
        .flat_map(list)
        // Some vendors put their applications in a folder of their own.
        .flat_map(|p| {
            if is_bundle(&p) || folders.contains(&p) {
                vec![p]
            } else {
                list(&p)
            }
        })
        .filter(|p| is_bundle(p) && names(p).iter().any(|n| n.to_lowercase() == wanted))
        .collect();
    if found.is_empty() && wanted.contains('.') {
        let url = NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(query.trim()));
        let path = url.and_then(|u| u.path()).map(|p| p.to_string());
        found.extend(path.map(PathBuf::from).filter(|p| {
            p.starts_with("/System") || folders.iter().any(|folder| p.starts_with(folder))
        }));
    }
    match found.len() {
        0 => Err(format!("No installed application is named \"{query}\".")),
        1 => installed(found.remove(0))
            .ok_or_else(|| format!("\"{query}\" has no bundle identifier.")),
        _ => Err(format!(
            "Several installed applications are named \"{query}\". Use the bundle identifier."
        )),
    }
}

fn running(bundle: &str) -> Option<i32> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle))
        .iter()
        .map(|a| a.processIdentifier())
        .find(|pid| *pid > 0)
}

pub fn only_in_menu_bar(name: &str) -> String {
    format!("{name} is running, but only as an icon in the menu bar, and it has no window. These tools cannot use that icon. If the task needs it, ask the user to click it.")
}
fn is_only_in_menu_bar(pid: i32) -> bool {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid);
    app.is_some_and(|a| a.activationPolicy() == NSApplicationActivationPolicy::Accessory)
}

/// Starts it, or asks it for a window if it runs without one, and waits for
/// that window. It comes to the front with the first step.
pub fn open(app: &Installed, ticket: u64) -> Result<i32, String> {
    if let Some(pid) = running(&app.bundle).filter(|pid| ax::window_number(*pid).is_some()) {
        return Ok(pid);
    }
    // An application inherits the environment of whoever starts it. Ours may
    // come from a terminal and hold keys, so only harmless parts are passed on.
    let kept = ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR"];
    let started = Command::new("/usr/bin/open")
        .args(["-g", "-a"])
        .arg(&app.path)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .envs(kept.iter().filter_map(|k| Some((k, std::env::var_os(k)?))))
        .status();
    if !started.is_ok_and(|s| s.success()) {
        return Err(format!("macOS could not start {}.", app.name));
    }
    let started = Instant::now();
    let mut in_menu_bar = false;
    while started.elapsed() < if in_menu_bar { WAIT_IN_MENU_BAR } else { WAIT } {
        stop::keep_awake();
        if stop::count() != ticket {
            return Err("Stopped by the user.".into());
        }
        if let Some(pid) = running(&app.bundle) {
            if ax::window_number(pid).is_some() {
                return Ok(pid);
            }
            in_menu_bar = is_only_in_menu_bar(pid);
        }
        sleep(Duration::from_millis(20));
    }
    if in_menu_bar {
        return Err(only_in_menu_bar(&app.name));
    }
    Err(format!(
        "{} was started but has not shown a window yet. Look again in a moment.",
        app.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_applications_are_found_by_name_and_identifier() {
        let by_name = find(" calculator ").unwrap();
        assert_eq!(by_name.bundle, "com.apple.calculator");
        assert_eq!(find("com.apple.calculator").unwrap().bundle, by_name.bundle);
        for bad in [
            "No Such Application 4711",
            "",
            "no.such.application",
            "../x",
        ] {
            assert!(find(bad).is_err(), "{bad}");
        }
    }
}
