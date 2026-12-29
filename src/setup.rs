//! For the menu: how an agent is told to use Cursorious, and where a new version is.
use crate::{consent, turkish};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString, NSWorkspace};
use objc2_foundation::{NSString, NSURL};
use serde_json::json;
use std::path::Path;

const RELEASES: &str = "https://github.com/emehmet/cursorious/releases/latest";

/// Where `binary` can be started again later. The path would be gone as soon as the disk
/// image is ejected. macOS may also run a copy opened from there under a random path.
pub fn stays(binary: &Path) -> Result<(), String> {
    let translocated = binary.iter().any(|part| part == "AppTranslocation");
    if binary.starts_with("/Volumes") || translocated {
        return Err(if turkish() {
            "Önce Cursorious’u Uygulamalar klasörüne taşı."
        } else {
            "Move Cursorious to the Applications folder first."
        }
        .into());
    }
    Ok(())
}

/// For a shell. A plain path stays readable.
fn in_shell(path: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match path.chars().all(is_plain) {
        true => path.into(),
        false => format!("'{}'", path.replace('\'', "'\\''")),
    }
}

/// The user pastes this into the conversation with an agent, or does it by themself.
fn text(binary: &str, turkish: bool) -> String {
    let command = format!("{} --mcp", in_shell(binary));
    let servers = json!({"mcpServers": {"cursorious": {"command": binary, "args": ["--mcp"]}}});
    if turkish {
        format!(
            "\
Benim için “cursorious” adlı MCP sunucusunu ekle. Bu Mac’te kurulu bir program ve stdio ile şöyle başlar:

{command}

Kullandığım uygulamaya uyan yolu seç:

- Claude Code: claude mcp add --scope user cursorious -- {command}
- Codex: codex mcp add cursorious -- {command}
- Claude masaüstü uygulaması (~/Library/Application Support/Claude/claude_desktop_config.json), Cursor (~/.cursor/mcp.json) ve benzerleri: aşağıdakini ayar dosyasına ekle. Dosyada olan diğer sunucular kalsın.

{servers:#}

Başka bir ayarı değiştirme. Bitince uygulamayı yeniden başlatmam gerektiğini söyle.
"
        )
    } else {
        format!(
            "\
Add the MCP server “cursorious” for me. It is a program that is installed on this Mac, and it starts over stdio like this:

{command}

Choose the way that fits the application I use:

- Claude Code: claude mcp add --scope user cursorious -- {command}
- Codex: codex mcp add cursorious -- {command}
- The Claude desktop app (~/Library/Application Support/Claude/claude_desktop_config.json), Cursor (~/.cursor/mcp.json) and others like them: add the following to the settings file. Keep the other servers that are in it.

{servers:#}

Change no other setting. Tell me to restart the application when you are done.
"
        )
    }
}

pub fn title(turkish: bool) -> &'static str {
    if turkish {
        "Kurulum metnini kopyala"
    } else {
        "Copy setup text for an agent"
    }
}

/// The menu item. The dialog stays for a while, and the main thread has to stay free.
pub fn copy() {
    std::thread::spawn(|| {
        autoreleasepool(|_| {
            let binary = std::env::current_exe().map_err(|e| e.to_string());
            let text = binary.and_then(|binary| {
                stays(&binary)?;
                Ok(text(&binary.to_string_lossy(), turkish()))
            });
            let is_copied = text.map(|text| {
                let board = NSPasteboard::generalPasteboard();
                board.clearContents();
                board.setString_forType(&NSString::from_str(&text), unsafe {
                    NSPasteboardTypeString
                })
            });
            let (header, message) = match (is_copied, turkish()) {
                (Ok(true), true) => ("Kurulum metni kopyalandı", "Metni Claude Code, Claude, Codex, Cursor ya da kullandığın başka bir yapay zekâ uygulamasının sohbetine yapıştır. İçinde her biri için gereken satır var, istersen kendin de ekleyebilirsin.".into()),
                (Ok(true), false) => ("The setup text is copied", "Paste it into the conversation with Claude Code, Claude, Codex, Cursor or another agent. It holds the line that each of them needs, so you can also add it yourself.".into()),
                (Ok(false), true) => ("Kurulum metni kopyalanamadı", "macOS metni panoya almadı. Yeniden dene.".into()),
                (Ok(false), false) => ("The setup text could not be copied", "macOS did not take it. Try again.".into()),
                (Err(e), true) => ("Kurulum metni kopyalanamadı", e),
                (Err(e), false) => ("The setup text could not be copied", e),
            };
            let ok = if turkish() { "Tamam" } else { "OK" };
            consent::explain(header, &message, ok, None, &|| false);
        })
    });
}

pub fn version_title(turkish: bool) -> String {
    let version = env!("CARGO_PKG_VERSION");
    match turkish {
        true => format!("Sürüm {version}, yenisine bak…"),
        false => format!("Version {version}, look for a new one…"),
    }
}
/// Only the browser goes there. Cursorious itself opens no connection.
pub fn open_releases() {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(RELEASES)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_text_names_this_binary_in_every_way() {
        let path = "/Applications/Cursorious.app/Contents/MacOS/cursorious";
        for turkish in [true, false] {
            let text = text(path, turkish);
            for part in [
                "claude mcp add --scope user cursorious -- ",
                "codex mcp add cursorious -- ",
            ] {
                assert!(text.contains(&format!("{part}{path} --mcp\n")), "{text}");
            }
            let json = &text[text.find('{').unwrap()..=text.rfind('}').unwrap()];
            let json: Value = serde_json::from_str(json).unwrap();
            let server = &json["mcpServers"]["cursorious"];
            assert_eq!(
                (&server["command"], &server["args"]),
                (&json!(path), &json!(["--mcp"]))
            );
        }
    }

    #[test]
    fn a_path_is_one_word_in_a_shell() {
        assert_eq!(in_shell("/a/b-1.app/c"), "/a/b-1.app/c");
        for path in ["/My Apps/x", "/a'b/$(id)/`x`;y"] {
            let echo = format!("printf %s {}", in_shell(path));
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", &echo])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), path);
        }
    }

    #[test]
    fn a_copy_that_will_be_gone_is_not_named() {
        for (path, is_ok) in [
            ("/Volumes/Cursorious/Cursorious.app/Contents/MacOS/cursorious", false),
            ("/private/var/folders/ab/T/AppTranslocation/1/d/Cursorious.app/Contents/MacOS/cursorious", false),
            ("/Applications/Cursorious.app/Contents/MacOS/cursorious", true),
        ] {
            assert_eq!(stays(Path::new(path)).is_ok(), is_ok, "{path}");
        }
    }
}
