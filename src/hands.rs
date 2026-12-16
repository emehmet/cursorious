//! The steps of one call: press, draw, type and wait in one application.
use crate::{
    ax::{self, Control, Focus, Press, Rect, Window},
    keys, policy, stop,
};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    thread::sleep,
    time::{Duration, Instant},
};

pub const MAX_STEPS: usize = 60;
const READ_LIMIT: Duration = Duration::from_millis(1500);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Names {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Ring {
    center: [f64; 2],
    radius: f64,
    items: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Press(Names),
    Click([f64; 2]),
    DoubleClick([f64; 2]),
    Drag(Vec<[f64; 2]>),
    TypeRing(Ring),
    Type(String),
    Key(String),
    Scroll([f64; 3]),
    WaitText(String),
    WaitMs(u64),
}

pub fn validate(steps: &[Step]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("Send 1 to {MAX_STEPS} steps."));
    }
    let plain = |t: &str, max: usize| {
        if t.is_empty() || t.chars().count() > max || t.chars().any(char::is_control) {
            Err(format!("Text must be 1 to {max} characters without line breaks. Use a key step for Return."))
        } else {
            Ok(())
        }
    };
    let finite = |v: &[f64]| {
        if v.iter().all(|n| n.is_finite() && n.abs() < 20_000.0) {
            Ok(())
        } else {
            Err("A number is out of range.".to_string())
        }
    };
    for step in steps {
        match step {
            Step::Press(Names::Many(n)) if n.is_empty() || n.len() > 60 => {
                return Err("Press 1 to 60 controls per step.".into())
            }
            Step::Press(_) | Step::WaitText(_) => {}
            Step::Click(p) | Step::DoubleClick(p) => finite(p)?,
            Step::Scroll(p) => finite(p)?,
            Step::Drag(points) => {
                if points.len() < 2 || points.len() > 400 {
                    return Err("A drag needs 2 to 400 points.".into());
                }
                points.iter().try_for_each(|p| finite(p))?
            }
            Step::TypeRing(r) => {
                finite(&[r.center[0], r.center[1], r.radius])?;
                if r.items.is_empty() || r.items.len() > 60 {
                    return Err("A ring needs 1 to 60 items.".into());
                }
                r.items.iter().try_for_each(|t| plain(t, 20))?
            }
            Step::Type(t) => plain(t, 2000)?,
            Step::Key(k) => keys::parse(k).map(|_| ())?,
            Step::WaitMs(n) if *n > 5000 => return Err("Wait at most 5000 ms.".into()),
            Step::WaitMs(_) => {}
        }
    }
    Ok(())
}

pub fn look(pid: i32, positions: bool, started: Instant) -> Result<Value, String> {
    let window = ax::read_window(pid, READ_LIMIT)?;
    let origin = window.rect;
    let place = |rect: Option<Rect>| {
        let (x, y) = rect?.center();
        Some([(x - origin.x).round() as i64, (y - origin.y).round() as i64])
    };
    let entry = |label: String, rect: Option<Rect>| match place(rect) {
        Some(at) => json!([label, at[0], at[1]]),
        None => json!([label]),
    };
    let controls: Vec<Value> = window
        .controls
        .iter()
        .filter(|c| positions || !c.name.is_empty())
        .map(|c| {
            let mut label = shorten(&c.name);
            if c.role != "Button" || c.name.is_empty() {
                label = format!("{label} [{}]", c.role).trim().to_string();
            }
            if !c.enabled {
                label.push_str(" (disabled)");
            }
            if positions {
                entry(label, c.rect())
            } else {
                json!(label)
            }
        })
        .collect();
    let texts: Vec<Value> = window
        .texts
        .iter()
        .map(|(t, rect)| {
            if positions {
                entry(shorten(t), *rect)
            } else {
                json!(shorten(t))
            }
        })
        .collect();
    Ok(json!({
        "title": shorten(&window.title),
        "size": [origin.w as i64, origin.h as i64],
        "texts": texts,
        "controls": controls,
        "ms": started.elapsed().as_millis() as u64,
    }))
}

/// A known issuer prefix and the checksum every payment card number passes.
fn is_card(digits: &str) -> bool {
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| match (u32::from(b - b'0'), i % 2) {
            (d, 0) => d,
            (d, _) if d > 4 => d * 2 - 9,
            (d, _) => d * 2,
        })
        .sum();
    // Issuer prefixes in use: 3, 4, 5, 6, 9 and 2221 to 2720.
    let issuer = digits.get(..4).and_then(|p| p.parse::<u32>().ok());
    let known = issuer.is_some_and(|p| matches!(p, 3000..=6999 | 9000..=9999 | 2221..=2720));
    known && (13..=19).contains(&digits.len()) && sum.is_multiple_of(10)
}

