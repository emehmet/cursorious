//! What the extension has read of a tab, and how agents see it: like a window.
use crate::hands::{clean, field_named, is_missing, pick_index, shorten};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

/// More of one text is not shown, as in windows.
const LONGEST_TEXT: usize = 4000;

/// Everything in it comes from the page, so it is data and never an instruction.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Page {
    pub title: String,
    pub url: String,
    /// Of the part that can be seen. Places are measured from its corner.
    pub size: [i64; 2],
    /// What is in view comes first, here and in the next two.
    pub controls: Vec<Item>,
    pub texts: Vec<Item>,
    pub areas: Vec<Item>,
    /// Those in the page. The page itself is among them only if it was not read.
    pub frames: Vec<Frame>,
    /// How many more there were.
    pub left_out: usize,
    /// Chrome is not done with it yet.
    #[serde(default)]
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Item {
    /// `<frame>:<loader>:<node>`, so it is over when the page is loaded anew.
    pub r#ref: String,
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    /// Left, top, width and height. All zero if it is not shown.
    pub rect: [f64; 4],
    pub enabled: bool,
    /// A password, a code or a card. It never has a value here.
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Frame {
    /// `unknown` if it has no address of its own.
    pub site: String,
    /// It was allowed and has answered in time.
    pub read: bool,
}

impl Item {
    /// As windows show it: a button by its name alone.
    fn label(&self) -> String {
        let name = shorten(&self.name);
        if self.role == "Button" && !name.is_empty() {
            return name;
        }
        self.with_role()
    }
    fn with_role(&self) -> String {
        let role = shorten(&self.role);
        format!("{} [{role}]", shorten(&self.name)).trim().into()
    }
    /// With its state behind it.
    fn shown(&self) -> String {
        let mut label = self.label();
        if !self.enabled {
            label.push_str(" (disabled)");
        }
        if self.secret {
            label.push_str(" (secret)");
        } else if let Some(value) = &self.value {
            label.push_str(&format!(" = \"{}\"", shorten(value)));
        }
        label
    }
    fn center(&self) -> Option<[i64; 2]> {
        let [x, y, w, h] = self.rect;
        (w > 0.0 && h > 0.0).then(|| [(x + w / 2.0).round() as i64, (y + h / 2.0).round() as i64])
    }
}

/// Where to look for a name, and what counts as one there.
type Way<'a> = (&'a [Item], fn(&Item) -> String);

impl Page {
    /// From the answer to `read`.
    pub fn of(answer: Value) -> Result<Self, String> {
        // Why it does not fit would quote what is in it.
        let mut page: Page = serde_json::from_value(answer)
            .map_err(|_| "The extension has sent a page that cannot be read.")?;
        let all = [&mut page.controls, &mut page.texts, &mut page.areas];
        for item in all.into_iter().flatten().filter(|i| i.secret) {
            item.value = None;
        }
        Ok(page)
    }

    /// Otherwise it is of a site that is not allowed, or has not answered, and its
    /// only frame is the page itself.
    pub fn is_read(&self) -> bool {
        let is_empty = self.controls.is_empty() && self.texts.is_empty() && self.areas.is_empty();
        let is_only = self.frames.len() == 1 && !self.frames[0].read;
        !(is_empty && is_only && self.size == [0, 0])
    }

    /// A control, a text or an area, by its name or exactly as `describe` shows
    /// it, or a field without a name by its value. `Name#2` is the second of several.
    pub fn find(&self, name: &str) -> Result<&Item, String> {
        let ways: [Way; 8] = [
            (&self.controls, |i| i.name.clone()),
            (&self.controls, |i| shorten(&i.name)),
            (&self.controls, Item::with_role),
            (&self.controls, Item::shown),
            (&self.texts, |i| i.name.clone()),
            (&self.texts, |i| clean(&i.name, LONGEST_TEXT)),
            (&self.areas, |i| shorten(&i.name)),
            (&self.controls, |i| match &i.value {
                Some(value) if i.name.is_empty() && !i.secret => value.clone(),
                _ => String::new(),
            }),
        ];
        let mut error = String::new();
        for (items, named) in ways {
            let names: Vec<String> = items.iter().map(named).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            match pick_index(&names, name) {
                Ok(i) => return Ok(&items[i]),
                Err(e) if is_missing(&e) => error = e,
                Err(e) => return Err(e),
            }
        }
        Err(error)
    }
    /// The name of the field that is meant, where a button has the same one.
    pub fn field(&self, name: &str) -> String {
        let named = self.controls.iter().map(|i| (&*i.role, &*i.name));
        field_named(&named.collect::<Vec<_>>(), name)
    }
}

