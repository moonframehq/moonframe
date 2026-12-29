//! What Mooncast asks of the system: the apps installed, those running, their
//! icons, opening one, the clipboard, and opening Mooncast itself at login.
//! Each system answers in a module of its own, all alike:
//!
//! - `apps(known)`: every app, or `None` when it cannot look; `known` holds
//!   what the last look found, by id
//! - `folders()`: the folders that change as apps come and go
//! - `icon(app)`: its icon, as a PNG of [`SIDE`] pixels
//! - `running(apps)`: the ids of those running
//! - `open(app)`
//! - `Board::read()`: the text copied since the last call and the app it is
//!   from; not what was there before, nor what is marked private
//! - `copy(text)`
//! - `login`: see [`crate::login`]

/// An icon's side in pixels: 26 points, sharp on a Retina screen.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
const SIDE: u32 = 64;

#[cfg(target_os = "linux")]
#[path = "system/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "system/macos.rs"]
mod here;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[path = "system/other.rs"]
mod here;
#[cfg(windows)]
#[path = "system/windows.rs"]
mod here;

pub(crate) use here::{Board, apps, copy, folders, icon, login, open, running};

/// Runs `command` on its own, waited for so it does not stay as a zombie.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn start(mut command: std::process::Command) {
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        },
        Err(error) => tracing::warn!("cannot start {command:?}: {error}"),
    }
}
