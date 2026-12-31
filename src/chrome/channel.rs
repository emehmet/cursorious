//! The application's side of `chrome.sock`. Every profile of Chrome with our
//! extension is one channel. A call asks and waits, while events, stops and
//! other profiles come at any time.
//!
//! No lock is held while a request waits or while an event is handled, as a
//! stop comes from the main thread and from the listener for all input.
use super::bridge::{MAX_FROM_CHROME, MAX_TO_CHROME};
use crate::{presence, server, stop};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::ns_string;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    fmt, io,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        Arc, Condvar, Mutex, MutexGuard, Weak,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{
        unix::{OwnedReadHalf, OwnedWriteHalf},
        UnixStream,
    },
    sync::{
        mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender},
        Notify,
    },
};

/// What the extension has to speak.
const PROTOCOL: u64 = 1;
/// A stop wakes a request without taking its lock, so it can come too early to
/// be noticed. Then it is noticed this much later.
const LOOK: Duration = Duration::from_millis(50);
/// So many events wait at most, and only the newest stay. A call ends at fewer.
const MOST_WAITING: usize = 200;
/// A tab that the user has asked for comes up within this time.
const WANTED: Duration = Duration::from_secs(5);
/// A tab that comes up this soon after a click was brought up by the user.
const SWITCH: Duration = Duration::from_secs(1);

/// A connection that has ended so recently usually comes back by itself.
const RECENT: Duration = Duration::from_secs(60);

/// Why there is no answer.
#[derive(Debug, PartialEq)]
pub enum Failure {
    Stopped,
    /// Sent, but not answered in time. Never repeated.
    Unknown,
    /// The connection has ended.
    Gone,
    /// By the extension, or by the handler of the events.
    Refused(String),
    /// The same, but before anything was sent.
    Unsent(String),
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Failure::Stopped => "Stopped by the user.",
            Failure::Unknown => "Chrome did not answer in time. It is not known whether this took effect. Look again before you repeat it.",
            Failure::Gone => "The connection to Chrome has ended. It is not known whether the last step took effect. Look again before you repeat it.",
            Failure::Refused(why) | Failure::Unsent(why) => why,
        })
    }
}

/// What happens in Chrome without being asked for.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum Event {
    Dialog {
        tab: i64,
        dialog: u64,
        kind: String,
        text: String,
        /// The extension has answered it between two calls.
        answered: bool,
        /// Of its frame, if that has one.
        site: Option<String>,
        /// The document, for `hide`. The same in the others.
        page: Option<String>,
    },
    /// The user has answered this dialog in the tab.
    Closed {
        tab: i64,
        dialog: u64,
        accepted: bool,
    },
    Held {
        /// Goes back to the extension as it came.
        hold: Value,
        tab: i64,
        url: String,
        unsaved: bool,
        /// The site of the page that is there now.
        from: Option<String>,
    },
    Popup {
        tab: i64,
        url: String,
        sized: bool,
        post: bool,
        page: Option<String>,
        /// Not the first one right after a press.
        extra: bool,
        /// It has come between two calls.
        late: bool,
    },
    /// What the guard has refused: `pip` or `print`.
    Refused {
        tab: i64,
        what: String,
        late: bool,
    },
    Download {
        tab: i64,
        site: Option<String>,
        name: String,
        page: Option<String>,
        /// It has begun between two calls.
        late: bool,
    },
    /// The page wanted the user to choose some.
    Files {
        tab: i64,
        /// There is a field that they can be given to.
        #[serde(default)]
        takes: bool,
    },
    /// So much of what has come between two calls is not told.
    More {
        tab: i64,
        count: u64,
    },
    Detached {
        tab: i64,
    },
}
impl Event {
    pub fn tab(&self) -> i64 {
        match self {
            Event::Dialog { tab, .. }
            | Event::Closed { tab, .. }
            | Event::Held { tab, .. }
            | Event::Popup { tab, .. }
            | Event::Refused { tab, .. }
            | Event::Download { tab, .. }
            | Event::Files { tab, .. }
            | Event::More { tab, .. }
            | Event::Detached { tab } => *tab,
        }
    }
    /// It is from between two calls, and meant for the next one with this tab.
    fn is_kept(&self) -> bool {
        matches!(
            self,
            Event::Dialog { answered: true, .. }
                | Event::Download { late: true, .. }
                | Event::Popup { late: true, .. }
                | Event::Refused { late: true, .. }
                | Event::More { .. }
        )
    }
}

/// Held only to copy, add or remove an entry.
static CHANNELS: Mutex<Vec<Arc<Channel>>> = Mutex::new(Vec::new());
/// The place of a tab is its number minus one. Nothing is ever removed, so no
/// number comes twice.
static TABS: Mutex<Vec<(Weak<Channel>, i64)>> = Mutex::new(Vec::new());
/// When a connection ended last by itself, or was expected, and how many there were.
static LOST: Mutex<Option<(Instant, usize)>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every profile of Chrome that is connected now.
pub fn all() -> Vec<Arc<Channel>> {
    lock(&CHANNELS).clone()
}

/// Where a new tab belongs: the profile whose window the user had in front last,
/// or the first one. One that cannot be asked only if there is no other, so that
/// its answer says why.
pub fn for_new_tab() -> Option<Arc<Channel>> {
    let all = all();
    // Of equal ones this finds the last, so the first has to come last.
    let usable = all.iter().rev().filter(|c| c.refused.is_none());
    let best = usable.max_by_key(|c| lock(&c.state).last_front);
    best.or(all.first()).cloned()
}

/// From now on so many connections are expected for a while.
pub fn expect(count: usize) {
    let mut lost = lock(&LOST);
    // Those of several profiles end one after the other.
    let before = lost.filter(|(at, _)| at.elapsed() < RECENT);
    let count = count.max(before.map_or(0, |(_, count)| count));
    *lost = Some((Instant::now(), count));
}
/// The user has ended it, so nothing comes back.
pub fn expect_none() {
    *lock(&LOST) = None;
}
/// Whether there are fewer than a moment ago.
pub fn is_one_missing() -> bool {
    let lost = lock(&LOST).filter(|(at, _)| at.elapsed() < RECENT);
    lost.is_some_and(|(_, count)| all().len() < count)
}
/// Whether there is none, but may be one again in a moment.
pub fn is_coming_back() -> bool {
    all().is_empty() && is_one_missing()
}

