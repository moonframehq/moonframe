//! Makes an app of one exact revision: its private snapshot, the preview and
//! the image. What builds it is behind [`Maker`], so what is decided here is
//! tested where no Mac is.

use {
    super::record::Look,
    crate::{Shared, copy, lock, now_ms, versions::share},
    herdr_chat_protocol::Transcript,
    moonframe_export::{self as export, Cancel, Digest, Grant, Values},
    moonframe_player_kit::{Identity, Seed},
    serde::Serialize,
    serde_json::Value,
    std::{
        path::{Path, PathBuf},
        sync::{Arc, PoisonError},
    },
};

/// Something the creator has to change, where, and how.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Problem {
    pub(super) message: String,
    #[serde(rename = "at", skip_serializing_if = "Option::is_none")]
    pub(super) location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fix: Option<String>,
}

/// Why something was not made.
#[derive(Debug)]
pub(crate) enum Stop {
    Cancelled,
    /// The file at the destination is not the one the user agreed to replace.
    Changed,
    Problems(Vec<Problem>),
    Failed(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl From<export::Error> for Stop {
    fn from(error: export::Error) -> Self {
        match error {
            export::Error::Cancelled => Self::Cancelled,
            export::Error::Changed => Self::Changed,
            export::Error::Window(found) => Self::Problems(
                found
                    .into_iter()
                    .map(|problem| Problem {
                        location: Some(match problem.line {
                            Some(line) => format!("{}:{line}", problem.file),
                            None => problem.file,
                        }),
                        message: problem.message,
                        fix: Some(problem.fix).filter(|fix| !fix.is_empty()),
                    })
                    .collect(),
            ),
            error => Self::Failed(error.to_string()),
        }
    }
}

/// What the creator asked for.
#[derive(Clone, Debug)]
pub(crate) struct Options {
    pub(super) revision: u64,
    pub(super) look: Look,
    /// The PNG drawn for it.
    pub(super) icon: PathBuf,
    /// Whether the app starts with what the window had saved.
    pub(super) saved_values: bool,
}

/// One revision, private and never written again.
pub(crate) struct Draft {
    pub(super) options: Options,
    icon: Vec<u8>,
    window: PathBuf,
    /// Only there when the creator chose to include it.
    seed: Option<Seed>,
    /// Files of the window an app does not hold.
    pub(super) left_out: Vec<String>,
    /// Where it is, and its previews are staged.
    folder: tempfile::TempDir,
}

/// An app staged and checked, whose preview runs until this is dropped.
pub(crate) trait Trial: Send {
    fn digest(&self) -> Digest;
    /// The parts whose edits were seen to come back.
    fn exercised(&self) -> Vec<String>;
}

/// An image not yet in place.
pub(crate) trait Image: Send {
    fn digest(&self) -> Digest;
    fn publish(&self, destination: &Path, grant: &Grant) -> Result<(), Stop>;
}

/// Called once, as a preview ends: why, unless it was closed.
pub(crate) type Ended = Box<dyn FnOnce(Option<String>) + Send>;

pub(crate) trait Maker: Send + Sync {
    /// The release of the player that goes in.
    fn player(&self) -> String;
    /// The PNG drawn at `path`, which the sheet only names.
    fn icon(&self, path: &Path) -> Result<Vec<u8>, String> {
        moonframe_packages::launchers::kept_icon(path)
    }
    fn try_out(&self, draft: &Draft, cancel: &Cancel, ended: Ended)
    -> Result<Box<dyn Trial>, Stop>;
    /// The image of `draft`, whose digest must be `approved`, made in `out`.
    fn image(
        &self,
        draft: &Draft,
        app: (Identity, u64),
        approved: Digest,
        out: &Path,
        cancel: &Cancel,
    ) -> Result<Box<dyn Image>, Stop>;
}

impl Draft {
    /// Takes the saved UI `id` as `options` names it. The files' lock is let
    /// go before anything is checked.
    pub(super) fn take(
        shared: &Shared,
        maker: &dyn Maker,
        id: &str,
        options: Options,
    ) -> Result<Self, Stop> {
        let icon = maker.icon(&options.icon)?;
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        let file = folder.path().join("window.simple");
        let left_out = {
            let work = Arc::clone(&lock(shared).versions.work);
            let _work = work.lock().unwrap_or_else(PoisonError::into_inner);
            let (saved, window) = share::revision(shared, id, Some(options.revision))?;
            let home = std::env::home_dir();
            copy::Source {
                title: &options.look.title,
                from: None,
                created: now_ms(),
                transcript: &Transcript::new(""),
                window: Some(&window),
                state: saved.state.as_ref().filter(|_| options.saved_values),
                home: home.as_deref(),
            }
            .write_ui(&file, false)?
        };
        // What is staged is what a reader takes from the file, not the folder.
        let copy = copy::ui_copy(&file)?;
        let seed = match copy.state() {
            Some(Value::Object(parts)) => Some(Seed::new(parts.clone()).map_err(|error| {
                Stop::Problems(vec![Problem {
                    message: error.to_string(),
                    location: None,
                    fix: Some("Choose the app’s built-in values instead.".to_owned()),
                }])
            })?),
            Some(_) => return Err(Stop::Failed("The saved values cannot be read.".to_owned())),
            None => None,
        };
        let window = copy.unpack(&folder.path().join("copy"))?;
        Ok(Self {
            options,
            icon,
            window,
            seed,
            left_out,
            folder,
        })
    }

    pub(super) fn values(&self) -> Values {
        match &self.seed {
            Some(seed) => Values::Saved(seed.clone()),
            None => Values::BuiltIn,
        }
    }

    pub(super) fn window(&self) -> &Path {
        &self.window
    }
}

/// The player and components this app came with.
pub(super) struct Packager {
    kit: PathBuf,
}

impl Packager {
    /// The kit this app came with, or the one a developer names. Without one,
    /// or off a Mac, no app is offered.
    pub(super) fn find() -> Option<Self> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let kit = match std::env::var_os("MOONFRAME_PLAYER_KIT") {
            Some(kit) => PathBuf::from(kit),
            None => {
                let program = std::env::current_exe().ok()?;
                program.parent()?.parent()?.join("Resources/player")
            },
        };
        Self::at(kit)
    }

    pub(super) fn at(kit: PathBuf) -> Option<Self> {
        kit.join("kit.json").is_file().then_some(Self { kit })
    }

    pub(super) fn staged(
        &self,
        draft: &Draft,
        (identity, build): (Identity, u64),
        cancel: &Cancel,
    ) -> Result<export::Staged, Stop> {
        // Its files are checked each time: they are what a recipient runs.
        let kit = export::Kit::open(&self.kit, cancel)?;
        let request = export::Request {
            identity,
            title: &draft.options.look.title,
            version: &draft.options.look.version,
            build,
            icon_png: &draft.icon,
            window: draft.window(),
            values: draft.values(),
        };
        let staged = export::stage(&kit, &request, draft.folder.path(), cancel)?;
        Ok(staged)
    }
}

/// In the order they go: the preview ends before its app is removed.
struct Running {
    _preview: export::Preview,
    staged: export::Staged,
    exercised: Vec<String>,
}

impl Trial for Running {
    fn digest(&self) -> Digest {
        self.staged.digest()
    }

