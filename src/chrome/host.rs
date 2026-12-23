//! Tells Chrome which binary to start for our extension: one small file in a
//! folder that Chrome reads.
use super::{EXTENSION_ID, HOST};
use crate::turkish;
use serde_json::{json, Value};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Where Chrome looks for the hosts of this user.
#[allow(dead_code)] // Task 11
pub fn folder() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"))
}

fn file(folder: &Path) -> PathBuf {
    folder.join(format!("{HOST}.json"))
}

/// Lets our extension, and no other, start `binary`.
#[allow(dead_code)] // Task 11
pub fn connect(folder: &Path, binary: &Path) -> Result<(), String> {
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
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    });
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(file(folder), format!("{manifest:#}\n")))
        .map_err(|e| {
            if turkish() {
                format!("Chrome’un klasörüne yazılamadı: {e}")
            } else {
                format!("Could not write to Chrome’s folder: {e}")
            }
        })
}

#[allow(dead_code)] // Task 11
pub fn disconnect(folder: &Path) -> Result<(), String> {
    match std::fs::remove_file(file(folder)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(if turkish() {
            format!("Chrome’un klasöründen silinemedi: {e}")
        } else {
            format!("Could not remove the file from Chrome’s folder: {e}")
        }),
        _ => Ok(()),
    }
}

#[allow(dead_code)] // Task 11
pub fn is_connected(folder: &Path) -> bool {
    file(folder).is_file()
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

        assert!(!is_connected(&dir));
        for image in [
            "/Volumes/Cursorious/Cursorious.app/Contents/MacOS/cursorious",
            "/private/var/folders/ab/xyz/T/AppTranslocation/1234/d/Cursorious.app/Contents/MacOS/cursorious",
        ] {
            assert!(connect(&dir, Path::new(image)).is_err(), "{image}");
            assert_eq!(count(), 1);
        }

        connect(&dir, binary).unwrap();
        assert!(is_connected(&dir));
        assert_eq!(count(), 2);
        let file = std::fs::read(dir.join(format!("{HOST}.json"))).unwrap();
        let file: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(file["name"], HOST);
        assert!(!file["description"].as_str().unwrap().is_empty());
        assert_eq!(file["path"], binary.to_str().unwrap());
        assert_eq!(file["type"], "stdio");
        assert_eq!(
            file["allowed_origins"],
            json!([format!("chrome-extension://{EXTENSION_ID}/")])
        );

        disconnect(&dir).unwrap();
        assert!(!is_connected(&dir));
        assert!(dir.join("other.json").exists());
        // Nothing left to remove is not an error.
        disconnect(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
