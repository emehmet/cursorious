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
        Named::Char(c) => LAYOUT
            .get()
            .and_then(|map| map.get(&c))
            .map(|code| Key::Other(u32::from(*code)))
            .ok_or_else(|| format!("No key for \"{c}\" in this keyboard layout."))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combos_need_modifiers_then_one_key() {
        assert_eq!(parse("Cmd+Shift+Z").unwrap().len(), 3);
        assert_eq!(parse("escape").unwrap(), [Named::Escape]);
        for bad in ["", "cmd", "a+b", "cmd+nope", "z+cmd", "cmd+"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
