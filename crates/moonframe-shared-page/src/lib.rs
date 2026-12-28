//! A web view an agent can read, work and take pictures of: `moonkit-page`'s
//! [`Page`](moonkit_page::Page) for the web engine a platform has.
//!
//! It takes a view the app made and shows, and leaves its look, its place and
//! its navigation to the app. WebKit on macOS, so far.

// keep-sorted start
#[cfg(any(target_os = "macos", test))]
mod waiting;
#[cfg(target_os = "macos")]
mod webkit;
// keep-sorted end

#[cfg(target_os = "macos")]
pub use webkit::{WebKitPage, refuse};
