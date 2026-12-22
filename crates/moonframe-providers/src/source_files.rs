//! One trusted editor's file queue and a separate host-only reviewed commit.
//! Hosts authorize the sender and roots and check that the editor is
//! still trusted before delivering each reply.
//! Only the worker resolves paths or touches the filesystem.
// keep-sorted start
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
mod commit;
mod files;
// keep-sorted end

use {
    crate::window_agent::proposal::ApprovedPatch,
    moonframe_core::{Data, Devtools, MAX_SOURCE, with_fields},
    std::{
        collections::BTreeMap,
        io,
        path::{Component, Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    },
};

const CAPACITY: usize = 8;

/// Host-only outcomes. No path or file contents cross the review channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CommitError {
    #[error("the reviewed source changed or disappeared")]
    Conflict,
    #[error("not an allowed disposable module source")]
    Denied,
    #[error("reviewed source I/O failed")]
    Io,
    #[error(
        "retain the disposable project and inspect the displaced source in .*.devtools/previous"
    )]
    Recovery,
    #[error("exclusive rename unavailable")]
    Unsupported,
}

/// Consume a host approval in a private, disposable copy. A plain owner
/// names `mods/<owner>/main.luau`. Only a component review authorizes
/// `component:<name>` for `components/<name>.luau`.
/// Supply a canonical app directory below the OS temp
/// directory and the independently authorized owner. Keep the project
/// alive through completion, including recovery on a competing save.
/// On macOS, Linux and Windows the worker moves the old file aside, checks its
/// bytes, and publishes only into a vacant slot. The name is briefly
/// absent. A private directory beside the file preserves the displaced file.
/// Other platforms return [CommitError::Unsupported].
///
/// This is separate from the editor queue. Once submitted, dropping the
/// receiver does not cancel a commit. Wake runs on the worker after the
/// result is queued. Success records publication, not a subsequent reload.
pub fn commit_reviewed(
    app: PathBuf,
    owner: &str,
    patch: ApprovedPatch,
    wake: impl FnOnce() + Send + 'static,
) -> io::Result<mpsc::Receiver<Result<(), CommitError>>> {
    let (send, result) = mpsc::sync_channel(1);
    let owner = owner.to_owned();
    thread::Builder::new()
        .name("reviewed-source".into())
        .spawn(move || {
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            let outcome = commit::run(&app, &owner, patch);
            #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
            let outcome = {
                drop((app, owner, patch));
                Err(CommitError::Unsupported)
            };
            if send.try_send(outcome).is_ok() {
                wake();
            }
        })?;
    Ok(result)
}

/// Worker events for accepted saves. A host can keep observing these after
/// revoking an editor, without exposing its paths, text or error details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveEvent {
    /// The worker has taken responsibility for the write. Closing the
    /// session from here on cannot prevent the operation.
    Started,
    /// The worker skipped this queued save after the session closed.
    Canceled,
    /// The rename succeeded. `closed` records the session state when the
    /// worker observed completion, independently of editor reply delivery.
    Written { closed: bool },
    /// Validation or I/O failed.
    Failed { closed: bool },
}

/// Serial file operations for one workspace. Dropping the handle cancels
/// queued requests. A write already in progress may still finish.
pub struct SourceFiles {
    jobs: mpsc::SyncSender<Devtools>,
    replies: mpsc::Receiver<Data>,
    closed: Arc<AtomicBool>,
}

impl SourceFiles {
    /// The overlay maps a shipped source to its relative user copy. A host
    /// with no overlay passes `|_| None`. Wake schedules a host callback.
    pub fn new(
        roots: Vec<PathBuf>,
        overlay: fn(&Path) -> Option<PathBuf>,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        Self::observe_saves(roots, overlay, wake, |ticket, event| {
            tracing::debug!(?ticket, ?event, "DevTools save");
        })
    }

