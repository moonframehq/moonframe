//! Turns a saved window into a Mac app and its disk image: no chat, no window
//! of its own, and no compiler.
//!
//! [`stage`] puts the app together from a [`Kit`], the matched player and
//! components that ship with Simple, and signs it ad hoc. [`Staged::check`]
//! and [`Preview`] run that very app on a store that is thrown away;
//! [`Staged::digest`] says what was previewed, whatever identity and build it
//! had. [`Staged::image`] makes the disk image, and [`publish`] moves it to
//! where the user said. Each call blocks: run them on a worker, with a
//! [`Cancel`] to stop them. What a call made is gone once it fails or what it
//! returned is dropped.

// keep-sorted start
mod cancel;
mod check;
mod digest;
mod image;
mod kit;
mod preview;
mod publish;
mod scan;
mod stage;
// keep-sorted end

pub use {
    cancel::Cancel,
    check::{CheckProblem, CheckReport},
    digest::{Digest, digest},
    image::Image,
    kit::Kit,
    preview::{Exit, Preview},
    publish::{Grant, publish},
    scan::{Problem, scan},
    stage::{Request, Staged, Values, check_title, stage},
};
use {
    moonframe_player_kit::ContentError,
    std::{io, path::Path},
};

/// Why there is no app: a sentence for the user.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the export was cancelled")]
    Cancelled,
    /// What is there now is not what the user agreed to replace.
    #[error("the file to save to changed; choose where to save again")]
    Changed,
    #[error("the exported app is not whole: {0}")]
    Content(#[from] ContentError),
    #[error("the icon is not a PNG picture")]
    Icon,
    #[error("{path}: {error}")]
    Io { path: String, error: io::Error },
    #[error("the app player that came with Simple is damaged: {0}")]
    Kit(String),
    #[error("{0}")]
    Title(String),
    #[error("{tool} failed: {said}")]
    Tool { tool: String, said: String },
    /// Never empty.
    #[error("the window cannot run in an app of its own: {}", .0.first().map_or("", |problem| &problem.message))]
    Window(Vec<Problem>),
}

/// For `map_err`: what failed at `path`.
fn at(path: &Path) -> impl Fn(io::Error) -> Error {
    move |error| Error::Io {
        path: path.display().to_string(),
        error,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