/// Why `all` is empty, for the agent.
pub fn why_none() -> &'static str {
    let chrome = ns_string!("com.google.Chrome");
    let is_running =
        !NSRunningApplication::runningApplicationsWithBundleIdentifier(chrome).is_empty();
    missing(is_running, is_coming_back())
}
fn missing(is_chrome_running: bool, is_coming_back: bool) -> &'static str {
    if is_chrome_running && is_coming_back {
        "The connection to Chrome was interrupted a moment ago and is not back yet, as when Chrome or Cursorious starts again. Nothing was done. Send this again in half a minute. If it is still missing then, ask the user to choose “Connect Chrome…” in the Cursorious menu."
    } else if is_chrome_running {
        "The Cursorious extension is not connected. Ask the user to choose “Connect Chrome…” in the Cursorious menu."
    } else {
        "Chrome is not running."
    }
}

/// What the agent calls this tab. Two profiles may use the same id for theirs.
pub fn tab_number(channel: &Arc<Channel>, chrome_tab: i64) -> u32 {
    let mut tabs = lock(&TABS);
    let is_it = |(of, tab): &(Weak<Channel>, i64)| {
        *tab == chrome_tab && std::ptr::eq(of.as_ptr(), Arc::as_ptr(channel))
    };
    let place = tabs.iter().position(is_it).unwrap_or_else(|| {
        tabs.push((Arc::downgrade(channel), chrome_tab));
        tabs.len() - 1
    });
    place as u32 + 1
}
pub fn find_tab(number: u32) -> Option<(Arc<Channel>, i64)> {
    let place = number.checked_sub(1)? as usize;
    let (channel, tab) = lock(&TABS).get(place)?.clone();
    let channel = channel.upgrade()?;
    let is_gone = lock(&channel.state).gone;
    (!is_gone).then_some((channel, tab))
}

/// Whether there was a tab with this number, over a connection that has ended.
pub fn has_ended(number: u32) -> bool {
    let place = number.checked_sub(1).map(|place| place as usize);
    let known = place.and_then(|place| lock(&TABS).get(place).cloned());
    known.is_some_and(|(channel, _)| channel.upgrade().is_none_or(|c| c.is_gone()))
}

/// The answer to one request.
struct Answer {
    result: Result<Value, String>,
    /// How many events had come before it.
    events: u64,
}

#[derive(Default)]
struct State {
    /// The requests that wait, by their id.
    waiting: HashMap<u64, Option<Answer>>,
    /// Those not handled yet, with the value of the stop counter when they came.
    events: VecDeque<(u64, Event)>,
    /// What is told only to the next call with that tab.
    kept: VecDeque<Event>,
    /// How many events have come in all.
    came: u64,
    /// The active tab of the window that has the focus.
    shown: Option<i64>,
    /// When a window of this profile last had the focus. Stays when it is lost.
    last_front: Option<Instant>,
    /// The tab the user wants to see, and since when.
    wanted: Option<(i64, Instant)>,
    /// Tabs a call works in, once for every `Working`.
    used: Vec<i64>,
    gone: bool,
}
impl State {
    /// The oldest event, if fewer than `before` came ahead of it. What came
    /// before a stop is over: the extension has cancelled it.
    fn next_event(&mut self, ticket: u64, before: u64) -> Option<Event> {
        while self.came - (self.events.len() as u64) < before {
            let (stops, event) = self.events.pop_front()?;
            if stops >= ticket {
                return Some(event);
            }
        }
        None
    }
}

/// The connection to one profile of Chrome.
pub struct Channel {
    pid: i32,
    /// Why nothing can be asked: the extension speaks another protocol.
    refused: Option<String>,
    ids: AtomicU64,
    /// Never full, so that a stop does not wait.
    out: UnboundedSender<String>,
    state: Mutex<State>,
    news: Condvar,
    /// The user has disconnected Chrome.
    closed: Notify,
    /// The user wants its end, here or on the page of the extension.
    is_wanted: AtomicBool,
}

/// A call works in this tab as long as this exists.
pub struct Working {
    channel: Arc<Channel>,
    tab: i64,
}
impl Drop for Working {
    fn drop(&mut self) {
        let used = &mut lock(&self.channel.state).used;
        if let Some(place) = used.iter().position(|tab| *tab == self.tab) {
            used.swap_remove(place);
        }
    }
}

impl Channel {
    /// The process of Chrome.
    pub fn pid(&self) -> i32 {
        self.pid
    }

    pub fn is_gone(&self) -> bool {
        lock(&self.state).gone
    }
    /// Looks through the events that nobody has handled yet, as nobody can while a
    /// question is open.
    pub fn find<T>(&self, ticket: u64, wanted: impl FnMut(&Event) -> Option<T>) -> Option<T> {
        let state = lock(&self.state);
        let now = state.events.iter().filter(|(stops, _)| *stops >= ticket);
        now.map(|(_, event)| event).find_map(wanted)
    }
    /// What has come between two calls in this tab.
    pub fn take_kept(&self, chrome_tab: i64) -> Vec<Event> {
        let kept = &mut lock(&self.state).kept;
        let all = std::mem::take(kept).into_iter();
        let (its, others) = all.partition(|event| event.tab() == chrome_tab);
        *kept = others;
        Vec::from(its)
    }

    /// The user wants to see this tab, so it comes up in its window and stays there. The
    /// window comes to the front too. An older extension can only do the first.
    pub fn show(&self, chrome_tab: i64) {
        lock(&self.state).wanted = Some((chrome_tab, Instant::now()));
        self.tell("activate", json!({"tab": chrome_tab}));
        self.tell("show", json!({"tab": chrome_tab}));
    }

    /// Whether this is the active tab of the Chrome window that has the focus.
    pub fn is_shown(&self, chrome_tab: i64) -> bool {
        lock(&self.state).shown == Some(chrome_tab)
    }

    /// Until this is dropped the tab does not stay in front by itself.
    pub fn work(self: &Arc<Self>, chrome_tab: i64) -> Working {
        lock(&self.state).used.push(chrome_tab);
        Working {
            channel: self.clone(),
            tab: chrome_tab,
        }
    }