    /// Like [Self::new], with a trusted observer on the worker thread.
    /// Return promptly. The optional ticket comes from the editor's reply
    /// template and is scoped to that editor. Immediate refusals go only
    /// to the submitter. No file data is forwarded to the observer.
    pub fn observe_saves(
        roots: Vec<PathBuf>,
        overlay: fn(&Path) -> Option<PathBuf>,
        wake: impl Fn() + Send + 'static,
        mut observe: impl FnMut(Option<i64>, SaveEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (jobs, requests) = mpsc::sync_channel(CAPACITY);
        let (send, replies) = mpsc::sync_channel(CAPACITY);
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        thread::Builder::new()
            .name("devtools-source".into())
            .spawn(move || {
                for request in requests {
                    let save = match &request {
                        Devtools::Save { reply, .. } => {
                            Some(reply.get("ticket").and_then(Data::as_i64))
                        },
                        _ => None,
                    };
                    if stop.load(Ordering::Acquire) {
                        if let Some(ticket) = save {
                            observe(ticket, SaveEvent::Canceled);
                        }
                        continue;
                    }
                    if let Some(ticket) = save {
                        observe(ticket, SaveEvent::Started);
                    }
                    let result = execute(&roots, overlay, &request, crate::installed());
                    let closed = stop.load(Ordering::Acquire);
                    if let Some(ticket) = save {
                        observe(
                            ticket,
                            if result.is_ok() {
                                SaveEvent::Written { closed }
                            } else {
                                SaveEvent::Failed { closed }
                            },
                        );
                    }
                    // Keep draining canceled requests even if the editor
                    // disconnected with a full reply queue.
                    if !closed
                        && send
                            .send(result.unwrap_or_else(|e| failed(&request, &e)))
                            .is_ok()
                    {
                        wake();
                    }
                }
            })?;
        Ok(Self {
            jobs,
            replies,
            closed,
        })
    }

    /// Submit a Read or Save. Deliver an immediate refusal just like any
    /// other reply, so the editor never waits for an unqueued operation.
    pub fn submit(&self, request: Devtools) -> Result<(), Data> {
        if !matches!(request, Devtools::Read { .. } | Devtools::Save { .. }) {
            return Err(Self::unavailable(&request));
        }
        self.jobs.try_send(request).map_err(|error| match error {
            mpsc::TrySendError::Full(request) => failed(&request, "source file queue is full"),
            mpsc::TrySendError::Disconnected(request) => Self::unavailable(&request),
        })
    }

    pub fn unavailable(request: &Devtools) -> Data {
        failed(request, "source file service is unavailable")
    }

    pub fn try_recv(&self) -> Option<Data> {
        self.replies.try_recv().ok()
    }
}

impl Drop for SourceFiles {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}

fn failed(request: &Devtools, error: &str) -> Data {
    let (Devtools::Read { path, reply } | Devtools::Save { path, reply, .. }) = request else {
        return Data::Nil;
    };
    with_fields(
        reply,
        BTreeMap::from([
            ("path".into(), Data::from(path.as_str())),
            ("ok".into(), Data::Bool(false)),
            ("error".into(), Data::from(error)),
        ]),
    )
}

fn execute(
    roots: &[PathBuf],
    overlay: fn(&Path) -> Option<PathBuf>,
    request: &Devtools,
    installed: Option<&crate::Installed>,
) -> Result<Data, String> {
    let (Devtools::Read { path, reply } | Devtools::Save { path, reply, .. }) = request else {
        return Err("expected a source request".to_owned());
    };
    let file = Path::new(path);
    if !file.is_absolute()
        || file.extension().is_none_or(|ext| ext != "luau")
        || file.components().any(|part| part == Component::ParentDir)
    {
        return Err("only a Luau file of the app's folders, by its whole path".to_owned());
    }
    if !roots.iter().any(|root| file.starts_with(root)) {
        return Err("that file is not in the app's folders".to_owned());
    }
    let mut fields = BTreeMap::from([("path".into(), Data::from(path.as_str()))]);
    let mut target = file.to_owned();
    let mut allowed = roots;
    if let Some(install) = installed
        && let Some(relative) = overlay(file)
    {
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err("invalid source overlay".to_owned());
        }
        let copy = install.folder.join(relative);
        if matches!(request, Devtools::Save { .. })
            || copy.symlink_metadata().is_ok_and(|meta| meta.is_file())
        {
            target = copy;
            allowed = std::slice::from_ref(&install.folder);
        }
    }
    if let Devtools::Save { text, .. } = request {
        if text.len() > MAX_SOURCE {
            return Err(format!("it is over {MAX_SOURCE} bytes"));
        }
        if installed.is_some_and(|install| install.holds(&target)) {
            return Err("a bundled file needs a writable overlay".to_owned());
        }
        let written = files::save(&target, text, allowed)?;
        fields.insert("ok".into(), Data::Bool(true));
        fields.insert("written".into(), Data::from(written.display().to_string()));
    } else {
        fields.insert("text".into(), Data::from(files::read(&target, allowed)?));
    }
    Ok(with_fields(reply, fields))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