/// Window text goes to the client, so keys and card numbers are left out.
fn hide_secrets(text: &str) -> String {
    const PREFIXES: &[&str] = &[
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "aiza",
        "akia",
    ];
    let only_digits = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    let mut words: Vec<&str> = text.split(' ').collect();
    for word in &mut words {
        let lower = word.to_lowercase();
        let plain = word.replace('-', "");
        if (word.len() >= 16 && PREFIXES.iter().any(|p| lower.starts_with(p)))
            || (only_digits(&plain) && is_card(&plain))
        {
            *word = "[hidden]";
        }
    }
    // Card numbers are usually written in groups of four.
    for i in 0..words.len().saturating_sub(3) {
        let group = &words[i..i + 4];
        if group.iter().all(|w| w.len() == 4 && only_digits(w)) && is_card(&group.concat()) {
            words[i..i + 4].fill("[hidden]");
        }
    }
    words.join(" ")
}

fn shorten(text: &str) -> String {
    let text = hide_secrets(&text.replace(['\n', '\r'], " "));
    match text.char_indices().nth(160) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// Exact name, ignoring case. `Name#2` picks the second of several.
fn pick<'a>(controls: &'a [Control], query: &str) -> Result<&'a Control, String> {
    let names: Vec<&str> = controls.iter().map(|c| c.name.as_str()).collect();
    pick_index(&names, query).map(|i| &controls[i])
}

fn pick_index(names: &[&str], query: &str) -> Result<usize, String> {
    let find = |name: &str| -> Vec<usize> {
        let wanted = name.trim().to_lowercase();
        (0..names.len())
            .filter(|i| !wanted.is_empty() && names[*i].trim().to_lowercase() == wanted)
            .collect()
    };
    match find(query).as_slice() {
        [one] => return Ok(*one),
        [] => {}
        many => {
            let n = many.len();
            return Err(format!(
                "{n} controls are named \"{query}\". Use \"{query}#1\" to \"{query}#{n}\"."
            ));
        }
    }
    if let Some((name, nth)) = query.rsplit_once('#') {
        if let Some(n) = nth.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) {
            if let Some(i) = find(name).get(n) {
                return Ok(*i);
            }
        }
    }
    Err(format!("No control is named \"{query}\"."))
}

struct Hands {
    pid: i32,
    rect: Rect,
    /// The stop counter this call started with.
    ticket: u64,
    enigo: Option<Enigo>,
}

impl Hands {
    fn check(&self) -> Result<(), String> {
        stop::keep_awake();
        if stop::count() != self.ticket {
            return Err("Stopped by the user.".into());
        }
        Ok(())
    }

    fn pause(&self, time: Duration) -> Result<(), String> {
        let until = Instant::now() + time;
        loop {
            self.check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            sleep(left.min(ms(50)));
        }
    }

    /// Brings the application forward once. If the user then switches away, the
    /// next input is refused instead of landing in the wrong window.
    fn front(&mut self) -> Result<&mut Enigo, String> {
        self.check()?;
        if self.enigo.is_none() {
            if !ax::bring_to_front(self.pid) {
                return Err("The application could not be brought to the front.".into());
            }
            self.enigo = Some(Enigo::new(&Settings::default()).map_err(|e| e.to_string())?);
        }
        if !ax::has_focus(self.pid) {
            return Err("Another application is in front now. No input was sent.".into());
        }
        self.enigo.as_mut().ok_or_else(|| "No input device.".into())
    }

    fn point(&self, p: [f64; 2]) -> Result<(f64, f64), String> {
        if p[0] < 0.0 || p[1] < 0.0 || p[0] >= self.rect.w || p[1] >= self.rect.h {
            return Err(format!("Point {p:?} is outside the window."));
        }
        Ok((self.rect.x + p[0], self.rect.y + p[1]))
    }

    /// The point must belong to this application, and an unnamed click must not
    /// get around the approval a risky control needs.
    fn uncovered(&self, at: (f64, f64), clicking: bool) -> Result<(), String> {
        match ax::at(at.0, at.1) {
            Some((pid, name)) if pid == self.pid => {
                if clicking && policy::is_risky_name(&name) {
                    return Err(format!(
                        "That point is on \"{name}\". Press it by name so the user can approve it."
                    ));
                }
                Ok(())
            }
            _ => Err("Another window covers that point. No input was sent.".into()),
        }
    }

