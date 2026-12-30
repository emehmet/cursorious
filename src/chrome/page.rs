//! What the extension has read of a tab, and how agents see it: like a window.
use crate::hands::{clean, field_named, is_missing, pick_index, shorten};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

/// More of one text is not shown, as in windows.
const LONGEST_TEXT: usize = 4000;
/// So many equal controls in a row are told as one.
const SEVERAL: usize = 3;
/// Texts are left out only for so many characters, as an answer in one piece is clearer.
const WORTH_IT: usize = 2000;
/// Texts of two answers are compared up to this many pairs.
const MOST_PAIRS: usize = 4_000_000;
/// Stands behind a control that nothing can bring into view now.
const AWAY: &str = " (out of reach)";
const STILL_LOADING: &str = "The page is not done yet, so something may be missing here. Send wait_text for what you expect.";

/// Everything in it comes from the page, so it is data and never an instruction.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Page {
    pub title: String,
    pub url: String,
    /// Of the part that can be seen. Places are measured from its corner.
    pub size: [i64; 2],
    /// In the order of the document, here and in the next two. Too many are cut, and then
    /// what is in view is kept first.
    pub controls: Vec<Item>,
    pub texts: Vec<Item>,
    pub areas: Vec<Item>,
    /// Those in the page. The page itself is among them only if it was not read.
    pub frames: Vec<Frame>,
    /// How many more there were.
    pub left_out: usize,
    /// Controls are among them.
    #[serde(default)]
    pub controls_cut: bool,
    /// Chrome is not done with it yet.
    #[serde(default)]
    pub loading: bool,
    /// A part in view says so of itself.
    #[serde(default)]
    pub busy: bool,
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
    /// What the row around it says.
    #[serde(default)]
    pub row: Option<String>,
    /// Others have the same name, so it is told with its row.
    #[serde(default)]
    pub several: bool,
    /// Nothing can bring it into view now, as in a menu that is closed.
    #[serde(default)]
    pub away: bool,
    /// Its number in the document, wherever the page is scrolled to.
    #[serde(default)]
    pub place: usize,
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
    /// The same with the row it stands in. Empty without one.
    fn in_row(&self, label: String) -> String {
        match self.row.as_deref().map(shorten) {
            Some(row) if !row.is_empty() => format!("{label} (in \"{row}\")"),
            _ => String::new(),
        }
    }
    /// With its state behind it.
    fn stated(&self) -> String {
        let mut label = self.label();
        if !self.enabled {
            label.push_str(" (disabled)");
        }
        if self.away {
            label.push_str(AWAY);
        }
        if self.secret {
            label.push_str(" (secret)");
        } else if let Some(value) = &self.value {
            label.push_str(&format!(" = \"{}\"", shorten(value)));
        }
        label
    }
    fn shown(&self) -> String {
        let label = self.stated();
        match self.in_row(label.clone()) {
            row if row.is_empty() || !self.several => label,
            row => row,
        }
    }
    fn center(&self) -> Option<[i64; 2]> {
        let [x, y, w, h] = self.rect;
        (w > 0.0 && h > 0.0).then(|| [(x + w / 2.0).round() as i64, (y + h / 2.0).round() as i64])
    }
}

/// Whether the order is that of the document. An older extension only sends what is in
/// view first.
fn is_placed(items: &[Item]) -> bool {
    items.windows(2).all(|two| two[0].place < two[1].place)
}

/// Whether a name can be one with a row, as `in_row` gives it.
pub fn names_a_row(name: &str) -> bool {
    name.contains(" (in \"")
}

/// Where to look for a name, and what counts as one there.
type Way<'a> = (&'a [Item], fn(&Item) -> String);
/// By the first of these ways that finds the name.
fn first<'a>(ways: &[Way<'a>], name: &str) -> Result<&'a Item, String> {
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

