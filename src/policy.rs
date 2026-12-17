//! What the tools may never touch, and what needs the user's yes each time.
use crate::{
    hands::{Names, Place, Step},
    keys::{self, Named},
};

/// Bundle identifiers, matched as lower-case prefixes: anything that can run
/// commands, holds secrets, changes permissions, or could approve itself.
const BLOCKED: &[&str] = &[
    "io.github.emehmet.cursorious",
    "com.anthropic",
    "com.openai",
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp",
    "com.github.wez",
    "org.alacritty",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "co.zeit.hyper",
    "com.todesktop",
    "com.microsoft.vscode",
    "com.vscodium",
    "com.exafunction.windsurf",
    "com.google.antigravity",
    "com.google.android.studio",
    "com.jetbrains",
    "com.sublimetext",
    "dev.zed",
    "com.apple.dt",
    "com.apple.scripteditor",
    "com.apple.automator",
    "com.apple.shortcuts",
    "com.apple.systempreferences",
    "com.apple.systemsettings",
    "com.apple.keychainaccess",
    "com.apple.passwords",
    "com.apple.securityagent",
    "com.apple.activitymonitor",
    "com.raycast",
    "com.runningwithcrayons.alfred",
    "com.1password",
    "com.agilebits",
    "com.bitwarden",
    "org.keepassxc",
    "com.lastpass",
    "com.dashlane",
];

pub fn is_blocked(bundle: &str) -> bool {
    let bundle = bundle.to_lowercase();
    // Without an identifier an application cannot be checked.
    bundle.is_empty() || BLOCKED.iter().any(|b| bundle.starts_with(b))
}

/// English and Turkish words on controls that send, spend, publish or destroy.
/// Partly from OpenDive's list.
const RISKY_WORDS: &[&str] = &[
    "send",
    "delete",
    "remove",
    "pay",
    "purchase",
    "buy",
    "checkout",
    "submit",
    "erase",
    "wipe",
    "destroy",
    "uninstall",
    "transfer",
    "publish",
    "post",
    "share",
    "shutdown",
    "restart",
    "reset",
    "overwrite",
    "replace",
    "unlock",
    "allow",
    "authorize",
    "approve",
    "trust",
    "install",
    "gönder",
    "sil",
    "kaldır",
    "öde",
    "ödeme",
    "havale",
    "yayınla",
    "paylaş",
    "sıfırla",
    "onayla",
    "izin",
    "yükle",
    "boşalt",
];
const RISKY_PHRASES: &[&str] = &[
    "satın al",
    "place order",
    "confirm order",
    "empty trash",
    "sign out",
    "log out",
    "çıkış yap",
    "don't save",
    "kaydetme",
];

pub fn is_risky_name(name: &str) -> bool {
    let name = name
        .replace('İ', "i")
        .replace('’', "'")
        .to_lowercase()
        .replace('\u{307}', "");
    // Refusing a request is never the risky answer.
    if ["don't allow", "izin verme"].contains(&name.trim()) {
        return false;
    }
    name.split(|c: char| !c.is_alphanumeric())
        .any(|w| RISKY_WORDS.contains(&w))
        || RISKY_PHRASES.iter().any(|p| name.contains(p))
}

/// Shortcuts that quit, send, delete or leave the approved application.
fn is_risky_key(combo: &str, text_focused: bool, typed_before: bool) -> bool {
    let Ok(keys) = keys::parse(combo) else {
        return true;
    };
    let command = keys.contains(&Named::Command);
    match keys.last() {
        Some(Named::Return) => keys.len() > 1 || text_focused || typed_before,
        Some(Named::Backspace | Named::Delete) => command,
        Some(Named::Char('q')) => command,
        Some(Named::Space | Named::Tab) => command || keys.contains(&Named::Control),
        _ => false,
    }
}