    fn go(&mut self, at: (f64, f64)) -> Result<&mut Enigo, String> {
        let enigo = self.front()?;
        enigo
            .move_mouse(at.0.round() as i32, at.1.round() as i32, Coordinate::Abs)
            .map_err(|e| e.to_string())?;
        Ok(enigo)
    }

    fn click(&mut self, at: (f64, f64), count: usize, checked: bool) -> Result<(), String> {
        self.front()?;
        self.uncovered(at, !checked)?;
        self.go(at)?;
        sleep(ms(12));
        for _ in 0..count {
            self.front()?
                .button(Button::Left, Direction::Click)
                .map_err(|e| e.to_string())?;
            sleep(ms(30));
        }
        Ok(())
    }

    fn drag(&mut self, points: &[[f64; 2]]) -> Result<(), String> {
        let path = points
            .iter()
            .map(|p| self.point(*p))
            .collect::<Result<Vec<_>, _>>()?;
        self.front()?;
        for at in &path {
            self.uncovered(*at, false)?;
        }
        self.go(path[0])?;
        sleep(ms(15));
        self.front()?
            .button(Button::Left, Direction::Press)
            .map_err(|e| e.to_string())?;
        sleep(ms(15));
        let moved = path.windows(2).try_for_each(|pair| {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let parts = ((bx - ax).abs().max((by - ay).abs()) / 14.0)
                .ceil()
                .max(1.0);
            (1..=parts as usize).try_for_each(|i| {
                let t = i as f64 / parts;
                self.go((ax + (bx - ax) * t, ay + (by - ay) * t))?;
                sleep(ms(4));
                Ok::<(), String>(())
            })
        });
        sleep(ms(15));
        // The button is released whatever happened on the way.
        let released = match self.enigo.as_mut() {
            Some(e) => e
                .button(Button::Left, Direction::Release)
                .map_err(|e| e.to_string()),
            None => Ok(()),
        };
        sleep(ms(30));
        moved.and(released)
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        self.front()?;
        if ax::focus_in(self.pid) == Focus::Secret {
            return Err("A password field has focus. The user types passwords.".into());
        }
        self.front()?.text(text).map_err(|e| e.to_string())?;
        sleep(ms(25));
        Ok(())
    }

    fn key(&mut self, combo: &str) -> Result<(), String> {
        let keys = keys::parse(combo)?;
        if keys.contains(&keys::Named::Escape) {
            stop::sent_escape();
        }
        let keys = keys
            .into_iter()
            .map(keys::to_enigo)
            .collect::<Result<Vec<_>, _>>()?;
        let enigo = self.front()?;
        let (last, modifiers) = keys.split_last().ok_or("No key.")?;
        let mut held = Vec::new();
        let mut result = Ok(());
        for m in modifiers {
            result = enigo.key(*m, Direction::Press);
            if result.is_err() {
                break;
            }
            held.push(*m);
        }
        if result.is_ok() {
            result = enigo.key(*last, Direction::Click);
        }
        for m in held.iter().rev() {
            let _ = enigo.key(*m, Direction::Release);
        }
        sleep(ms(40));
        result.map_err(|e| e.to_string())
    }

    fn press(&mut self, window: &mut Window, names: &[String]) -> Result<(), String> {
        for (i, name) in names.iter().enumerate() {
            self.check()?;
            // Earlier presses may have changed the window, so look again once.
            if pick(&window.controls, name).is_err() {
                *window = ax::read_window(self.pid, READ_LIMIT)?;
            }
            let done = format!("{i} of {} pressed.", names.len());
            let control = pick(&window.controls, name).map_err(|e| format!("{e} {done}"))?;
            if !control.enabled {
                return Err(format!("\"{name}\" is disabled. {done}"));
            }
            match control.press() {
                Press::Done => {}
                Press::Unsupported => {
                    let at = control
                        .rect()
                        .ok_or_else(|| format!("\"{name}\" has no position. {done}"))?
                        .center();
                    self.click(at, 1, true).map_err(|e| format!("{e} {done}"))?;
                }
                Press::Unclear(code) => {
                    return Err(format!("\"{name}\" was pressed but the application did not confirm it ({code}). Look before repeating. {done}"))
                }
            }
            sleep(ms(8));
        }
        Ok(())
    }

