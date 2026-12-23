//! Moonbase, on Moonframe: a local-first personal knowledge base and second
//! brain whose whole window (Library, Journal, Workspace, and Agent Chat) is
//! laid out by the Luau in `app/` over Moonframe's `notes` and `acp` native
//! providers, plus a JSON vault CLI when invoked with a vault subcommand.
//!
//! `cargo run --release` opens it; `-- --check` loads it headlessly; edits to
//! `app/` show live.

use {
    moonframe::Moonframe,
    std::{path::Path, process::ExitCode},
};

/// The app's name: its folders are `~/.config/moonbase` and
/// `~/.cache/moonbase`.
const NAME: &str = "moonbase";

/// `app/`, compiled into the binary: what a copy installed anywhere runs.
#[derive(moonframe::rust_embed::RustEmbed)]
#[crate_path = "moonframe::rust_embed"]
#[folder = "app"]
#[exclude = ".DS_Store"]
#[exclude = "*/.DS_Store"]
struct AppFiles;

/// `app/` in this checkout.
const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/app");

/// Whether this binary runs from this checkout's `target/` (`cargo run`,
/// `just run`): then `app/` is read from disk and edits show live. A copy
/// installed or packaged elsewhere runs the app compiled into it.
fn from_checkout() -> bool {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../target");
    match (
        std::env::current_exe().and_then(|exe| exe.canonicalize()),
        target.canonicalize(),
    ) {
        (Ok(exe), Ok(target)) => exe.starts_with(target) && Path::new(SOURCE).is_dir(),
        _ => false,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if moonbase::cli::is_command(&args) {
        return moonbase::cli::run(&args);
    }
    let app = Moonframe::new(NAME)
        .title("Moonbase")
        .app_id("dev.moonframe.moonbase")
        .version(env!("CARGO_PKG_VERSION"))
        .updates("moonframehq/moonframe")
        .update_tags("moonbase-v")
        .icon(include_bytes!("../app/icon.png"))
        .project_dir(env!("CARGO_MANIFEST_DIR"));
    let app = if from_checkout() {
        app.app_dir(SOURCE)
    } else {
        app.embedded_app::<AppFiles>()
    };
    app
        // Make it yours: the sparkles that ask a coding agent to change this app.
        .keep(["feedback"])
        .run()
}