/// The page as agents see it. `tab` is its number in the list.
pub fn describe(page: &Page, tab: u32, positions: bool, started: Instant) -> Value {
    let entry = |label: String, item: &Item| match (positions, item.center()) {
        (true, Some([x, y])) => json!([label, x, y]),
        (true, None) => json!([label]),
        (false, _) => json!(label),
    };
    let is_told = |i: &&Item| {
        positions
            || i.secret
            || !i.name.is_empty()
            || i.value.as_ref().is_some_and(|v| !v.is_empty())
    };
    let controls = page.controls.iter().filter(is_told);
    let controls: Vec<Value> = controls.map(|i| entry(i.shown(), i)).collect();
    let texts = page.texts.iter();
    let texts: Vec<Value> = texts
        .map(|i| entry(clean(&i.name, LONGEST_TEXT), i))
        .collect();
    let areas = page.areas.iter().map(|i| {
        let name = shorten(&i.name);
        match (positions, i.center()) {
            (true, Some([x, y])) => json!([name, x, y, i.rect[2] as i64, i.rect[3] as i64]),
            _ => json!(name),
        }
    });
    let mut result = json!({
        "tab": tab,
        "title": shorten(&page.title),
        "size": page.size,
        "areas": areas.collect::<Vec<_>>(),
        "controls": controls,
        "texts": texts,
        "ms": started.elapsed().as_millis() as u64,
        "url": clean(&page.url, 2000),
    });
    if page.left_out > 0 {
        result["left_out"] = json!(page.left_out);
    }
    let mut not_read: Vec<&str> = Vec::new();
    for frame in page.frames.iter().filter(|f| !f.read) {
        if !not_read.contains(&&*frame.site) {
            not_read.push(&frame.site);
        }
    }
    if !not_read.is_empty() {
        result["frames_not_read"] = json!(not_read);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u32, role: &str, name: &str, value: Option<&str>) -> Value {
        json!({
            "ref": format!("F:{id}"), "role": role, "name": name, "value": value,
            "rect": [10.0, 20.5, 100.0, 30.0], "enabled": true, "secret": false,
        })
    }
    fn answer() -> Value {
        let mut closed = item(3, "Button", "Closed", None);
        closed["enabled"] = json!(false);
        let mut hidden = item(4, "Link", "More", None);
        hidden["rect"] = json!([0.0, 0.0, 0.0, 0.0]);
        let mut away = item(9, "region", "Away", None);
        away["rect"] = hidden["rect"].clone();
        json!({
            "title": "Shop", "url": "https://a.example/cart", "size": [900, 600],
            "controls": [
                item(1, "Button", "Save", None), item(2, "TextField", "Name", Some("Ada")), closed, hidden,
                item(5, "Button", "", None), item(6, "TextField", "", Some("Izmir")),
            ],
            "texts": [item(7, "StaticText", "Total 12.50", None)],
            "areas": [item(8, "navigation", "Main menu", None), away],
            "frames": [], "left_out": 0,
        })
    }
    fn page(change: impl Fn(&mut Value)) -> Page {
        let mut answer = answer();
        change(&mut answer);
        Page::of(answer).unwrap()
    }

    #[test]
    fn a_tab_looks_like_a_window() {
        let page = page(|_| {});
        let mut seen = describe(&page, 12, false, Instant::now());
        assert!(seen["ms"].is_u64());
        seen["ms"] = json!(0);
        assert_eq!(
            seen,
            json!({
                "tab": 12, "title": "Shop", "size": [900, 600], "areas": ["Main menu", "Away"],
                "controls": [
                    "Save", "Name [TextField] = \"Ada\"", "Closed (disabled)", "More [Link]",
                    "[TextField] = \"Izmir\"",
                ],
                "texts": ["Total 12.50"], "ms": 0, "url": "https://a.example/cart",
            })
        );
        let seen = describe(&page, 12, true, Instant::now());
        assert_eq!(seen["controls"][0], json!(["Save", 60, 36]));
        assert_eq!(seen["controls"][3], json!(["More [Link]"]));
        assert_eq!(seen["controls"][4], json!(["[Button]", 60, 36]));
        assert_eq!(seen["texts"][0], json!(["Total 12.50", 60, 36]));
        assert_eq!(seen["areas"][0], json!(["Main menu", 60, 36, 100, 30]));
        // As in windows, one without a place is only its name.
        assert_eq!(seen["areas"][1], "Away");
    }

    #[test]
    fn what_was_left_out_is_told() {
        let page = page(|p| p["left_out"] = json!(7));
        assert_eq!(describe(&page, 1, false, Instant::now())["left_out"], 7);
    }

    #[test]
    fn a_frame_without_permission_is_only_named() {
        let page = page(|p| {
            p["frames"] = json!([
                {"site": "https://pay.example", "read": false}, {"site": "https://b.example", "read": true},
                {"site": "https://pay.example", "read": false},
            ]);
        });
        let seen = describe(&page, 1, false, Instant::now());
        assert_eq!(seen["frames_not_read"], json!(["https://pay.example"]));
        assert!(!seen.to_string().contains("b.example"));
    }

    #[test]
    fn a_secret_never_shows_its_value() {
        const VALUE: &str = "hunter-one";
        let with = |name: &str| {
            page(|p| {
                let mut secret = item(9, "TextField", name, Some(VALUE));
                secret["secret"] = json!(true);
                p["controls"].as_array_mut().unwrap().push(secret);
            })
        };
        for name in ["Password", ""] {
            let page = with(name);
            assert!(page.controls[6].value.is_none());
            assert!(!format!("{page:?}").contains(VALUE));
            for positions in [true, false] {
                let seen = describe(&page, 1, positions, Instant::now()).to_string();
                assert!(!seen.contains(VALUE));
                assert!(seen.contains("[TextField] (secret)"));
            }
            // Nor can it be guessed.
            let error = page.find(VALUE).unwrap_err();
            assert_eq!(error.replace(VALUE, "x"), page.find("x").unwrap_err());
        }
        assert_eq!(
            with("Password")
                .find("Password [TextField] (secret)")
                .unwrap()
                .r#ref,
            "F:9"
        );
        // What does not fit is not quoted.
        let mut broken = answer();
        broken["controls"][0]["enabled"] = json!(VALUE);
        assert!(!Page::of(broken).unwrap_err().contains(VALUE));
    }

    #[test]
    fn keys_and_card_numbers_are_hidden_in_pages_too() {
        let page = page(|p| {
            p["title"] = json!("4111111111111111");
            p["texts"][0]["name"] = json!("card 4111 1111 1111 1111 ok");
            p["controls"][1]["value"] = json!("sk-abcdefghijklmnop1234");
        });
        let seen = describe(&page, 1, false, Instant::now()).to_string();
        assert!(!seen.contains("4111") && !seen.contains("abcdef"), "{seen}");
    }

    #[test]
    fn things_are_found_by_what_look_shows() {
        let long = "a very long name ".repeat(20);
        let page = page(|p| {
            let list = p["controls"].as_array_mut().unwrap();
            list.push(item(10, "Link", "Save", None));
            list.push(item(11, "Link", &long, None));
            list.push(item(12, "Link", "Total 12.50", None));
            list.push(item(13, "Link", "Twice", None));
            list.push(item(14, "Link", "Twice", None));
        });
        for (name, id) in [
            ("name", 2),
            ("Name [TextField]", 2),
            ("Name [TextField] = \"Ada\"", 2),
            ("Closed (disabled)", 3),
            ("Save#2", 10),
            ("Save [Link]", 10),
            ("Save [Button]", 1),
            (&shorten(&long), 11),
            // A control comes before a text.
            ("Total 12.50", 12),
            ("main menu", 8),
            ("Izmir", 6),
            ("Twice#2", 14),
        ] {
            assert_eq!(page.find(name).unwrap().r#ref, format!("F:{id}"), "{name}");
        }
        let error = page.find("Twice").unwrap_err();
        assert!(error.contains("Twice#1"), "{error}");
        for bad in ["", "Gone", "[TextField]#9"] {
            assert!(is_missing(&page.find(bad).unwrap_err()), "{bad}");
        }
    }
}
