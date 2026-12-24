//! Tells Chrome which binary to start for our extension: one small file in a
//! folder that Chrome reads.
use super::{channel, EXTENSION_IDS, HOST};
use crate::{consent, turkish};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};
use serde_json::{json, Value};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Where Chrome looks for the hosts of this user.
fn folder() -> Option<PathBuf> {
    // Tests stay away from the Chrome of the user.
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("CURSORIOUS_FOLDER") {
        return Some(PathBuf::from(dir).join("NativeMessagingHosts"));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"))
}

fn file(folder: &Path) -> PathBuf {
    folder.join(format!("{HOST}.json"))
}

fn origins() -> Vec<String> {
    let origin = |id| format!("chrome-extension://{id}/");
    EXTENSION_IDS.iter().map(origin).collect()
}

/// Lets our extension, and no other, start `binary`.
fn connect(folder: &Path, binary: &Path) -> Result<(), String> {
    // The path would be gone as soon as the disk image is ejected. macOS may
    // also run a copy opened from there under a random path.
    let translocated = binary.iter().any(|part| part == "AppTranslocation");
    if binary.starts_with("/Volumes") || translocated {
        return Err(if turkish() {
            "Önce Cursorious’u Uygulamalar klasörüne taşı."
        } else {
            "Move Cursorious to the Applications folder first."
        }
        .into());
    }
    let manifest: Value = json!({
        "name": HOST,
        "description": "Cursorious",
        "path": binary,
        "type": "stdio",
        "allowed_origins": origins(),
    });
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(file(folder), format!("{manifest:#}\n")))
        .map_err(|e| {
            if turkish() {
                format!(
                    "Chrome’un klasörüne yazılamadı: {e}\n\n{}",
                    folder.display()
                )
            } else {
                format!(
                    "Could not write to Chrome’s folder: {e}\n\n{}",
                    folder.display()
                )
            }
        })
}

fn disconnect(folder: &Path) -> Result<(), String> {
    match std::fs::remove_file(file(folder)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(if turkish() {
            format!("Chrome’un klasöründen silinemedi: {e}")
        } else {
            format!("Could not remove the file from Chrome’s folder: {e}")
        }),
        _ => Ok(()),
    }
}

/// Brings what an older version of this same application has written up to date.
fn refresh(folder: &Path, binary: &Path) {
    let old = std::fs::read(file(folder)).ok();
    let old: Option<Value> = old.and_then(|old| serde_json::from_slice(&old).ok());
    if old.is_some_and(|old| old["path"].as_str() == binary.to_str()) {
        // Without it the connection stays as it was, and the menu can make it anew.
        let _ = connect(folder, binary);
    }
}

/// The one inside the application this binary belongs to.
fn extension(binary: &Path) -> Result<PathBuf, String> {
    let contents = binary.parent().and_then(Path::parent);
    let folder = contents.map(|contents| contents.join("Resources/extension"));
    let folder = folder.filter(|folder| folder.join("manifest.json").is_file());
    folder.ok_or_else(|| {
        if turkish() {
            "Bu Cursorious kopyasında Chrome eklentisi yok."
        } else {
            "This copy of Cursorious has no Chrome extension in it."
        }
        .into()
    })
}

// ----------------------------------------------------------------- the menu

/// When the application starts: an update may have brought further extensions.
pub fn update() {
    if let (Some(folder), Ok(binary)) = (folder(), std::env::current_exe()) {
        refresh(&folder, &binary);
    }
}

/// Whether the extension of a running Chrome is connected now.
pub fn is_connected() -> bool {
    !channel::all().is_empty()
}

/// What the menu item says.
pub fn title(is_connected: bool, turkish: bool) -> &'static str {
    match (is_connected, turkish) {
        (false, true) => "Chrome’u bağla…",
        (false, false) => "Connect Chrome…",
        (true, true) => "Chrome bağlantısını kaldır",
        (true, false) => "Disconnect Chrome",
    }
}

