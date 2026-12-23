//! Work in one tab of Chrome while the user works in another. Chrome starts
//! this binary as the host of our extension; see `bridge`.
pub mod bridge;
pub mod host;

/// The name under which the extension asks Chrome for this application.
pub const HOST: &str = "io.github.emehmet.cursorious";
/// Follows from `key` in extension/manifest.json.
pub const EXTENSION_ID: &str = "micgjhnmnjmbghcgalblmeeekkdnbklf";