    /// Asks the extension and blocks until it answers. Events are handled one by
    /// one, those from before the request first, and their time does not count.
    /// `on_event` may send requests itself. When it fails, the wait ends.
    pub fn request(
        &self,
        ticket: u64,
        cmd: &str,
        args: Value,
        limit: Duration,
        on_event: &mut dyn FnMut(Event) -> Result<(), String>,
    ) -> Result<Value, Failure> {
        if let Some(why) = &self.refused {
            return Err(Failure::Unsent(why.clone()));
        }
        let (id, line) = self.command(ticket, cmd, args);
        if line.len() > MAX_TO_CHROME {
            return Err(Failure::Unsent(
                "This is too long for Chrome. Nothing was sent.".into(),
            ));
        }
        let before = lock(&self.state).came;
        loop {
            if stop::count() != ticket {
                return Err(Failure::Stopped);
            }
            let Some(event) = lock(&self.state).next_event(ticket, before) else {
                break;
            };
            handle(event, ticket, on_event).map_err(|e| match e {
                Failure::Refused(why) => Failure::Unsent(why),
                e => e,
            })?;
        }
        lock(&self.state).waiting.insert(id, None);
        // After the end of the channel nobody takes it, and `gone` is set.
        let _ = self.out.send(line);
        let result = self.wait(id, ticket, limit, on_event);
        lock(&self.state).waiting.remove(&id);
        result
    }

    /// Only handles what happens, for so long.
    pub fn listen(
        &self,
        ticket: u64,
        time: Duration,
        on_event: &mut dyn FnMut(Event) -> Result<(), String>,
    ) -> Result<(), Failure> {
        const NOBODY: u64 = 0;
        match self.wait(NOBODY, ticket, time, on_event) {
            Err(Failure::Unknown) | Ok(_) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn wait(
        &self,
        id: u64,
        ticket: u64,
        limit: Duration,
        on_event: &mut dyn FnMut(Event) -> Result<(), String>,
    ) -> Result<Value, Failure> {
        let mut until = Instant::now() + limit;
        let mut state = lock(&self.state);
        loop {
            if stop::count() != ticket {
                return Err(Failure::Stopped);
            }
            let answer = state.waiting.get(&id).and_then(Option::as_ref);
            // Later events belong to the next request.
            let before = answer.map_or(u64::MAX, |a| a.events);
            if let Some(event) = state.next_event(ticket, before) {
                drop(state);
                let started = Instant::now();
                handle(event, ticket, on_event)?;
                until += started.elapsed();
                state = lock(&self.state);
                continue;
            }
            if let Some(answer) = state.waiting.get_mut(&id).and_then(Option::take) {
                return answer.result.map_err(Failure::Refused);
            }
            if state.gone {
                return Err(Failure::Gone);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Failure::Unknown);
            }
            state = match self.news.wait_timeout(state, left.min(LOOK)) {
                Ok((state, _)) => state,
                Err(e) => e.into_inner().0,
            };
        }
    }

    fn command(&self, stop: u64, cmd: &str, args: Value) -> (u64, String) {
        let id = self.ids.fetch_add(1, SeqCst);
        let mut line = json!({"id": id, "stop": stop, "cmd": cmd});
        if let (Some(line), Value::Object(args)) = (line.as_object_mut(), args) {
            line.extend(args);
        }
        (id, line.to_string())
    }
    /// Sends without waiting for the answer. Takes no lock.
    fn tell(&self, cmd: &str, args: Value) {
        let (_, line) = self.command(stop::count(), cmd, args);
        let _ = self.out.send(line);
    }
    /// Takes no lock either.
    pub fn stop(&self) {
        self.tell("stop", json!({}));
        self.news.notify_all();
    }

    /// The bridge ends with it, and the extension lets every tab go.
    pub fn close(&self) {
        self.is_wanted.store(true, SeqCst);
        self.closed.notify_one();
    }

    /// The tab is let go. What has happened there is told to the next call all the same.
    pub fn release(&self, chrome_tab: i64) {
        self.tell("release", json!({"tab": chrome_tab}));
    }

    /// One line from the extension.
    fn receive(&self, line: &[u8]) {
        let Ok(mut message) = serde_json::from_slice::<Value>(line) else {
            return eprintln!("Chrome sent something that is no message.");
        };
        if self.refused.is_some() {
            return;
        }
        let Some(event) = message["event"].as_str().map(String::from) else {
            return self.answered(&mut message);
        };
        if event == "bye" {
            return self.is_wanted.store(true, SeqCst);
        }
        if event == "visible" {
            return self.came_up(&message);
        }
        if event == "detached" && message["reason"] == "canceled_by_user" {
            eprintln!("Stopped with Cancel in Chrome.");
            return stop::stop();
        }
        match serde_json::from_value::<Event>(message) {
            Ok(event) => {
                let mut state = lock(&self.state);
                if event.is_kept() {
                    state.kept.push_back(event);
                } else {
                    state.came += 1;
                    state.events.push_back((stop::count(), event));
                }
                // The first ones count as handled.
                let more = state.events.len().saturating_sub(MOST_WAITING);
                state.events.drain(..more);
                let more = state.kept.len().saturating_sub(MOST_WAITING);
                state.kept.drain(..more);
                drop(state);
                self.news.notify_all();
            }
            // Without its content, which is private.
            Err(_) => eprintln!("Chrome sent an event that is not understood: {event}"),
        }
    }

    fn answered(&self, message: &mut Value) {
        let result = match message["error"].as_str() {
            Some(why) => Err(why.to_string()),
            // Only what says so is a success, `null` included.
            None => match message.get_mut("ok") {
                Some(ok) => Ok(ok.take()),
                None => Err("Chrome sent an answer that is not understood.".into()),
            },
        };
        let mut state = lock(&self.state);
        let events = state.came;
        // Otherwise nobody waits for it, or not any more.
        if let Some(slot) = message["id"]
            .as_u64()
            .and_then(|id| state.waiting.get_mut(&id))
        {
            *slot = Some(Answer { result, events });
        }
        drop(state);
        self.news.notify_all();
    }

    /// Another tab is active in its window, or only the focus has changed: then
    /// `before` is null or the tab itself. A tab the agent works in, or one that
    /// tab has opened, goes back, unless the user has just switched to it or wants to
    /// see it.
    fn came_up(&self, message: &Value) {
        let Some(tab) = message["tab"].as_i64() else {
            return;
        };
        let before = message["before"].as_i64();
        let opener = message["opener"].as_i64();
        let (is_used, is_wanted) = {
            let mut state = lock(&self.state);
            if message["focused"] == true {
                state.shown = Some(tab);
                state.last_front = Some(Instant::now());
            } else if state.shown == Some(tab) || (before.is_some() && state.shown == before) {
                state.shown = None;
            }
            let is_it = |(of, at): &mut (i64, Instant)| *of == tab && at.elapsed() < WANTED;
            let is_wanted = before.is_some() && state.wanted.take_if(is_it).is_some();
            // The user has gone on from there, and it may not come up by itself again.
            state
                .wanted
                .take_if(|(of, _)| before == Some(*of) && *of != tab);
            let is_used = |tab: i64| state.used.contains(&tab);
            (is_used(tab) || opener.is_some_and(is_used), is_wanted)
        };
        match before {
            Some(before)
                if is_used && !is_wanted && before != tab && presence::switched_for() > SWITCH =>
            {
                self.tell("activate", json!({"tab": before}));
            }
            _ => {}
        }
    }
}

fn handle(
    event: Event,
    ticket: u64,
    on_event: &mut dyn FnMut(Event) -> Result<(), String>,
) -> Result<(), Failure> {
    let result = on_event(event);
    if stop::count() != ticket {
        return Err(Failure::Stopped);
    }
    result.map_err(Failure::Refused)
}

/// Why this extension cannot be used, if so.
fn refusal(hello: &Value) -> Option<String> {
    let theirs = hello["protocol"].as_u64().unwrap_or(0);
    let way = match theirs.cmp(&PROTOCOL) {
        std::cmp::Ordering::Equal => return None,
        std::cmp::Ordering::Less => {
            "press the round arrow on its card in chrome://extensions, which loads the new one"
        }
        std::cmp::Ordering::Greater => "update Cursorious",
    };
    Some(format!(
        "Cursorious and its extension in Chrome do not fit together. Ask the user to {way}."
    ))
}

/// Ends the channel also when its reader fails.
struct Open(Arc<Channel>);
impl Drop for Open {
    fn drop(&mut self) {
        let left = {
            let mut all = lock(&CHANNELS);
            all.retain(|c| !Arc::ptr_eq(c, &self.0));
            all.len()
        };
        match self.0.is_wanted.load(SeqCst) {
            true => expect_none(),
            false => expect(left + 1),
        }
        let mut state = lock(&self.0.state);
        state.gone = true;
        // Nobody could tell Chrome what the user says to them.
        state.events.clear();
        drop(state);
        self.0.news.notify_all();
    }
}

/// Nothing at the end, and when a line is too long.
async fn next_line(read: &mut BufReader<OwnedReadHalf>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let limit = MAX_FROM_CHROME as u64 + 1;
    read.take(limit).read_until(b'\n', &mut line).await.ok()?;
    (line.pop() == Some(b'\n')).then_some(line)
}
async fn write_lines(mut write: OwnedWriteHalf, mut lines: UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if write.write_all((line + "\n").as_bytes()).await.is_err() {
            return;
        }
    }
}

