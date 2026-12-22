//! The starter app: Moonframe on its own `app/` folder, which the user's
//! `~/.config/moonframe` goes over. An app of your own runs the same way on
//! the library (see `moonframe init`).
//!
//! The `gpui` and `rune` features choose what draws it; `app/` is the same
//! for both. The `moonframe` dependency being on is what means GPUI: `gpui`
//! turns it on, and so does any `moonframe/<capability>` alone.

#[cfg(not(any(feature = "moonframe", feature = "rune")))]
compile_error!("choose what draws the window: the `gpui` or `rune` feature");

#[cfg(all(feature = "desktop", unix))]
mod desktop;

#[cfg(all(feature = "moonframe", not(feature = "rune")))]
use moonframe::Moonframe;
#[cfg(feature = "rune")]
use moonframe_rune::Moonframe;

fn main() -> std::process::ExitCode {
    #[cfg(all(feature = "desktop", unix))]
    match std::env::args_os().nth(1).as_deref() {
        Some(arg) if arg == std::ffi::OsStr::new("--desktop-player-peer") => {
            return desktop::serve();
        },
        Some(arg) if arg == std::ffi::OsStr::new("--desktop-player-transport-peer") => {
            return desktop::serve_controlled();
        },
        _ => {},
    }
    let app = Moonframe::starter();
    #[cfg(all(feature = "desktop", unix))]
    let app = desktop::install(app);
    app.run()
}
