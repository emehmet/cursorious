//! Shortcut names such as `cmd+shift+z`. Derived from OpenDive.
use enigo::Key;
use std::{collections::HashMap, sync::OnceLock};

static LAYOUT: OnceLock<HashMap<char, u16>> = OnceLock::new();

/// macOS terminates a process that asks for the keyboard layout off the main
/// thread, and input runs on worker threads. So it is read once at startup.
pub fn learn_layout() {
    LAYOUT.get_or_init(|| {
        "abcdefghijklmnopqrstuvwxyz0123456789-=[];',./`"
            .chars()
            .filter_map(|c| Some((c, u16::try_from(Key::Unicode(c)).ok()?)))
            .collect()
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Command,
    Control,
    Option,
    Shift,
    Return,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// F1 to F12.
    Function(u8),
    Char(char),
}

/// Modifiers first, then exactly one other key.
pub fn parse(combo: &str) -> Result<Vec<Named>, String> {
    use Named::*;
    let keys = combo
        .split('+')
        .map(|raw| {
            let name = raw.trim().to_lowercase();
            Ok(match name.as_str() {
                "cmd" | "command" | "meta" => Command,
                "ctrl" | "control" => Control,
                "alt" | "opt" | "option" => Option,
                "shift" => Shift,
                "return" | "enter" => Return,
                "esc" | "escape" => Escape,
                "tab" => Tab,
                "space" => Space,
                "backspace" => Backspace,
                "delete" | "del" | "forward_delete" => Delete,
                "home" => Home,
                "end" => End,
                "pageup" => PageUp,
                "pagedown" => PageDown,
                "up" => Up,
                "down" => Down,
                "left" => Left,
                "right" => Right,
                f if f.len() > 1
                    && f.strip_prefix('f')
                        .and_then(|n| n.parse().ok())
                        .is_some_and(|n: u8| (1..=12).contains(&n)) =>
                {
                    Function(f[1..].parse().unwrap_or(1))
                }
                other => {
                    let mut chars = other.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) if c.is_ascii_graphic() => Char(c),
                        _ => return Err(format!("Unknown key \"{raw}\".")),
                    }
                }
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let is_modifier = |k: &Named| matches!(k, Command | Control | Option | Shift);
    match keys.split_last() {
        Some((last, rest)) if !is_modifier(last) && rest.iter().all(is_modifier) => Ok(keys),
        _ => Err("Use modifiers followed by one key, for example cmd+shift+z.".into()),
    }
}

pub fn to_enigo(key: Named) -> Result<Key, String> {
    Ok(match key {
        Named::Command => Key::Meta,
        Named::Control => Key::Control,
        Named::Option => Key::Alt,
        Named::Shift => Key::Shift,
        Named::Return => Key::Return,
        Named::Escape => Key::Escape,
        Named::Tab => Key::Tab,
        Named::Space => Key::Space,
        Named::Backspace => Key::Backspace,
        Named::Delete => Key::Delete,
        Named::Home => Key::Home,
        Named::End => Key::End,
        Named::PageUp => Key::PageUp,
        Named::PageDown => Key::PageDown,
        Named::Up => Key::UpArrow,
        Named::Down => Key::DownArrow,
        Named::Left => Key::LeftArrow,
        Named::Right => Key::RightArrow,
        Named::Function(n) => Key::Other(u32::from(function(n))),
        Named::Char(c) => LAYOUT
            .get()
            .and_then(|map| map.get(&c))
            .map(|code| Key::Other(u32::from(*code)))
            .ok_or_else(|| format!("No key for \"{c}\" in this keyboard layout."))?,
    })
}

fn function(n: u8) -> u16 {
    const CODES: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
    CODES[usize::from(n.clamp(1, 12) - 1)]
}

/// The key code and modifier flags, for events sent to one process.
pub fn to_code(keys: &[Named]) -> Result<(u16, u64), String> {
    let mut flags = 0;
    let mut code = None;
    for key in keys {
        code = Some(match key {
            Named::Shift => {
                flags |= 1 << 17;
                continue;
            }
            Named::Control => {
                flags |= 1 << 18;
                continue;
            }
            Named::Option => {
                flags |= 1 << 19;
                continue;
            }
            Named::Command => {
                flags |= 1 << 20;
                continue;
            }
            Named::Return => 36,
            Named::Tab => 48,
            Named::Space => 49,
            Named::Backspace => 51,
            Named::Escape => 53,
            Named::Delete => 117,
            Named::Home => 115,
            Named::End => 119,
            Named::PageUp => 116,
            Named::PageDown => 121,
            Named::Left => 123,
            Named::Right => 124,
            Named::Down => 125,
            Named::Up => 126,
            Named::Function(n) => function(*n),
            Named::Char(c) => LAYOUT
                .get()
                .and_then(|map| map.get(c))
                .copied()
                .ok_or_else(|| format!("No key for \"{c}\" in this keyboard layout."))?,
        });
    }
    Ok((code.ok_or("No key.")?, flags))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combos_need_modifiers_then_one_key() {
        assert_eq!(parse("Cmd+Shift+Z").unwrap().len(), 3);
        assert_eq!(parse("escape").unwrap(), [Named::Escape]);
        let combo = parse("cmd+shift+left").unwrap();
        assert_eq!(to_code(&combo).unwrap(), (123, 1 << 20 | 1 << 17));
        assert_eq!(parse("shift+F5").unwrap()[1], Named::Function(5));
        assert_eq!(parse("f").unwrap(), [Named::Char('f')]);
        assert!(parse("f13").is_err());
        for bad in ["", "cmd", "a+b", "cmd+nope", "z+cmd", "cmd+"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
