//! Work in one tab of Chrome while the user works in another. Chrome starts
//! this binary as the host of our extension; see `bridge`.
pub mod bridge;
pub mod channel;
pub mod host;
pub mod page;

/// The name under which the extension asks Chrome for this application.
pub const HOST: &str = "io.github.emehmet.cursorious";
/// Follows from `key` in extension/manifest.json.
pub const EXTENSION_ID: &str = "micgjhnmnjmbghcgalblmeeekkdnbklf";

/// Every tab is let go. Waits for nothing, as this also runs in the listener for
/// all input and on the main thread.
pub fn stop() {
    for channel in channel::all() {
        channel.stop();
    }
}