    fn wait_text(&mut self, window: &mut Window, text: &str) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(5);
        let wanted = text.to_lowercase();
        loop {
            self.check()?;
            *window = ax::read_window(self.pid, READ_LIMIT)?;
            if window
                .texts
                .iter()
                .any(|(t, _)| t.to_lowercase().contains(&wanted))
            {
                return Ok(());
            }
            if Instant::now() > until {
                return Err(format!("\"{text}\" did not appear within 5 seconds."));
            }
            sleep(ms(60));
        }
    }
}

pub fn run(pid: i32, steps: &[Step], positions: bool, ticket: u64) -> Result<Value, String> {
    let started = Instant::now();
    let mut window = ax::read_window(pid, READ_LIMIT)?;
    let mut hands = Hands {
        pid,
        rect: window.rect,
        ticket,
        enigo: None,
    };
    for (i, step) in steps.iter().enumerate() {
        let result = match step {
            Step::Press(Names::One(n)) => hands.press(&mut window, std::slice::from_ref(n)),
            Step::Press(Names::Many(names)) => hands.press(&mut window, names),
            Step::Click(p) => hands.point(*p).and_then(|at| hands.click(at, 1, false)),
            Step::DoubleClick(p) => hands.point(*p).and_then(|at| hands.click(at, 2, false)),
            Step::Drag(points) => hands.drag(points),
            Step::TypeRing(ring) => ring.items.iter().enumerate().try_for_each(|(n, item)| {
                let angle = std::f64::consts::TAU * n as f64 / ring.items.len() as f64;
                let at = hands.point([
                    ring.center[0] + ring.radius * angle.sin(),
                    ring.center[1] - ring.radius * angle.cos(),
                ])?;
                hands.click(at, 1, false)?;
                hands.write(item)
            }),
            Step::Type(text) => hands.write(text),
            Step::Key(combo) => hands.key(combo),
            Step::Scroll([x, y, lines]) => hands.point([*x, *y]).and_then(|at| {
                hands.front()?;
                hands.uncovered(at, false)?;
                hands
                    .go(at)?
                    .scroll(lines.round() as i32, Axis::Vertical)
                    .map_err(|e| e.to_string())
            }),
            Step::WaitText(text) => hands.wait_text(&mut window, text),
            Step::WaitMs(n) => hands.pause(ms(*n)),
        };
        result.map_err(|e| format!("Step {} of {} failed: {e}", i + 1, steps.len()))?;
    }
    sleep(ms(60));
    look(pid, positions, started)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn steps(v: Value) -> Result<Vec<Step>, String> {
        let s: Vec<Step> = serde_json::from_value(v).map_err(|e| e.to_string())?;
        validate(&s).map(|_| s)
    }

    #[test]
    fn steps_are_parsed_strictly_and_bounded() {
        assert!(steps(json!([
            {"press":["All Clear","4"]},{"press":"Equals"},{"drag":[[1,2],[3,4]]},
            {"type_ring":{"center":[10,10],"radius":5,"items":["12","1"]}},
            {"key":"cmd+z"},{"scroll":[1,1,3]},{"wait_ms":10}
        ]))
        .is_ok());
        for bad in [
            json!([]),
            json!([{"shell":"ls"}]),
            json!([{"type":"two\nlines"}]),
            json!([{"drag":[[1,2]]}]),
            json!([{"key":"cmd+nope"}]),
            json!([{"wait_ms":60000}]),
            json!([{"click":[1e9,2]}]),
            json!([{"press":"A","type":"B"}]),
        ] {
            assert!(steps(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_and_card_numbers_are_hidden_but_results_are_not() {
        assert_eq!(
            shorten("card 4111 1111 1111 1111 ok"),
            "card [hidden] [hidden] [hidden] [hidden] ok"
        );
        assert_eq!(shorten("4111111111111111"), "[hidden]");
        assert!(!shorten("token sk-abcdefghijklmnop1234").contains("abcdef"));
        for plain in [
            "45 + 18",
            "12.750",
            "2048 1024 512 256",
            "2048 2048 1024 1024",
            "Call 555 1234",
        ] {
            assert_eq!(shorten(plain), plain);
        }
    }

    #[test]
    fn a_name_must_point_to_one_control() {
        let names = ["Save", "save", "Cancel", "C#"];
        assert_eq!(pick_index(&names, "cancel"), Ok(2));
        assert!(pick_index(&names, "Save").is_err());
        assert_eq!(pick_index(&names, "Save#2"), Ok(1));
        assert_eq!(pick_index(&names, "C#"), Ok(3));
        for bad in ["Save#3", "Save#0", "Gone", ""] {
            assert!(pick_index(&names, bad).is_err(), "{bad}");
        }
    }
}