impl Page {
    /// From the answer to `read`.
    pub fn of(answer: Value) -> Result<Self, String> {
        // Why it does not fit would quote what is in it.
        let mut page: Page = serde_json::from_value(answer)
            .map_err(|_| "The extension has sent a page that cannot be read.")?;
        let all = [&mut page.controls, &mut page.texts, &mut page.areas];
        for items in all {
            // Or `Name#2` would be another one after scrolling.
            items.sort_by_key(|i| i.place);
            for item in items.iter_mut().filter(|i| i.secret) {
                item.value = None;
            }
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
    /// Also whether it was found by its row, which still works once it is the only one
    /// left with its name.
    pub fn find_by(&self, name: &str) -> Result<(&Item, bool), String> {
        let found = self.find_as_told(name);
        match &found {
            // What was closed when it was told may be open now.
            Err(e) if is_missing(e) && name.contains(AWAY) => {
                self.find_as_told(&name.replacen(AWAY, "", 1)).or(found)
            }
            _ => found,
        }
    }
    fn find_as_told(&self, name: &str) -> Result<(&Item, bool), String> {
        let by_name = self.by_name();
        let by_row: [Way; 3] = [
            (&self.controls, |i| i.in_row(i.stated())),
            // The state may have changed since then.
            (&self.controls, |i| i.in_row(shorten(&i.name))),
            (&self.controls, |i| i.in_row(i.with_role())),
        ];
        let others: [Way; 4] = [
            (&self.texts, |i| i.name.clone()),
            (&self.texts, |i| clean(&i.name, LONGEST_TEXT)),
            (&self.areas, |i| shorten(&i.name)),
            (&self.controls, |i| match &i.value {
                Some(value) if i.name.is_empty() && !i.secret => value.clone(),
                _ => String::new(),
            }),
        ];
        let is_there = |found: &Result<&Item, String>| !matches!(found, Err(e) if is_missing(e));
        let named = first(&by_name, name);
        // Only then it can be the name of a row.
        if names_a_row(name) {
            let in_row = first(&by_row, name);
            match (is_there(&named), is_there(&in_row)) {
                // A page can give a control any name, also one that looks like this.
                (true, true) => {
                    return Err(format!("\"{name}\" is the whole name of one control and also means another one by its row, so nothing was done. Look with positions, and use the point of the one that is meant."))
                }
                (false, true) => return in_row.map(|item| (item, true)),
                _ => {}
            }
        }
        if is_there(&named) {
            return named.map(|item| (item, false));
        }
        first(&others, name).map(|item| (item, false))
    }
    fn by_name(&self) -> [Way<'_>; 4] {
        [
            (&self.controls, |i| i.name.clone()),
            (&self.controls, |i| shorten(&i.name)),
            (&self.controls, Item::with_role),
            (&self.controls, Item::stated),
        ]
    }
    /// The controls as they are told without positions. Equal ones that follow each other
    /// are one entry with the numbers `find_by` takes, such as `Show#1 to #91`. Their state
    /// stands behind, as the numbers must not change with it: `[CheckBox]#1 to #5 = "off"`.
    fn listed(&self, controls: &[&Item]) -> Vec<String> {
        let labels: Vec<String> = controls.iter().map(|i| i.shown()).collect();
        let mut listed = Vec::new();
        let mut from = 0;
        for run in labels.chunk_by(|a, b| a == b) {
            let items = &controls[from..from + run.len()];
            from += run.len();
            let name = items[0].label();
            let state = run[0].strip_prefix(&*name);
            match state.zip(self.numbers(&name, items)) {
                Some((state, first)) => {
                    let last = first + run.len() - 1;
                    listed.push(format!("{name}#{first} to #{last}{state}"));
                }
                None => listed.extend_from_slice(run),
            }
        }
        listed
    }
    /// The number of the first of these with this name, if the others follow it.
    fn numbers(&self, name: &str, items: &[&Item]) -> Option<usize> {
        if items.len() < SEVERAL || items.iter().any(|i| i.several) || names_a_row(name) {
            return None;
        }
        // Then they would be others after scrolling.
        if self.controls_cut || !is_placed(&self.controls) {
            return None;
        }
        let wanted = name.trim().to_lowercase();
        // The whole name of a control comes before a number.
        let numbered = format!("{wanted}#");
        let is_taken = |(all, named): Way| {
            let mut names = all.iter().map(named);
            names.any(|name| name.trim().to_lowercase().starts_with(&numbered))
        };
        if self.by_name().into_iter().any(is_taken) {
            return None;
        }
        let same = self.by_name().into_iter().find_map(|(all, named)| {
            let same = all
                .iter()
                .filter(|i| named(i).trim().to_lowercase() == wanted);
            Some(same.collect::<Vec<_>>()).filter(|same| !same.is_empty())
        })?;
        let place = same.iter().position(|i| std::ptr::eq(*i, items[0]))?;
        let theirs = same.get(place..place + items.len())?;
        let are_they = theirs.iter().zip(items).all(|(a, b)| std::ptr::eq(*a, *b));
        are_they.then_some(place + 1)
    }
    /// Whether it says the same as the other one, wherever things are. Where something is
    /// secret or left out nobody can tell.
    pub fn says_the_same(&self, other: &Page) -> bool {
        let is_whole = |page: &Page| {
            page.is_read() && page.left_out == 0 && !page.controls.iter().any(|i| i.secret)
        };
        // Which are kept of too many changes with scrolling.
        let contents = |page: &Page| {
            let all = [&page.controls, &page.texts, &page.areas]
                .into_iter()
                .flatten();
            let one = |i: &Item| {
                let name = (i.r#ref.clone(), i.role.clone(), i.name.clone());
                (name, i.value.clone(), i.enabled, i.away)
            };
            let mut all: Vec<_> = all.map(one).collect();
            all.sort();
            (page.title.clone(), page.url.clone(), all)
        };
        is_whole(self) && is_whole(other) && contents(self) == contents(other)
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
    let controls: Vec<Value> = match positions {
        true => controls.map(|i| entry(i.shown(), i)).collect(),
        false => {
            let listed = page.listed(&controls.collect::<Vec<_>>());
            listed.into_iter().map(Value::from).collect()
        }
    };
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
    if page.loading || page.busy {
        result["still_loading"] = json!(STILL_LOADING);
    }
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

/// What a client was told of the texts of a page last.
pub struct Known {
    texts: Vec<String>,
    /// Which frames were read, as the texts of the others are missing.
    frames: Vec<Frame>,
}
impl Known {
    /// Nothing if some of the page was left out or its order is not known, as nobody can
    /// tell then what has changed.
    pub fn of(page: &Page) -> Option<Self> {
        let texts = page.texts.iter();
        (page.left_out == 0 && is_placed(&page.texts)).then(|| Known {
            texts: texts.map(|i| clean(&i.name, LONGEST_TEXT)).collect(),
            frames: page.frames.clone(),
        })
    }
}

/// One place where the texts have changed.
#[derive(Debug, PartialEq)]
struct Change<'a> {
    /// Where the first of the new ones is, or would be.
    at: usize,
    new: &'a [String],
    gone: Vec<&'a String>,
}

/// Leaves out of an answer the texts the client has from `before` and tells the changes
/// with the text in front of each. Does nothing if that says little less than all of them,
/// or not exactly where. The order counts, as a table may only have been sorted.
pub fn leave_out(result: &mut Value, before: &Known, now: &Known) {
    if before.frames != now.frames {
        return;
    }
    let Some(changes) = changes(&before.texts, &now.texts) else {
        return;
    };
    let mut told = Vec::new();
    let mut left = now.texts.len();
    for change in &changes {
        let Some(after) = in_front(&now.texts, change.at) else {
            return;
        };
        left -= change.new.len();
        told.push(json!({"after": after, "new": change.new, "gone": change.gone}));
    }
    let told = Value::from(told);
    let length = |all: &Value| all.to_string().chars().count();
    let (all, changed) = (length(&result["texts"]), length(&told));
    if all < WORTH_IT || changed * 3 > all {
        return;
    }
    if let Some(result) = result.as_object_mut() {
        result.remove("texts");
    }
    result["texts_changed"] = told;
    result["texts_left_out"] = json!(format!("{left} texts are the same as in the last answer about this tab, in the same order, and are left out here. look gives all of them."));
}
/// The texts in front of a place, back to one that is there only once. Empty at the
/// beginning, and nothing if there is none near.
fn in_front(texts: &[String], at: usize) -> Option<&[String]> {
    const NEAR: usize = 8;
    let is_only = |text: &String| texts.iter().filter(|one| *one == text).count() == 1;
    let from = (at.saturating_sub(NEAR)..at).rev();
    let first = from.into_iter().find(|i| is_only(&texts[*i]));
    match at {
        0 => Some(&[]),
        _ => first.map(|from| &texts[from..at]),
    }
}
/// Where something has come or gone, with as much as possible left as it was.
fn changes<'a>(before: &'a [String], now: &'a [String]) -> Option<Vec<Change<'a>>> {
    let begin = before.iter().zip(now).take_while(|(a, b)| a == b).count();
    let (before, rest) = (&before[begin..], &now[begin..]);
    let ends = before.iter().rev().zip(rest.iter().rev());
    let end = ends.take_while(|(a, b)| a == b).count();
    let (before, rest) = (&before[..before.len() - end], &rest[..rest.len() - end]);
    if before.len() * rest.len() > MOST_PAIRS {
        return None;
    }
    // How many the rest from here on have in common.
    let width = rest.len() + 1;
    let mut common = vec![0u16; (before.len() + 1) * width];
    for (i, old) in before.iter().enumerate().rev() {
        for (j, new) in rest.iter().enumerate().rev() {
            common[i * width + j] = match old == new {
                true => common[(i + 1) * width + j + 1] + 1,
                false => common[(i + 1) * width + j].max(common[i * width + j + 1]),
            };
        }
    }
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < before.len() || j < rest.len() {
        let (from, mut gone) = (j, Vec::new());
        while i < before.len() || j < rest.len() {
            let is_same = i < before.len() && j < rest.len() && before[i] == rest[j];
            if is_same {
                break;
            }
            let is_gone = j == rest.len()
                || (i < before.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]);
            if is_gone {
                gone.push(&before[i]);
                i += 1;
            } else {
                j += 1;
            }
        }
        if from < j || !gone.is_empty() {
            changes.push(Change {
                at: begin + from,
                new: &rest[from..j],
                gone,
            });
        }
        // The one that is the same.
        (i, j) = (i + 1, j + 1);
    }
    Some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_controls_that_follow_each_other_are_one_entry() {
        let page = page(|answer| {
            let mut all = vec![
                item(1, "Button", "Show", None),
                item(2, "Link", "Home", None),
            ];
            all.extend((10..101).map(|id| item(id, "Button", "Show", None)));
            all.extend((200..203).map(|id| item(id, "CheckBox", "", Some("off"))));
            all.extend((300..302).map(|id| item(id, "Link", "More", None)));
            // A link counts among those with its name, whatever they are.
            all.extend((500..504).map(|id| item(id, "Link", "Show", None)));
            // One has a name that looks like a number of the others.
            all.extend((600..603).map(|id| item(id, "Button", "Room", None)));
            all.push(item(700, "Link", "Room#2", None));
            for (place, one) in all.iter_mut().enumerate() {
                one["place"] = json!(place);
            }
            answer["controls"] = json!(all);
        });
        // Where scrolling would change the numbers, none are offered.
        for change in [
            |page: &mut Page| page.controls_cut = true,
            |page: &mut Page| page.controls.iter_mut().for_each(|i| i.place = 0),
        ] {
            let mut page = page.clone();
            change(&mut page);
            let seen = describe(&page, 1, false, Instant::now());
            assert_eq!(seen["controls"].as_array().unwrap().len(), 106);
        }
        let seen = describe(&page, 1, false, Instant::now());
        assert_eq!(
            seen["controls"],
            json!([
                "Show",
                "Home [Link]",
                "Show#2 to #92",
                "[CheckBox]#1 to #3 = \"off\"",
                "More [Link]",
                "More [Link]",
                "Show [Link]#1 to #4",
                "Room",
                "Room",
                "Room",
                "Room#2 [Link]"
            ])
        );
        for (name, id) in [
            ("Show#2", 10),
            ("Show#92", 100),
            ("[CheckBox]#3", 202),
            ("Show [Link]#4", 503),
        ] {
            assert_eq!(page.find(name).unwrap().r#ref, format!("F:{id}"), "{name}");
        }
        // Each has a place of its own.
        let seen = describe(&page, 1, true, Instant::now());
        assert_eq!(seen["controls"].as_array().unwrap().len(), 106);
    }

    #[test]
    fn what_is_out_of_reach_says_so() {
        let with = |away: bool| {
            page(|answer| {
                let mut link = item(1, "Link", "Reports", None);
                link["away"] = json!(away);
                answer["controls"] = json!([link]);
            })
        };
        let (open, closed) = (with(false), with(true));
        let seen = describe(&closed, 1, false, Instant::now());
        assert_eq!(seen["controls"], json!(["Reports [Link] (out of reach)"]));
        for name in ["Reports", "Reports [Link]", "Reports [Link] (out of reach)"] {
            assert!(closed.find(name).is_ok(), "{name}");
            // The name it was told by still works once the menu is open.
            assert!(open.find(name).is_ok(), "{name}");
        }
        assert!(is_missing(&open.find("Other (out of reach)").unwrap_err()));
        // A menu that has slid in is a change.
        assert!(open.says_the_same(&open) && !open.says_the_same(&closed));
    }

    #[test]
    fn scrolling_changes_no_number_and_no_order() {
        let page = page(|answer| {
            let one = |id: u32, role: &str, name: &str, place: usize| {
                let mut one = item(id, role, name, None);
                one["place"] = json!(place);
                one
            };
            // As the extension sends it, with what is in view first.
            answer["controls"] = json!([
                one(3, "Button", "Show", 2),
                one(1, "Button", "Show", 0),
                one(2, "Button", "Show", 1)
            ]);
            answer["texts"] = json!([
                one(7, "StaticText", "In view", 1),
                one(6, "StaticText", "First", 0)
            ]);
        });
        assert_eq!(page.find("Show#3").unwrap().r#ref, "F:3");
        let seen = describe(&page, 1, false, Instant::now());
        assert_eq!(seen["texts"], json!(["First", "In view"]));
    }

    #[test]
    fn texts_the_agent_has_are_left_out() {
        let table: Vec<String> = (0..300).map(|i| format!("row {i} of it")).collect();
        let known = |texts: &[String]| Known {
            texts: texts.to_vec(),
            frames: vec![],
        };
        let told = |texts: &[String], before: &[String]| {
            let mut result = json!({"texts": texts});
            leave_out(&mut result, &known(before), &known(texts));
            result
        };
        let all = |texts: &[String]| json!({"texts": texts});
        let left_out = |result: &Value| {
            let told = result["texts_left_out"].as_str().unwrap();
            told.split(' ').next().unwrap().parse::<usize>().unwrap()
        };

        let same = told(&table, &table);
        assert!(same["texts"].is_null());
        assert_eq!((&same["texts_changed"], left_out(&same)), (&json!([]), 300));

        // A clock at the beginning, a new row in the middle and a message at the end.
        let mut now = table.clone();
        now[0] = "03:46".into();
        now.insert(150, "row 7 of it".into());
        now.remove(200);
        now.push("Saved".into());
        let some = told(&now, &table);
        assert_eq!(
            some["texts_changed"],
            json!([
                {"after": [], "new": ["03:46"], "gone": ["row 0 of it"]},
                {"after": ["row 149 of it"], "new": ["row 7 of it"], "gone": []},
                {"after": ["row 198 of it"], "new": [], "gone": ["row 199 of it"]},
                {"after": ["row 299 of it"], "new": ["Saved"], "gone": []},
            ])
        );
        assert_eq!(left_out(&some), 298);

        // The same rows in another order are something else.
        let sorted: Vec<String> = table.iter().rev().cloned().collect();
        assert_eq!(told(&sorted, &table), all(&sorted));
        // So are a short page, another one and the first one.
        assert_eq!(told(&table[..5], &table[..5]), all(&table[..5]));
        assert_eq!(told(&table, &[]), all(&table));
        let other: Vec<String> = (0..300).map(|i| format!("line {i} of that")).collect();
        assert_eq!(told(&other, &table), all(&other));
        assert_eq!(told(&[], &table), all(&[]));
    }

    #[test]
    fn a_change_says_which_row_it_is_in() {
        let orders = |closed: &[usize]| Known {
            texts: (0..150)
                .flat_map(|i| {
                    let state = match closed.contains(&i) {
                        true => "Closed",
                        false => "Open",
                    };
                    [format!("Order number {i}"), state.to_string()]
                })
                .collect(),
            frames: vec![],
        };
        let told = |before: &Known, now: &Known| {
            let mut result = json!({"texts": now.texts});
            leave_out(&mut result, before, now);
            result["texts_changed"].clone()
        };
        for i in [3, 90] {
            assert_eq!(
                told(&orders(&[]), &orders(&[i])),
                json!([{"after": [format!("Order number {i}")], "new": ["Closed"], "gone": ["Open"]}])
            );
        }
        // Where nothing around it tells the place, all of them are given.
        let mut equal = orders(&[]);
        equal.texts.extend(vec!["Open".to_string(); 40]);
        let mut now = orders(&[]);
        now.texts.extend(vec!["Open".to_string(); 40]);
        now.texts[330] = "Closed".into();
        assert!(told(&equal, &now).is_null());
    }

    #[test]
    fn what_was_not_read_is_not_gone() {
        let cut = page(|answer| answer["left_out"] = json!(4));
        assert!(Known::of(&cut).is_none());
        // Nor is what an older extension sends in another order after scrolling.
        let old = page(|answer| {
            let texts = ["In view", "First"].map(|name| item(1, "StaticText", name, None));
            answer["texts"] = json!(texts);
        });
        assert!(Known::of(&old).is_none());
        let frame = |read: bool| {
            let mut known = Known::of(&page(|_| {})).unwrap();
            known.texts = (0..300).map(|i| format!("row {i} of it")).collect();
            known.frames = vec![Frame {
                site: "https://a.example".into(),
                read,
            }];
            known
        };
        for (before, now, is_left_out) in [(true, true, true), (true, false, false)] {
            let (before, now) = (frame(before), frame(now));
            let mut result = json!({"texts": now.texts});
            leave_out(&mut result, &before, &now);
            assert_eq!(result["texts"].is_null(), is_left_out);
        }
    }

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
    impl Page {
        fn find(&self, name: &str) -> Result<&Item, String> {
            self.find_by(name).map(|(item, _)| item)
        }
    }
    fn page(change: impl Fn(&mut Value)) -> Page {
        let mut answer = answer();
        change(&mut answer);
        Page::of(answer).unwrap()
    }

    #[test]
    fn one_of_several_goes_by_its_row() {
        let page = page(|answer| {
            let mut all = vec![];
            for (id, row) in [(1, "Milk"), (2, "Bread"), (3, "Milk"), (4, "")] {
                let mut button = item(id, "Button", "Delete", None);
                button["row"] = json!(row);
                let mut done = item(10 + id, "CheckBox", "", Some("off"));
                done["row"] = json!(row);
                let mut more = item(20 + id, "Link", "More", None);
                more["row"] = json!(row);
                for one in [&mut button, &mut done, &mut more] {
                    one["several"] = json!(true);
                }
                all.extend([button, done, more]);
            }
            answer["controls"] = json!(all);
        });
        let seen = describe(&page, 1, false, Instant::now());
        assert_eq!(
            json!(seen["controls"].as_array().unwrap()[3..6]),
            json!([
                "Delete (in \"Bread\")",
                "[CheckBox] = \"off\" (in \"Bread\")",
                "More [Link] (in \"Bread\")"
            ])
        );
        assert_eq!(seen["controls"][9], "Delete");
        for (name, found) in [
            ("Delete (in \"Bread\")", "F:2"),
            ("[CheckBox] = \"off\" (in \"Bread\")", "F:12"),
            ("[CheckBox] = \"on\" (in \"Bread\")", ""),
            ("[CheckBox] (in \"Bread\")", "F:12"),
            ("More [Link] (in \"Bread\")", "F:22"),
            ("More (in \"Bread\")", "F:22"),
            ("Delete (in \"Milk\")#2", "F:3"),
            ("Delete (in \"Milk\")", ""),
            ("Delete (in \"Eggs\")", ""),
            ("Delete#2", "F:2"),
        ] {
            assert_eq!(page.find(name).map_or("", |i| &i.r#ref), found, "{name}");
        }
    }

    #[test]
    fn the_last_one_is_still_found_by_its_row() {
        let page = page(|answer| {
            let mut button = item(1, "Button", "Delete", None);
            button["row"] = json!("Bread");
            answer["controls"] = json!([button]);
        });
        let seen = describe(&page, 1, false, Instant::now());
        assert_eq!(seen["controls"], json!(["Delete"]));
        for (name, by_row) in [("Delete", false), ("Delete (in \"Bread\")", true)] {
            assert_eq!(page.find_by(name).map(|found| found.1), Ok(by_row));
        }
        assert!(page.find("Delete (in \"Milk\")").is_err());
    }

    #[test]
    fn a_name_that_looks_like_one_with_a_row_does_not_win() {
        let page = page(|answer| {
            let mut button = item(1, "Button", "Delete", None);
            button["row"] = json!("Milk");
            let link = item(2, "Link", "Delete (in \"Milk\")", None);
            let alone = item(3, "Link", "Delete (in \"Eggs\")", None);
            answer["controls"] = json!([link, button, alone]);
        });
        let error = page.find("Delete (in \"Milk\")").unwrap_err();
        assert!(error.contains("nothing was done") && !is_missing(&error));
        for name in [
            "Delete (in \"Milk\") [Link]",
            "Delete (in \"Eggs\")",
            "Delete",
        ] {
            assert!(page.find(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn a_page_that_is_not_done_says_so() {
        for (key, is_told) in [("loading", true), ("busy", true), ("title", false)] {
            let page = page(|answer| {
                if key != "title" {
                    answer[key] = json!(true);
                }
            });
            let seen = describe(&page, 1, false, Instant::now());
            assert_eq!(seen["still_loading"].is_string(), is_told, "{key}");
        }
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