/// For people who have never opened the page of the extensions.
fn steps(turkish: bool) -> (&'static str, &'static str) {
    if turkish {
        (
            "Chrome’u dört adımda bağla",
            "1. Chrome’un adres çubuğuna chrome://extensions yaz ve Return’e bas.\n2. Sağ üstteki “Geliştirici modu” anahtarını aç ve açık bırak. Kapatırsan Chrome eklentiyi de kapatır.\n3. İki pencereyi yan yana getir ve Finder’da seçili duran “extension” klasörünü o sayfanın üstüne sürükleyip bırak.\n4. Chrome’da açılan Cursorious sayfasını oku ve “Kabul et ve bağlan” düğmesine bas. Açılmazsa Chrome’un “Uzantılar” menüsünde Cursorious’a tıkla.\n\nChrome bağlanınca bu pencere kendiliğinden kapanır ve Cursorious menüsünde “Chrome bağlantısını kaldır” yazar.",
        )
    } else {
        (
            "Connect Chrome in four steps",
            "1. Type chrome://extensions into the address bar of Chrome and press Return.\n2. Switch on “Developer mode” at the top right and leave it on. Without it Chrome switches the extension off.\n3. Put both windows side by side and drag the folder “extension”, which is selected in the Finder, onto that page.\n4. Read the page of Cursorious that opens in Chrome and press “Agree and connect”. If it does not open, click Cursorious in Chrome’s “Extensions” menu.\n\nOnce Chrome is connected, this window closes by itself and the Cursorious menu says “Disconnect Chrome”.",
        )
    }
}

/// The menu item. The dialog stays for a while, and the main thread has to stay free.
pub fn toggle() {
    std::thread::spawn(|| {
        autoreleasepool(|_| {
            let result = match is_connected() {
                true => undo(),
                false => set_up(),
            };
            if let Err(e) = result {
                let (header, ok) = match turkish() {
                    true => ("Chrome bağlantısı değiştirilemedi", "Tamam"),
                    false => ("The connection to Chrome could not be changed", "OK"),
                };
                consent::explain(header, &e, ok, None, &|| false);
            }
        })
    });
}

fn chrome_folder() -> Result<PathBuf, String> {
    folder().ok_or("HOME is not set.".into())
}

fn set_up() -> Result<(), String> {
    let binary = std::env::current_exe().map_err(|e| e.to_string())?;
    let extension = extension(&binary)?;
    connect(&chrome_folder()?, &binary)?;
    let path = NSString::from_str(&extension.to_string_lossy());
    let url = NSURL::fileURLWithPath(&path);
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    let (header, message) = steps(turkish());
    // Also the way back when Chrome is closed or the folder was never dropped there.
    let (ok, remove) = match turkish() {
        true => ("Tamam", "Bağlantıyı kaldır"),
        false => ("OK", "Disconnect"),
    };
    match consent::explain(header, message, ok, Some(remove), &is_connected) {
        true => undo(),
        false => Ok(()),
    }
}