/// The steps that need a yes, worded for the user. Empty means routine.
pub fn risky_steps(steps: &[Step], text_focused: bool) -> Vec<String> {
    let mut typed = false;
    let mut found = Vec::new();
    for step in steps {
        match step {
            Step::Press(names) => {
                let names: &[String] = match names {
                    Names::One(n) => std::slice::from_ref(n),
                    Names::Many(n) => n,
                };
                found.extend(
                    names
                        .iter()
                        .filter(|n| is_risky_name(n))
                        .map(|n| format!("press “{n}”")),
                );
            }
            Step::Type(text) => {
                // A line break is typed as Return, which may send a message.
                if text.contains('\n') {
                    found.push("press return".into());
                }
                typed = true;
            }
            Step::TypeRing(_) | Step::Fill(_) => typed = true,
            Step::Click(Place::Name(n)) | Step::DoubleClick(Place::Name(n)) if is_risky_name(n) => {
                found.push(format!("click “{n}”"));
            }
            Step::Menu(path) => {
                let item = path.last().map(String::as_str).unwrap_or_default();
                let leaves = ["quit", "çık"];
                if is_risky_name(item) || leaves.iter().any(|w| item.to_lowercase().contains(w)) {
                    found.push(format!("choose “{}”", path.join(" > ")));
                }
            }
            Step::Key(k) if is_risky_key(k, text_focused, typed) => {
                found.push(format!("press {k}"));
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn risky(v: Value, text_focused: bool) -> bool {
        let steps: Vec<Step> = serde_json::from_value(v).unwrap();
        !risky_steps(&steps, text_focused).is_empty()
    }

    #[test]
    fn sensitive_applications_are_never_available() {
        for id in [
            "com.apple.Terminal",
            "com.anthropic.claudefordesktop",
            "io.github.emehmet.cursorious",
            "com.todesktop.230313mzl4w4u92",
            "com.apple.systempreferences",
            "com.1password.1password",
            "",
        ] {
            assert!(is_blocked(id), "{id}");
        }
        for id in [
            "com.apple.calculator",
            "com.ximian.pinta",
            "com.apple.Safari",
        ] {
            assert!(!is_blocked(id), "{id}");
        }
    }

    #[test]
    fn risky_steps_ask_and_routine_ones_do_not() {
        assert!(!risky(
            json!([{"press":["All Clear","4","Add","Equals"]}]),
            false
        ));
        assert!(risky(json!([{"press":"Delete"}]), false));
        assert!(risky(json!([{"press":["1","Gönder"]}]), false));
        assert!(risky(json!([{"press":"SİL"}]), false));
        assert!(!risky(json!([{"press":"Silhouette"}]), false));
        assert!(risky(json!([{"press":"Don’t Save"}]), false));
        assert!(risky(json!([{"press":"Allow"}]), false));
        assert!(!risky(json!([{"press":"Don’t Allow"}]), false));
        assert!(risky(
            json!([{"fill":{"Message":"hi"}},{"key":"return"}]),
            false
        ));
        assert!(risky(json!([{"key":"cmd+q"}]), false));
        assert!(risky(json!([{"menu":["TextEdit","Quit TextEdit"]}]), false));
        assert!(risky(json!([{"menu":["File","Share…"]}]), false));
        assert!(!risky(json!([{"menu":["File","Save"]}]), true));
        assert!(risky(json!([{"type":"hi\n"}]), false));
        assert!(risky(json!([{"click":"Delete"}]), false));
        assert!(!risky(json!([{"double_click":"notes.txt"}]), false));
        assert!(risky(json!([{"key":"cmd+space"}]), false));
        assert!(!risky(json!([{"key":"cmd+z"}]), true));
        // Return may send a message, but it is harmless without text.
        assert!(risky(json!([{"type":"hi"},{"key":"return"}]), false));
        assert!(risky(json!([{"key":"return"}]), true));
        assert!(!risky(json!([{"key":"return"}]), false));
    }
}