/// The bridge says which Chrome it belongs to, then the extension greets.
async fn client(stream: UnixStream, owner: u32) -> Option<()> {
    if stream.peer_cred().ok()?.uid() != owner {
        return None;
    }
    let (read, write) = stream.into_split();
    let mut read = BufReader::new(read);
    let first: Value = serde_json::from_slice(&next_line(&mut read).await?).ok()?;
    let pid = i32::try_from(first["bridge"]["pid"].as_i64()?).ok()?;
    let hello: Value = serde_json::from_slice(&next_line(&mut read).await?).ok()?;
    if hello["event"] != "hello" {
        return None;
    }
    let (out, lines) = unbounded_channel();
    let channel = Arc::new(Channel {
        pid,
        refused: refusal(&hello),
        ids: AtomicU64::new(1),
        out,
        state: Mutex::default(),
        news: Condvar::new(),
        closed: Notify::new(),
        is_wanted: AtomicBool::new(false),
    });
    let _open = Open(channel.clone());
    lock(&CHANNELS).push(channel.clone());
    let read_lines = async {
        while let Some(line) = next_line(&mut read).await {
            channel.receive(&line);
        }
    };
    tokio::select! {
        _ = read_lines => {},
        _ = write_lines(write, lines) => {},
        _ = channel.closed.notified() => {},
    }
    Some(())
}

