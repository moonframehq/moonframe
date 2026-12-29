//! `WebKitPage` on real `WKWebView`s, in a window off the screen. WebKit
//! answers on the main thread, so these run there, one after another.

#[cfg(target_os = "macos")]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    unsafe_code,
    reason = "a test, driving WebKit"
)]
#[path = "webkit/macos.rs"]
mod macos;

fn main() {
    #[cfg(target_os = "macos")]
    macos::run(
        std::env::args()
            .nth(1)
            .filter(|name| !name.starts_with('-')),
    );
}