    fn exercised(&self) -> Vec<String> {
        self.exercised.clone()
    }
}

/// Runs the player's own check on `staged`, in a store thrown away after.
pub(super) fn check(staged: &export::Staged, cancel: &Cancel) -> Result<Vec<String>, Stop> {
    let report = staged.check(cancel)?;
    if report.ok {
        return Ok(report.exercised);
    }
    let problems = report.problems.into_iter().map(|problem| Problem {
        // One of a missing component goes on to list all there are.
        message: match problem.message.split_once("; there are: ") {
            Some((message, _)) => message.to_owned(),
            None => problem.message,
        },
        location: problem.location,
        fix: problem.fix,
    });
    Err(Stop::Problems(problems.collect()))
}

impl Maker for Packager {
    fn player(&self) -> String {
        let kit = std::fs::read(self.kit.join("kit.json")).ok();
        let kit = kit.and_then(|kit| serde_json::from_slice::<Value>(&kit).ok());
        let player = kit.and_then(|kit| Some(kit["player"].as_str()?.to_owned()));
        player.unwrap_or_default()
    }

    fn try_out(
        &self,
        draft: &Draft,
        cancel: &Cancel,
        ended: Ended,
    ) -> Result<Box<dyn Trial>, Stop> {
        // An identity of its own, so a preview never meets a person's records.
        let staged = self.staged(draft, (Identity::random(), 1), cancel)?;
        let exercised = check(&staged, cancel)?;
        let preview = export::Preview::start(&staged, move |exit| {
            ended((!exit.ok).then_some(exit.said));
        })?;
        Ok(Box::new(Running {
            _preview: preview,
            staged,
            exercised,
        }))
    }

    fn image(
        &self,
        draft: &Draft,
        app: (Identity, u64),
        approved: Digest,
        out: &Path,
        cancel: &Cancel,
    ) -> Result<Box<dyn Image>, Stop> {
        let staged = self.staged(draft, app, cancel)?;
        if staged.digest() != approved {
            return Err(Stop::Failed(
                "The app is no longer the one you previewed. Preview it again.".to_owned(),
            ));
        }
        check(&staged, cancel)?;
        Ok(Box::new(staged.image(out, cancel)?))
    }
}

impl Image for export::Image {
    fn digest(&self) -> Digest {
        export::Image::digest(self)
    }

    fn publish(&self, destination: &Path, grant: &Grant) -> Result<(), Stop> {
        Ok(export::publish(self, destination, grant)?)
    }
}