/// Listens for the bridges Chrome starts. Fails only at the start.
pub async fn serve(dir: &Path) -> io::Result<()> {
    let (listener, owner) = server::listen(dir, "chrome.sock")?;
    loop {
        match listener.accept().await {
            Ok((stream, _)) => drop(tokio::spawn(client(stream, owner))),
            Err(e) => {
                eprintln!("A connection from Chrome failed: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{
        io::{BufRead, Write},
        os::unix::{fs::PermissionsExt, net::UnixStream as Stream},
        path::PathBuf,
        sync::atomic::AtomicI32,
        thread::{scope, sleep},
    };
    use tokio::runtime::Runtime;

    const LONG: Duration = Duration::from_secs(10);
    const SOON: Duration = Duration::from_millis(200);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    /// While nobody waits for a command, for example during a question.
    pub fn hears(channel: &Channel, event: Value) {
        channel.receive(event.to_string().as_bytes());
    }
    pub fn wait_for(what: &str, mut is_there: impl FnMut() -> bool) {
        let end = Instant::now() + LONG;
        while !is_there() {
            assert!(Instant::now() < end, "{what}");
            sleep(ms(2));
        }
    }
    fn no_event(event: Event) -> Result<(), String> {
        panic!("{event:?}")
    }

    /// The application with its socket in a folder of its own.
    pub struct Place {
        // Ends before the next test may start, and with it every channel.
        runtime: Option<Runtime>,
        dir: PathBuf,
        _alone: MutexGuard<'static, ()>,
    }
    impl Place {
        pub fn new() -> Place {
            let alone = lock(&stop::ALONE);
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let n = COUNT.fetch_add(1, SeqCst);
            let dir = std::env::temp_dir().join(format!("cu-ch-{}-{n}", std::process::id()));
            let runtime = Runtime::new().unwrap();
            let served = dir.clone();
            runtime.spawn(async move { serve(&served).await.unwrap() });
            presence::Before::default().take_back();
            Place {
                runtime: Some(runtime),
                dir,
                _alone: alone,
            }
        }
        /// One profile of Chrome with our extension.
        pub fn chrome(&self) -> Fake {
            self.chrome_with(json!({"event": "hello", "protocol": 1, "version": "1.2.0"}))
        }
        pub fn chrome_with(&self, hello: Value) -> Fake {
            // No process of this Mac has such a number.
            static PIDS: AtomicI32 = AtomicI32::new(200_000);
            let pid = PIDS.fetch_add(1, SeqCst);
            let mut stream = None;
            wait_for("nobody listens", || {
                stream = Stream::connect(self.dir.join("chrome.sock")).ok();
                stream.is_some()
            });
            let mut write = stream.unwrap();
            write.set_write_timeout(Some(LONG)).unwrap();
            writeln!(write, "{}", json!({"bridge": {"pid": pid}})).unwrap();
            writeln!(write, "{hello}").unwrap();
            let mut channel = None;
            wait_for("the channel is missing", || {
                channel = all().into_iter().find(|c| c.pid() == pid);
                channel.is_some()
            });
            Fake {
                read: std::io::BufReader::new(write.try_clone().unwrap()),
                part: Vec::new(),
                write,
                channel: channel.unwrap(),
            }
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            drop(self.runtime.take());
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The extension and the bridge.
    pub struct Fake {
        read: std::io::BufReader<Stream>,
        /// What has come of the next line.
        part: Vec<u8>,
        write: Stream,
        pub channel: Arc<Channel>,
    }
    impl Fake {
        pub fn command(&mut self) -> Value {
            self.write.set_read_timeout(Some(LONG)).unwrap();
            let mut line = String::new();
            self.read.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }
        /// The next command, if one comes soon.
        pub fn poll(&mut self) -> Option<Value> {
            // Not possible any more after `close`.
            self.write.set_read_timeout(Some(ms(5))).ok()?;
            self.read.read_until(b'\n', &mut self.part).ok()?;
            let line = std::mem::take(&mut self.part);
            serde_json::from_slice(&line).ok()
        }
        pub fn hears_nothing(&mut self) -> bool {
            self.write.set_read_timeout(Some(ms(100))).unwrap();
            let mut line = String::new();
            let is_silent = self.read.read_line(&mut line).is_err();
            assert_eq!(line, "");
            is_silent
        }
        pub fn send(&mut self, message: Value) {
            writeln!(self.write, "{message}").unwrap();
        }
        pub fn answer(&mut self, command: &Value, ok: Value) {
            self.send(json!({"id": command["id"], "ok": ok}));
        }
        pub fn fail(&mut self, command: &Value, error: &str) {
            self.send(json!({"id": command["id"], "error": error}));
        }
        /// The bridge ends.
        pub fn close(&self) {
            self.write.shutdown(std::net::Shutdown::Both).unwrap();
        }
        pub fn shows(&mut self, tab: i64, before: i64) {
            self.send(json!({"event": "visible", "tab": tab, "before": before, "focused": true}));
            let channel = self.channel.clone();
            wait_for("the tab did not come up", || channel.is_shown(tab));
        }
        pub fn waiting_events(&self) -> usize {
            lock(&self.channel.state).events.len()
        }
    }

    fn popup(tab: i64) -> Value {
        json!({"event": "popup", "tab": tab, "url": "https://a.example/", "sized": false, "post": false, "extra": false, "late": false})
    }

    #[test]
    fn only_the_user_can_open_the_socket() {
        let place = Place::new();
        let _chrome = place.chrome();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&place.dir), 0o700);
        assert_eq!(mode(&place.dir.join("chrome.sock")), 0o600);
    }

    #[test]
    fn only_the_newest_events_wait() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let late = |tab: i64| {
            let mut event = popup(tab);
            event["late"] = json!(true);
            event
        };
        for tab in 0..=200 {
            chrome.send(popup(tab));
            chrome.send(late(tab));
        }
        wait_for("not all have come", || {
            lock(&channel.state).came == 201 && !channel.take_kept(200).is_empty()
        });
        let first = |event: &Event| Some(event.tab());
        assert_eq!(chrome.waiting_events(), MOST_WAITING);
        assert_eq!(channel.find(stop::count(), first), Some(1));
        assert!(channel.take_kept(0).is_empty() && !channel.take_kept(1).is_empty());
        // What came before a stop is over.
        stop::stop();
        assert_eq!(channel.find(stop::count(), first), None);
    }

    #[test]
    fn a_request_gets_its_own_answer() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        let ask = |cmd: &'static str| {
            channel.request(ticket, cmd, json!({"tab": 7}), LONG, &mut no_event)
        };
        scope(|s| {
            let (a, b) = (s.spawn(|| ask("read")), s.spawn(|| ask("tabs")));
            let commands = [chrome.command(), chrome.command()];
            for command in commands.iter().rev() {
                assert_eq!(command["stop"], ticket);
                assert_eq!(command["tab"], 7);
                chrome.answer(command, command["cmd"].clone());
            }
            assert_eq!(a.join().unwrap(), Ok(json!("read")));
            assert_eq!(b.join().unwrap(), Ok(json!("tabs")));
        });
    }

    #[test]
    fn an_error_of_the_extension_is_passed_on() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        scope(|s| {
            let ask =
                s.spawn(|| channel.request(stop::count(), "go", json!({}), LONG, &mut no_event));
            let id = chrome.command()["id"].clone();
            chrome.send(json!({"id": id, "error": "unsaved"}));
            assert_eq!(ask.join().unwrap(), Err(Failure::Refused("unsaved".into())));
        });
    }

    #[test]
    fn an_unclear_answer_is_no_success() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let unclear = Failure::Refused("Chrome sent an answer that is not understood.".into());
        for (mut answer, expected) in [
            (json!({}), Err(&unclear)),
            (json!({"error": null}), Err(&unclear)),
            (json!({"error": 5}), Err(&unclear)),
            (json!({"ok": null}), Ok(json!(null))),
        ] {
            scope(|s| {
                let ask = s.spawn(|| {
                    channel.request(stop::count(), "press", json!({}), LONG, &mut no_event)
                });
                answer["id"] = chrome.command()["id"].clone();
                chrome.send(answer.clone());
                let result = ask.join().unwrap();
                assert_eq!(
                    result.as_ref(),
                    expected.as_ref().map_err(|e| *e),
                    "{answer}"
                );
            });
        }
    }

    #[test]
    fn an_event_arrives_while_a_request_waits() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let (send, handled) = std::sync::mpsc::channel();
        scope(|s| {
            let ask = s.spawn(move || {
                let mut events = Vec::new();
                let answer = channel.request(
                    stop::count(),
                    "press",
                    json!({"tab": 7}),
                    ms(100),
                    &mut |event| {
                        sleep(ms(200));
                        events.push(event);
                        send.send(()).unwrap();
                        Ok(())
                    },
                );
                (answer, events)
            });
            let command = chrome.command();
            chrome.send(json!({"event": "dialog", "tab": 7, "dialog": 1, "kind": "confirm", "text": "Sure?", "answered": false}));
            handled.recv().unwrap();
            chrome.answer(&command, json!({}));
            let (answer, events) = ask.join().unwrap();
            assert_eq!(answer, Ok(json!({})));
            let dialog = Event::Dialog {
                tab: 7,
                dialog: 1,
                kind: "confirm".into(),
                text: "Sure?".into(),
                answered: false,
                site: None,
                page: None,
            };
            assert_eq!(events, [dialog]);
        });
    }

    #[test]
    fn an_event_can_be_answered_with_a_request() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        scope(|s| {
            let ask = s.spawn(|| {
                channel.request(ticket, "go", json!({"tab": 7}), LONG, &mut |event| {
                    let Event::Held { hold, .. } = event else {
                        panic!("{event:?}")
                    };
                    let args = json!({"hold": hold, "allow": true});
                    let done = channel.request(ticket, "held", args, LONG, &mut no_event);
                    done.map(|_| ()).map_err(|e| e.to_string())
                })
            });
            let go = chrome.command();
            chrome.send(json!({"event": "held", "hold": 5, "tab": 7, "url": "https://a.example/", "unsaved": false}));
            let held = chrome.command();
            assert_eq!([&held["cmd"], &held["hold"]], [&json!("held"), &json!(5)]);
            // Comes after the answer, so it belongs to the request outside.
            chrome.answer(&held, json!({}));
            chrome.answer(&go, json!({}));
            assert_eq!(ask.join().unwrap(), Ok(json!({})));
        });
    }

    #[test]
    fn an_event_after_the_answer_waits_for_the_next_request() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let mut tabs = Vec::new();
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        scope(|s| {
            let (send, came) = std::sync::mpsc::channel();
            let (channel, tabs) = (&channel, &mut tabs);
            let ask = s.spawn(move || {
                channel.request(stop::count(), "read", json!({}), LONG, &mut |event| {
                    let Event::Popup { tab, .. } = event else {
                        panic!("{event:?}")
                    };
                    tabs.push(tab);
                    if tab == 8 {
                        came.recv().unwrap();
                    }
                    Ok(())
                })
            });
            let command = chrome.command();
            chrome.send(popup(8));
            wait_for("it was not taken", || chrome.waiting_events() == 0);
            chrome.answer(&command, json!({}));
            chrome.send(popup(9));
            wait_for("no event", || chrome.waiting_events() == 1);
            send.send(()).unwrap();
            assert_eq!(ask.join().unwrap(), Ok(json!({})));
        });
        assert_eq!(tabs, [7, 8]);
        assert_eq!(chrome.waiting_events(), 1);
    }

    #[test]
    fn an_event_that_ends_the_call_ends_the_wait() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        scope(|s| {
            let ask = s.spawn(|| {
                channel.request(ticket, "read", json!({"tab": 7}), LONG, &mut |event| {
                    assert!(matches!(event, Event::Detached { tab: 7, .. }));
                    Err("Chrome let the tab go.".into())
                })
            });
            chrome.command();
            chrome.send(json!({"event": "detached", "tab": 7, "reason": "target_closed"}));
            let gone = Failure::Refused("Chrome let the tab go.".into());
            assert_eq!(ask.join().unwrap(), Err(gone));
        });
        assert_eq!(stop::count(), ticket, "only Cancel is a stop");
    }

    #[test]
    fn silence_is_unknown_not_repeated() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let answer = chrome.channel.request(
            stop::count(),
            "press",
            json!({"tab": 7}),
            ms(100),
            &mut no_event,
        );
        assert_eq!(answer, Err(Failure::Unknown));
        let late = chrome.command();
        assert_eq!(late["cmd"], "press");
        assert!(chrome.hears_nothing());
        // An answer nobody waits for any more is no answer to the next request.
        chrome.answer(&late, json!("late"));
        let answer =
            chrome
                .channel
                .request(stop::count(), "tabs", json!({}), ms(100), &mut no_event);
        assert_eq!(answer, Err(Failure::Unknown));
    }

    #[test]
    fn a_stop_ends_the_wait() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        scope(|s| {
            let ask =
                s.spawn(|| channel.request(ticket, "read", json!({"tab": 7}), LONG, &mut no_event));
            chrome.command();
            let started = Instant::now();
            stop::stop();
            assert_eq!(ask.join().unwrap(), Err(Failure::Stopped));
            assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
        });
        let command = chrome.command();
        assert_eq!(command["cmd"], "stop");
        assert_eq!(command["stop"], ticket + 1);
    }

    #[test]
    fn a_stop_waits_for_no_question() {
        let place = Place::new();
        let mut chrome = place.chrome();
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        let answer =
            chrome
                .channel
                .request(stop::count(), "read", json!({}), LONG, &mut |_event| {
                    let started = Instant::now();
                    stop::stop();
                    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
                    Ok(())
                });
        assert_eq!(answer, Err(Failure::Stopped));
        assert_eq!(chrome.command()["cmd"], "stop");
        assert!(chrome.hears_nothing(), "the request was not sent");
    }

    #[test]
    fn a_request_of_a_stopped_call_is_not_sent() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        let ask = || channel.request(ticket, "aim", json!({"tab": 7}), LONG, &mut no_event);
        scope(|s| {
            let first = s.spawn(ask);
            let command = chrome.command();
            chrome.answer(&command, json!({}));
            assert_eq!(first.join().unwrap(), Ok(json!({})));
        });
        stop::stop();
        assert_eq!(ask(), Err(Failure::Stopped));
        assert_eq!(chrome.command()["cmd"], "stop");
        assert!(chrome.hears_nothing());
    }

    #[test]
    fn what_waited_before_a_stop_is_forgotten() {
        let place = Place::new();
        let mut chrome = place.chrome();
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        stop::stop();
        chrome.send(popup(8));
        wait_for("no event", || chrome.waiting_events() == 2);
        let mut tabs = Vec::new();
        let _ = chrome
            .channel
            .request(stop::count(), "tabs", json!({}), ms(50), &mut |event| {
                if let Event::Popup { tab, .. } = event {
                    tabs.push(tab);
                }
                Ok(())
            });
        assert_eq!(tabs, [8]);
    }

    #[test]
    fn a_closed_socket_is_gone() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ask = || channel.request(stop::count(), "read", json!({}), LONG, &mut no_event);
        scope(|s| {
            let waiting = s.spawn(ask);
            chrome.command();
            chrome.write.shutdown(std::net::Shutdown::Both).unwrap();
            assert_eq!(waiting.join().unwrap(), Err(Failure::Gone));
        });
        assert_eq!(ask(), Err(Failure::Gone));

        // What it still wanted leads to no question any more.
        let mut chrome = place.chrome();
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        chrome.write.shutdown(std::net::Shutdown::Both).unwrap();
        wait_for("it is still open", || lock(&chrome.channel.state).gone);
        let late = chrome
            .channel
            .request(stop::count(), "read", json!({}), LONG, &mut no_event);
        assert_eq!(late, Err(Failure::Gone));

        wait_for("it is still offered", || {
            !all().iter().any(|c| Arc::ptr_eq(c, &channel))
        });
    }

    #[test]
    fn another_protocol_is_refused() {
        let place = Place::new();
        for (protocol, side) in [
            (json!(2), "Ask the user to update Cursorious."),
            (
                json!(0),
                "Ask the user to press the round arrow on its card in chrome://extensions, which loads the new one.",
            ),
            (
                json!(null),
                "Ask the user to press the round arrow on its card in chrome://extensions, which loads the new one.",
            ),
        ] {
            let mut chrome = place.chrome_with(json!({"event": "hello", "protocol": protocol}));
            let answer =
                chrome
                    .channel
                    .request(stop::count(), "tabs", json!({}), LONG, &mut no_event);
            let text = answer.unwrap_err().to_string();
            assert!(text.ends_with(side), "{text}");
            assert!(chrome.hears_nothing());
        }
    }

    #[test]
    fn two_profiles_keep_their_tabs_apart() {
        let place = Place::new();
        let (one, two) = (place.chrome(), place.chrome());
        let (a, b) = (tab_number(&one.channel, 7), tab_number(&two.channel, 7));
        assert_ne!(a, b);
        assert_eq!(tab_number(&one.channel, 7), a, "it keeps its number");
        let (channel, tab) = find_tab(b).unwrap();
        assert!(Arc::ptr_eq(&channel, &two.channel));
        assert_eq!(tab, 7);
        assert!(find_tab(0).is_none());
        assert!(find_tab(u32::MAX).is_none());
        // The same profile after Chrome has connected again.
        drop((channel, two));
        wait_for("it is still there", || find_tab(b).is_none());
        let again = place.chrome();
        assert!(tab_number(&again.channel, 7) > b);
    }

    #[test]
    fn an_event_between_two_requests_waits_for_the_next() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        let mut told = 0;
        let answer = channel.request(stop::count(), "read", json!({}), ms(50), &mut |_event| {
            told += 1;
            assert!(chrome.hears_nothing(), "the request came first");
            Ok(())
        });
        assert_eq!((answer, told), (Err(Failure::Unknown), 1));
        assert_eq!(chrome.command()["cmd"], "read");
    }

    #[test]
    fn a_stop_from_the_reader_does_not_block() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let ticket = stop::count();
        scope(|s| {
            let ask =
                s.spawn(|| channel.request(ticket, "read", json!({"tab": 7}), LONG, &mut no_event));
            chrome.command();
            let started = Instant::now();
            chrome.send(json!({"event": "detached", "tab": 7, "reason": "canceled_by_user"}));
            assert_eq!(ask.join().unwrap(), Err(Failure::Stopped));
            assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
        });
        assert_eq!(stop::count(), ticket + 1);
        assert_eq!(chrome.command()["cmd"], "stop");
        // The reader still reads.
        chrome.shows(3, 7);
    }

    #[test]
    fn a_command_chrome_would_not_take_is_not_sent() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let args = json!({"text": "x".repeat(MAX_TO_CHROME)});
        let answer = chrome
            .channel
            .request(stop::count(), "insert", args, ms(100), &mut no_event);
        assert!(matches!(answer, Err(Failure::Unsent(_))), "{answer:?}");
        assert!(chrome.hears_nothing());
    }

    #[test]
    fn a_line_that_is_too_long_closes_only_its_channel() {
        let place = Place::new();
        let (mut one, mut two) = (place.chrome(), place.chrome());
        // It stops reading in the middle.
        let _ = one.write.write_all(&vec![b' '; MAX_FROM_CHROME + 2]);
        wait_for("it is still open", || lock(&one.channel.state).gone);
        two.shows(7, 3);
        place.chrome();
    }

    #[test]
    fn a_message_without_sense_ends_nothing() {
        let place = Place::new();
        let mut chrome = place.chrome();
        for message in [json!(5), json!([]), json!({}), json!({"event": "held"})] {
            chrome.send(message);
        }
        writeln!(chrome.write, "no message").unwrap();
        chrome.shows(3, 7);
    }

    #[test]
    fn only_the_tab_in_front_is_shown() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let mut visible = |tab: i64, before: Value, focused: bool| {
            chrome.send(
                json!({"event": "visible", "tab": tab, "before": before, "focused": focused}),
            );
        };
        // One for each window after the start.
        visible(3, json!(null), true);
        visible(7, json!(null), false);
        wait_for("3 is shown", || channel.is_shown(3));
        visible(8, json!(7), false);
        visible(9, json!(3), true);
        wait_for("9 is shown", || channel.is_shown(9));
        assert!(![3, 7, 8].iter().any(|tab| channel.is_shown(*tab)));
        visible(9, json!(9), false);
        wait_for("the window lost the focus", || !channel.is_shown(9));
    }

    #[test]
    fn a_tab_that_comes_up_goes_back_while_the_user_types() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let working = chrome.channel.work(7);
        presence::seen(false);
        chrome.shows(7, 3);
        let command = chrome.command();
        assert_eq!(command["cmd"], "activate");
        assert_eq!(command["tab"], 3);
        chrome.shows(3, 7);
        // Two calls may name the same tab. It is in use until both have ended.
        drop(chrome.channel.work(7));
        chrome.shows(7, 3);
        assert_eq!(chrome.command()["cmd"], "activate");
        chrome.shows(3, 7);
        drop(working);
        chrome.shows(7, 3);
        assert!(chrome.hears_nothing(), "no call works in it");
    }

    #[test]
    fn a_tab_the_user_wants_to_see_stays() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let _working = chrome.channel.work(7);
        chrome.channel.show(7);
        for cmd in ["activate", "show"] {
            let command = chrome.command();
            assert_eq!((&command["cmd"], &command["tab"]), (&json!(cmd), &json!(7)));
        }
        chrome.shows(7, 3);
        assert!(chrome.hears_nothing());
        // Only this once, and no other one.
        chrome.shows(3, 7);
        // It was active in its window already, and then the user has left it.
        chrome.channel.show(7);
        chrome.command();
        chrome.command();
        chrome.shows(3, 7);
        chrome.shows(7, 3);
        assert_eq!(chrome.command()["cmd"], "activate");
        let _other = chrome.channel.work(8);
        chrome.channel.show(7);
        chrome.command();
        chrome.command();
        chrome.shows(8, 3);
        assert_eq!(chrome.command()["cmd"], "activate");
    }

    #[test]
    fn a_tab_opened_by_the_agents_tab_goes_back() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let _working = chrome.channel.work(7);
        let opened = |tab: i64, opener: Value| json!({"event": "visible", "tab": tab, "before": 3, "focused": true, "opener": opener});
        chrome.send(opened(12, json!(7)));
        let command = chrome.command();
        assert_eq!(command["cmd"], "activate");
        assert_eq!(command["tab"], 3);
        // One the user has opened stays.
        chrome.send(opened(13, json!(null)));
        chrome.send(opened(14, json!(4)));
        assert!(chrome.hears_nothing());
        presence::seen(true);
        chrome.send(opened(15, json!(7)));
        assert!(chrome.hears_nothing(), "the user has just clicked");
    }

    #[test]
    fn a_change_of_focus_sends_nobody_back() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let _working = channel.work(7);
        let mut focus = |before: Value, focused: bool| {
            chrome.send(json!({"event": "visible", "tab": 7, "before": before, "focused": focused, "opener": 7}));
            wait_for("the focus is not followed", || {
                channel.is_shown(7) == focused
            });
        };
        focus(json!(null), true);
        focus(json!(null), false);
        focus(json!(7), true);
        focus(json!(7), false);
        assert!(chrome.hears_nothing());
    }

    #[test]
    fn a_user_who_looks_at_the_tab_during_a_question_stays_there() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let channel = chrome.channel.clone();
        let _working = channel.work(7);
        chrome.send(popup(7));
        wait_for("no event", || chrome.waiting_events() == 1);
        let _ = channel.request(stop::count(), "read", json!({}), ms(50), &mut |_event| {
            // A question is open.
            let before = presence::Before::now();
            presence::seen(true);
            chrome.shows(7, 3);
            assert!(chrome.hears_nothing());
            // Then they click "Allow".
            presence::seen(true);
            before.take_back();
            assert!(chrome.hears_nothing());
            Ok(())
        });
        assert_eq!(chrome.command()["cmd"], "read");
    }

    #[test]
    fn the_click_on_allow_is_no_switch() {
        let place = Place::new();
        let mut chrome = place.chrome();
        let _working = chrome.channel.work(7);
        let before = presence::Before::now();
        presence::seen(true);
        before.take_back();
        assert!(
            presence::quiet_for() > Duration::from_secs(1),
            "nor is it work"
        );
        chrome.shows(7, 3);
        assert_eq!(chrome.command()["cmd"], "activate");
    }

    #[test]
    fn a_closed_channel_ends_the_bridge() {
        let place = Place::new();
        let (mut one, other) = (place.chrome(), place.chrome());
        one.write.set_read_timeout(Some(LONG)).unwrap();
        one.channel.close();
        wait_for("it stays", || one.channel.is_gone());
        assert!(!other.channel.is_gone());
        // The bridge reads the end, and Chrome closes the port with it.
        assert_eq!(one.read.read_line(&mut String::new()).unwrap(), 0);
    }

    #[test]
    fn only_an_end_nobody_wanted_is_waited_for() {
        let place = Place::new();
        let end = |mut chrome: Fake, how: &dyn Fn(&mut Fake)| {
            how(&mut chrome);
            let channel = chrome.channel.clone();
            drop(chrome);
            wait_for("it ends", || channel.is_gone());
        };
        // `gone` is set right after this.
        end(place.chrome(), &|_| {});
        assert!(is_coming_back());
        end(place.chrome(), &|chrome| chrome.channel.close());
        assert!(!is_coming_back());
        end(place.chrome(), &|_| {});
        end(place.chrome(), &|chrome| {
            chrome.send(json!({"event": "bye"}));
            let channel = chrome.channel.clone();
            wait_for("it is heard", || channel.is_wanted.load(SeqCst));
        });
        assert!(!is_coming_back());

        // Of two profiles one is back earlier.
        let (one, other) = (place.chrome(), place.chrome());
        end(one, &|_| {});
        end(other, &|_| {});
        let _one = place.chrome();
        assert!(!is_coming_back() && is_one_missing());
        let _other = place.chrome();
        assert!(!is_one_missing());
    }

    #[test]
    fn a_missing_channel_says_what_to_do() {
        for is_coming_back in [true, false] {
            assert_eq!(missing(false, is_coming_back), "Chrome is not running.");
            assert!(missing(true, is_coming_back).contains("“Connect Chrome…”"));
        }
        assert!(missing(true, true).contains("Send this again"));
    }
}
