//! Chrome starts `cursorious chrome-extension://<id>/` for our extension. This
//! process only passes messages between Chrome and the running application.
use super::EXTENSION_IDS;
use std::{
    io::{self, ErrorKind},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::UnixStream,
    sync::mpsc,
};

/// Chrome closes the port when a message to it is longer.
pub const MAX_TO_CHROME: usize = 1024 * 1024;
pub const MAX_FROM_CHROME: usize = 8 * 1024 * 1024;
/// Messages kept while the application is not there to take them.
const MAX_WAITING: usize = 1024;
/// Tells the extension that the application is there.
const CONNECTED: &[u8] = br#"{"event":"connected"}"#;
const RETRY: Duration = Duration::from_secs(2);

/// Whether Chrome started this process, and for our extension.
pub fn is_ours(arg: &str) -> bool {
    arg.strip_prefix("chrome-extension://")
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|id| EXTENSION_IDS.contains(&id))
}

fn refused(why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

/// One message from Chrome, or nothing when Chrome has closed the port.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0u8; 4];
    if r.read(&mut length[..1]).await? == 0 {
        return Ok(None);
    }
    r.read_exact(&mut length[1..]).await?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_FROM_CHROME {
        return Err(refused("The message from Chrome is too long."));
    }
    let mut message = vec![0u8; length];
    r.read_exact(&mut message).await?;
    // On the socket it would be two messages. JSON never needs one.
    if message.contains(&b'\n') {
        return Err(refused("The message from Chrome has a line break."));
    }
    Ok(Some(message))
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, message: &[u8]) -> io::Result<()> {
    if message.len() > MAX_TO_CHROME {
        return Err(refused("The message to Chrome is too long."));
    }
    w.write_all(&(message.len() as u32).to_le_bytes()).await?;
    w.write_all(message).await?;
    w.flush().await
}

/// Waits until the application runs. Only the user starts it.
async fn connect(path: &Path) -> UnixStream {
    loop {
        if let Ok(stream) = UnixStream::connect(path).await {
            return stream;
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Passes messages until Chrome or the application closes its side.
async fn pass(path: &Path, chrome: u32) -> io::Result<()> {
    let (send, mut waiting) = mpsc::channel(MAX_WAITING);
    // Reads all the time, or the end of Chrome would go unnoticed.
    let read = async move {
        let mut stdin = tokio::io::stdin();
        while let Some(mut message) = read_frame(&mut stdin).await? {
            message.push(b'\n');
            send.try_send(message)
                .map_err(|_| refused("Too many messages are waiting."))?;
        }
        Ok(())
    };
    tokio::pin!(read);
    let stream = tokio::select! {
        end = &mut read => return end,
        stream = connect(path) => stream,
    };
    // For the page of the extension. An older one knows no such event and does nothing.
    write_frame(&mut tokio::io::stdout(), CONNECTED).await?;
    let (from, mut to) = stream.into_split();
    let up = async {
        let hello = serde_json::json!({"bridge": {"pid": chrome}});
        to.write_all(format!("{hello}\n").as_bytes()).await?;
        while let Some(line) = waiting.recv().await {
            to.write_all(&line).await?;
        }
        Ok(())
    };
    let down = async {
        let (mut from, mut stdout) = (BufReader::new(from), tokio::io::stdout());
        loop {
            let mut line = Vec::new();
            let limit = MAX_TO_CHROME as u64 + 1;
            (&mut from).take(limit).read_until(b'\n', &mut line).await?;
            match line.pop() {
                Some(b'\n') => write_frame(&mut stdout, &line).await?,
                Some(_) if line.len() == MAX_TO_CHROME => {
                    return Err(refused("The message to Chrome is too long."))
                }
                _ => return Ok(()),
            }
        }
    };
    tokio::select! {
        // What Chrome sent last still arrives.
        end = async { tokio::try_join!(read, up) } => end.map(|_| ()),
        end = down => end,
    }
}

pub fn run() -> i32 {
    // Asked now: once Chrome is gone it would be another process.
    let chrome = std::os::unix::process::parent_id();
    let (Some(dir), Ok(rt)) = (
        crate::server::folder(),
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build(),
    ) else {
        return 1;
    };
    let result = rt.block_on(pass(&dir.join("chrome.sock"), chrome));
    // A pending read of standard input must not delay the exit.
    rt.shutdown_background();
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Cursorious: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::AnyThread;
    use objc2_foundation::{NSData, NSDataBase64DecodingOptions, NSString};
    use std::ffi::c_void;

    extern "C" {
        fn CC_SHA256(data: *const c_void, len: u32, digest: *mut u8) -> *mut u8;
    }

    #[test]
    fn only_our_extension_starts_the_bridge() {
        for id in EXTENSION_IDS {
            assert!(is_ours(&format!("chrome-extension://{id}/")));
        }
        assert!(!is_ours(
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"
        ));
        assert!(!is_ours("--mcp"));
    }

    #[test]
    fn the_id_belongs_to_the_key_in_the_manifest() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../extension/manifest.json")).unwrap();
        let key = NSData::initWithBase64EncodedString_options(
            NSData::alloc(),
            &NSString::from_str(manifest["key"].as_str().unwrap()),
            NSDataBase64DecodingOptions(0),
        )
        .unwrap()
        .to_vec();
        let mut digest = [0u8; 32];
        unsafe { CC_SHA256(key.as_ptr().cast(), key.len() as u32, digest.as_mut_ptr()) };
        let id: String = digest[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|half| (b'a' + half) as char)
            .collect();
        assert_eq!(id, EXTENSION_IDS[0]);
    }

    #[tokio::test]
    async fn frames_keep_their_limits() {
        let mut out = Vec::new();
        write_frame(&mut out, b"{}").await.unwrap();
        assert_eq!(out, [2, 0, 0, 0, b'{', b'}']);
        assert_eq!(read_frame(&mut &out[..]).await.unwrap().unwrap(), b"{}");
        assert!(write_frame(&mut Vec::new(), &vec![b' '; 1024 * 1024 + 1])
            .await
            .is_err());
        let long = (8 * 1024 * 1024 + 1u32).to_le_bytes();
        assert!(read_frame(&mut &long[..]).await.is_err());
        assert!(read_frame(&mut &[][..]).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn frames_that_are_cut_off_or_would_be_two_lines_are_refused() {
        for bad in [
            &[2, 0][..],
            &[2, 0, 0, 0, b'{'],
            &[3, 0, 0, 0, b'{', b'\n', b'}'],
        ] {
            assert!(read_frame(&mut &bad[..]).await.is_err(), "{bad:?}");
        }
    }
}
