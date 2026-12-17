//! Notes the user writes for single applications. The agent gets them only
//! together with that application, and has no tool to change them.
use crate::{hands, turkish};
use std::{
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

const MAX_FILE: u64 = 256 * 1024;
const MAX_NOTE: usize = 2000;

const TEMPLATE: &str = "\
Notes for single applications. An AI agent reads them when it uses that
application through Cursorious. Start each application with # and its name,
then write below it. The text up to the first # is ignored.

They are sent to the agent, so do not write passwords here.

Example (remove the two spaces in front of # to use it):

  # Mail
  Sign with: Best wishes, Ada. Save as a draft, never send.
";
const TEMPLATE_TR: &str = "\
Uygulama başına notlar. Yapay zekâ, o uygulamayı Cursorious ile kullanırken
notunu okur. Her uygulamaya # ve adıyla başla, notunu altına yaz. İlk # işaretine
kadar olan yazı okunmaz.

Notlar yapay zekâya gönderilir, buraya parola yazma.

Örnek (kullanmak için # işaretinin önündeki iki boşluğu sil):

  # Mail
  Sonuna “Selamlar, Ada” yaz. Taslak olarak kaydet, gönderme.
";

fn path() -> Option<PathBuf> {
    Some(crate::server::folder()?.join("notes.txt"))
}

/// The menu item: opens the file in the user's text editor.
pub fn edit() {
    let Some(path) = path() else { return };
    let new = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path);
    if let Ok(mut file) = new {
        let text = if turkish() { TEMPLATE_TR } else { TEMPLATE };
        let _ = file.write_all(text.as_bytes());
    }
    let _ = std::process::Command::new("/usr/bin/open")
        .arg("-t")
        .arg(path)
        .status();
}

/// What the user has written for an application. Read again for every call, so
/// a change counts at once.
pub fn read(name: &str, bundle: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path()?).ok()?;
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    find(&String::from_utf8_lossy(&bytes), name, bundle)
}

fn find(text: &str, name: &str, bundle: &str) -> Option<String> {
    let wanted = [name.to_lowercase(), bundle.to_lowercase()];
    let mut mine = false;
    let mut lines = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        if let Some(title) = line.strip_prefix('#') {
            let title = title.trim_start_matches('#').trim().to_lowercase();
            mine = !title.is_empty() && wanted.contains(&title);
        } else if mine {
            lines.push(line.trim_end());
        }
    }
    let note = lines.join("\n").trim().to_string();
    (!note.is_empty()).then(|| hands::clean(&note, MAX_NOTE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_belongs_to_one_application() {
        let text = "\u{feff}Intro\n# GnuCash\nUse the menu.\n\n  # not a title\n# com.apple.mail\r\nSign with Ada.\r\n## gnucash\nSecond part.\n# Empty\n\n#\nNobody's\n";
        let note = find(text, "GnuCash", "org.gnucash.Gnucash").unwrap();
        assert_eq!(note, "Use the menu.\n\n  # not a title\nSecond part.");
        let mail = find(text, "Posta", "com.apple.mail");
        assert_eq!(mail.as_deref(), Some("Sign with Ada."));
        for (name, bundle) in [("Empty", "x.y"), ("Cash", "x.y"), ("", ""), ("Intro", "")] {
            assert_eq!(find(text, name, bundle), None, "{name}");
        }
    }

    #[test]
    fn the_template_holds_no_note() {
        for text in [TEMPLATE, TEMPLATE_TR] {
            assert_eq!(find(text, "Mail", "com.apple.mail"), None);
        }
    }

    #[test]
    fn a_long_note_is_cut() {
        let text = format!("# A\n{}", "ğ".repeat(MAX_NOTE + 5));
        let note = find(&text, "a", "").unwrap();
        assert_eq!(note, format!("{}…", "ğ".repeat(MAX_NOTE)));
    }
}