fn undo() -> Result<(), String> {
    disconnect(&chrome_folder()?)?;
    for channel in channel::all() {
        channel.close();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connecting_writes_one_file_and_disconnecting_removes_only_it() {
        let dir = std::env::temp_dir().join(format!("cu-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("other.json"), "{}").unwrap();
        let count = || std::fs::read_dir(&dir).unwrap().count();
        let binary = Path::new("/Applications/Cursorious.app/Contents/MacOS/cursorious");

        for image in [
            "/Volumes/Cursorious/Cursorious.app/Contents/MacOS/cursorious",
            "/private/var/folders/ab/xyz/T/AppTranslocation/1234/d/Cursorious.app/Contents/MacOS/cursorious",
        ] {
            assert!(connect(&dir, Path::new(image)).is_err(), "{image}");
            assert_eq!(count(), 1);
        }

        connect(&dir, binary).unwrap();
        assert_eq!(count(), 2);
        let file = std::fs::read(dir.join(format!("{HOST}.json"))).unwrap();
        let file: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(file["name"], HOST);
        assert!(!file["description"].as_str().unwrap().is_empty());
        assert_eq!(file["path"], binary.to_str().unwrap());
        assert_eq!(file["type"], "stdio");
        assert_eq!(
            file["allowed_origins"],
            json!([
                "chrome-extension://micgjhnmnjmbghcgalblmeeekkdnbklf/",
                "chrome-extension://omfkfjcejiaofimeahoklbdgmlobbjjo/"
            ])
        );

        disconnect(&dir).unwrap();
        assert_eq!(count(), 1);
        assert!(dir.join("other.json").exists());
        // Nothing left to remove is not an error.
        disconnect(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// People who connected before the extension was in the store have only one id there.
    #[test]
    fn a_connection_made_by_an_older_version_gets_every_extension() {
        let dir = std::env::temp_dir().join(format!("cu-host-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let binary = Path::new("/Applications/Cursorious.app/Contents/MacOS/cursorious");
        let read =
            || -> Value { serde_json::from_slice(&std::fs::read(file(&dir)).unwrap()).unwrap() };

        // Who has not connected, or has disconnected, stays so.
        refresh(&dir, binary);
        assert!(!file(&dir).exists());

        let old = json!({"name": HOST, "path": binary, "type": "stdio", "allowed_origins": ["chrome-extension://old/"]});
        std::fs::write(file(&dir), old.to_string()).unwrap();
        // Another copy, such as one that is being developed, does not take it over.
        refresh(&dir, Path::new("/Users/ada/target/debug/cursorious"));
        assert_eq!(read(), old);
        refresh(&dir, binary);
        assert_eq!(read()["allowed_origins"], json!(origins()));
        assert_eq!(read()["path"], old["path"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_named() {
        let file = std::env::temp_dir().join(format!("cu-host-file-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let folder = file.join("NativeMessagingHosts");
        let error = connect(&folder, Path::new("/Applications/x")).unwrap_err();
        assert!(error.contains(folder.to_str().unwrap()), "{error}");
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn the_extension_is_the_one_in_the_application() {
        let app = std::env::temp_dir().join(format!("cu-app-{}", std::process::id()));
        let (binary, folder) = (
            app.join("Contents/MacOS/cursorious"),
            app.join("Contents/Resources/extension"),
        );
        assert!(extension(&binary).is_err());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("manifest.json"), "{}").unwrap();
        assert_eq!(extension(&binary), Ok(folder));
        std::fs::remove_dir_all(&app).unwrap();
    }

    #[test]
    fn the_dialog_tells_four_steps() {
        for turkish in [true, false] {
            let (_, message) = steps(turkish);
            let numbered = message.lines().filter(|l| l.starts_with(char::is_numeric));
            assert_eq!(numbered.count(), 4);
            assert!(message.contains("chrome://extensions") && message.contains("“extension”"));
            // Chrome switches the extension off with that switch, and covers the Finder.
            let (stays, beside) = match turkish {
                true => ("açık bırak", "yan yana"),
                false => ("leave it on", "side by side"),
            };
            assert!(message.contains(stays) && message.contains(beside));
            // The button of the page that opens then.
            let agree = include_str!("../../extension/welcome.html")
                .split("id=\"agree\"")
                .nth(1)
                .and_then(|rest| rest.split("</button>").next())
                .unwrap();
            let button = match turkish {
                true => "Kabul et ve bağlan",
                false => "Agree and connect",
            };
            assert!(message.contains(&format!("“{button}”")) && agree.contains(button));
            // It says what the menu shows afterwards.
            assert!(message.contains(title(true, turkish)));
            assert_ne!(title(true, turkish), title(false, turkish));
        }
    }
}
