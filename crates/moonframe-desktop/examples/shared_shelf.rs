//! Dedicated opted-in host fixture exercising PR 08 contracts end to end:
//! independent owners (Cabinet synthetic directory + Studio recordings),
//! two eligible players requiring explicit choice, fresh recipient-bound
//! grants crossing an app boundary, offline/expired/relink/revoke states,
//! and standard foreign export adapters.
//!
//! Run with `cargo run -p moonframe-desktop --example shared_shelf`.

#[cfg(unix)]
#[path = "shared_shelf/unix.rs"]
mod fixture;

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    fixture::run()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("The Cabinet WAV offer and child playback fixture requires Unix.");
}
