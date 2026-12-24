//! Work in one tab of Chrome while the user works in another. Chrome starts
//! this binary as the host of our extension; see `bridge`.
pub mod bridge;
pub mod channel;
pub mod host;
pub mod leaving;
pub mod page;
pub mod run;
pub mod sites;
pub mod window;

use crate::{consent, lock, server::Told};
use objc2::rc::autoreleasepool;
use run::{Args, Ask, Dialogs};
use serde_json::Value;

/// The name under which the extension asks Chrome for this application.
pub const HOST: &str = "io.github.emehmet.cursorious";
/// Every one that may connect. The first follows from `key` in extension/manifest.json,
/// the second was given by the Chrome Web Store.
pub const EXTENSION_IDS: &[&str] = &[
    "micgjhnmnjmbghcgalblmeeekkdnbklf",
    "omfkfjcejiaofimeahoklbdgmlobbjjo",
];

/// Every tab is let go. Waits for nothing, as this also runs in the listener for
/// all input and on the main thread.
pub fn stop() {
    for channel in channel::all() {
        channel.stop();
    }
}

/// A call with `tab`. The user has allowed Chrome itself by now.
pub async fn call(told: &Told, args: Args, ticket: u64, ask: Ask) -> Result<Value, String> {
    let (allowed, client) = (told.allowed.clone(), told.client());
    let work = move || {
        let _last = args.last.then(lock::Last::tab);
        let mut allowed = allowed.lock().unwrap_or_else(|e| e.into_inner());
        allowed.renew(ticket);
        allowed.all = consent::allow_all_sites();
        let mut questions = Dialogs::new(ask, ticket);
        autoreleasepool(|_| run::call(&mut allowed, &mut questions, &client, &args))
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "The call failed unexpectedly.".to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_versions_agree() {
        let manifest = include_str!("../../extension/manifest.json");
        let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }
}
