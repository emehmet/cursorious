//! The bridge as Chrome starts it, with a socket in a temporary folder in
//! place of the application. The folder can be set only in debug builds.
#![cfg(debug_assertions)]
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Bridge {
    child: Child,
    dir: PathBuf,
}

impl Bridge {
    fn start(name: &str) -> Bridge {
        // From the source: with any other id the binary would open its menu.
        let id = include_str!("../src/chrome/mod.rs")
            .split("EXTENSION_IDS: &[&str] = &[\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap();
        let dir = std::env::temp_dir().join(format!("cu-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_cursorious"))
            .arg(format!("chrome-extension://{id}/"))
            .env("CURSORIOUS_FOLDER", &dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Bridge { child, dir }
    }

    fn send(&mut self, message: &[u8]) {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin
            .write_all(&(message.len() as u32).to_le_bytes())
            .unwrap();
        stdin.write_all(message).unwrap();
    }

    fn accept(&self) -> BufReader<UnixStream> {
        let listener = UnixListener::bind(self.dir.join("chrome.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok((stream, _)) = listener.accept() {
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                return BufReader::new(stream);
            }
            assert!(Instant::now() < end, "the bridge did not connect");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether it ends by itself within a second, and well.
    fn ends(&mut self) -> bool {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn line(from: &mut impl BufRead) -> String {
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    line
}

/// What the extension hears first, once the application is there.
fn connected(from: &mut impl Read) {
    let mut out = [0u8; 25];
    from.read_exact(&mut out).unwrap();
    assert_eq!(&out, b"\x15\0\0\0{\"event\":\"connected\"}");
}

#[test]
fn messages_pass_in_both_directions_and_early_ones_are_kept() {
    let mut bridge = Bridge::start("both");
    // Nobody listens yet.
    bridge.send(br#"{"event":"hello"}"#);
    std::thread::sleep(Duration::from_millis(300));
    let mut app = bridge.accept();
    let first = format!("{{\"bridge\":{{\"pid\":{}}}}}\n", std::process::id());
    assert_eq!(line(&mut app), first);
    assert_eq!(line(&mut app), "{\"event\":\"hello\"}\n");

    // Longer than any buffer on the way.
    let long = format!("{{\"ok\":\"{}\"}}", "ş".repeat(1_000_000));
    bridge.send(long.as_bytes());
    assert_eq!(line(&mut app), format!("{long}\n"));

    app.get_mut()
        .write_all(b"{\"id\":1}\n{\"id\":2}\n")
        .unwrap();
    let stdout = bridge.child.stdout.as_mut().unwrap();
    connected(stdout);
    let mut out = [0u8; 24];
    stdout.read_exact(&mut out).unwrap();
    assert_eq!(&out, b"\x08\0\0\0{\"id\":1}\x08\0\0\0{\"id\":2}");

    drop(app);
    assert!(bridge.ends(), "the socket is closed");
    let mut rest = Vec::new();
    let stdout = bridge.child.stdout.as_mut().unwrap();
    stdout.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty(), "nothing but messages goes to Chrome");
}

#[test]
fn the_bridge_ends_with_chrome() {
    // While it waits for the application, also with a message in hand.
    let mut waiting = Bridge::start("wait");
    waiting.send(b"{}");
    std::thread::sleep(Duration::from_millis(300));
    drop(waiting.child.stdin.take());
    assert!(waiting.ends());

    // Connected: the last message still arrives.
    let mut connected = Bridge::start("last");
    let mut app = connected.accept();
    line(&mut app);
    connected.send(b"{\"last\":1}");
    drop(connected.child.stdin.take());
    assert_eq!(line(&mut app), "{\"last\":1}\n");
    assert!(connected.ends());
}

#[test]
fn chrome_gets_one_megabyte_and_not_a_byte_more() {
    const MAX: usize = 1024 * 1024;
    let mut bridge = Bridge::start("long");
    let mut app = bridge.accept();
    line(&mut app);
    let mut message = vec![b' '; MAX];
    message.push(b'\n');
    app.get_mut().write_all(&message).unwrap();
    let mut out = vec![0u8; 4 + MAX];
    let stdout = bridge.child.stdout.as_mut().unwrap();
    connected(stdout);
    stdout.read_exact(&mut out).unwrap();
    assert_eq!(out[..4], (MAX as u32).to_le_bytes());

    message.insert(0, b' ');
    // It may be gone before it has read all of this.
    let _ = app.get_mut().write_all(&message);
    let mut rest = Vec::new();
    let stdout = bridge.child.stdout.as_mut().unwrap();
    stdout.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
    assert_eq!(bridge.child.wait().unwrap().code(), Some(1));
}
