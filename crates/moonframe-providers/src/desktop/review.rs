//! Reviewed edits to a running component, with an undo receipt for each.
//!
//! A trusted host goes `explain → preview → approve`, or only `explain` when
//! that is all it was given. [LayoutReview] is the worker half. The window
//! half holds the captures and drives the shared [ReviewController], so every
//! approval checks the live consumers again, and only the conditional
//! publisher writes the file. An undo takes the same path as the edit.
//!
//! The publisher accepts disposable projects below the system's temporary
//! directory. Anywhere else an approval is refused and nothing is written.
//!
//! [ReviewController]: crate::window_agent::review::ReviewController

// keep-sorted start
mod undo;
mod window;
// keep-sorted end

use {
    crate::{
        source_files::CommitError,
        window_agent::{
            WindowAgent,
            review::{LocalReviewPreview, ReviewBridge, ReviewError, ReviewSummary},
        },
    },
    moonframe_core::{CaptureError, CaptureGrant, Data, MAX_SOURCE, Node, Workspace},
    moonframe_desktop::{Change, Error, Revision},
    std::{
        fs::File,
        hash::{DefaultHasher, Hash, Hasher},
        io::Read,
        path::PathBuf,
        sync::{Arc, Mutex, MutexGuard, PoisonError},
    },
    undo::LayoutInverse,
    window::WindowReview,
};

/// What the host lets this session do. Reading never implies editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAccess {
    // keep-sorted start
    /// Also preview an edit and publish it after an explicit approval.
    Edit,
    /// Explain a picked view. Every preview and approval is denied.
    Explain,
    // keep-sorted end
}

/// Accept or refuse one consumer's old and new trees, on the worker.
pub type ReviewCheck = fn(usize, Node, &Node) -> Result<(), CaptureError>;

/// Shows a checked preview, on the window thread. The views are inert, but
/// hold private text, so they never leave that thread.
pub type Present = Box<dyn FnMut(&ReviewSummary, LocalReviewPreview)>;

/// Reload the window from disk and return once it has. Runs on the worker.
pub type Reload = Box<dyn Fn() -> Result<(), Error> + Send + Sync>;

/// The component a session covers, and every view that draws it.
#[derive(Clone)]
pub struct ReviewScope {
    pub component: String,
    /// All consumers. An unlisted one fails the review.
    pub grants: Vec<CaptureGrant<'static>>,
    /// Public name of what changes, such as "Controls spacing".
    pub subject: String,
    pub note: Option<String>,
    pub check: ReviewCheck,
}

/// A whole component source the host trusts, with the sizes to show.
#[derive(Clone)]
pub struct LayoutEdit {
    pub before: String,
    pub after: String,
    pub from: u32,
    pub to: u32,
}

impl LayoutEdit {
    fn reversed(self) -> Self {
        Self {
            before: self.after,
            after: self.before,
            from: self.to,
            to: self.from,
        }
    }
}

/// Read-only facts about one picked view, without private values.
#[derive(Clone, Debug)]
pub struct Explanation {
    owner: String,
    revision: String,
    summary: Data,
}

impl Explanation {
    pub fn summary(&self) -> &Data {
        &self.summary
    }
}

/// One pending decision. Approving or rejecting consumes it, and a later
/// preview makes it stale.
pub struct ReviewTicket {
    id: Arc<()>,
    edit: LayoutEdit,
}

/// An edit that is on disk.
pub struct Published {
    /// Record it in the host's layout history to make it undoable.
    pub change: Change,
    /// Whether every consumer then loaded and drew the new source.
    pub verified: Result<(), Error>,
}

/// Worker half of one window's review session. Never call it, or hold its
/// result, on the window thread.
pub struct LayoutReview {
    root: PathBuf,
    component: String,
    subject: String,
    check: ReviewCheck,
    reload: Reload,
    // Also serializes reviews and undos of this component.
    bridge: Mutex<ReviewBridge<WindowReview>>,
}

impl LayoutReview {
    /// Build both halves on the window thread. Install the agent on that
    /// window. `root` is the app's canonical folder.
    pub fn connect(
        root: PathBuf,
        scope: ReviewScope,
        access: ReviewAccess,
        present: Present,
        reload: Reload,
    ) -> Result<(WindowAgent, Arc<Self>), Error> {
        if !moonframe_core::entries::module_name(&scope.component) || scope.component.contains(':')
        {
            return Err(Error::Invalid);
        }
        let (component, subject, check) =
            (scope.component.clone(), scope.subject.clone(), scope.check);
        let (agent, bridge) = ReviewBridge::connect_with(WindowReview::new(scope, access, present));
        Ok((
            agent,
            Arc::new(Self {
                root,
                component,
                subject,
                check,
                reload,
                bridge: Mutex::new(bridge),
            }),
        ))
    }

    /// Describe one view in scope. Proposes nothing and reads no source.
    pub fn explain(&self, owner: &str) -> Result<Explanation, Error> {
        let owner = owner.to_owned();
        call(&mut self.bridge(), move |ws, review| {
            review.explain(ws, &owner)
        })
    }

    /// Check an edit of the explained view in isolation, then show it. The
    /// live window and the file stay as they are.
    pub fn preview(
        &self,
        explained: &Explanation,
        edit: LayoutEdit,
    ) -> Result<(ReviewTicket, ReviewSummary), Error> {
        self.propose(&mut self.bridge(), explained.clone(), edit, false)
    }

    /// Decline a preview.
    pub fn reject(&self, ticket: ReviewTicket) -> Result<(), Error> {
        call(&mut self.bridge(), move |_, review| {
            review.reject(&ticket.id)
        })
    }

    /// Publish exactly what was previewed, after the person agreed to it.
    /// Refused if the file, a consumer or the preview changed since.
    pub fn approve(self: &Arc<Self>, ticket: ReviewTicket) -> Result<Published, Error> {
        let edit = ticket.edit.clone();
        let verified = self.publish(&mut self.bridge(), ticket)?;
        Ok(Published {
            change: Change {
                label: self.subject.clone(),
                before: revision_of(&edit.before)?,
                after: revision_of(&edit.after)?,
                inverse: Box::new(LayoutInverse::new(self.clone(), edit.reversed())),
            },
            verified,
        })
    }

    fn bridge(&self) -> MutexGuard<'_, ReviewBridge<WindowReview>> {
        self.bridge.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The views as they are now, so an undo works after any later input.
    fn explain_first(&self, bridge: &mut ReviewBridge<WindowReview>) -> Result<Explanation, Error> {
        call(bridge, |ws, review| review.explain_first(ws))
    }

    fn propose(
        &self,
        bridge: &mut ReviewBridge<WindowReview>,
        explained: Explanation,
        edit: LayoutEdit,
        undo: bool,
    ) -> Result<(ReviewTicket, ReviewSummary), Error> {
        let offered = edit.clone();
        let job = call(bridge, move |ws, review| {
            review.offer(ws, &explained, offered, undo)
        })?;
        let checked = job.run_inert(self.check).map_err(code)?;
        let (id, summary) = call(bridge, move |ws, review| review.preview(ws, checked))?;
        Ok((ReviewTicket { id, edit }, summary))
    }

    /// An error means the edit is not on disk. Once it is, the inner result
    /// tells whether the window took it.
    fn publish(
        &self,
        bridge: &mut ReviewBridge<WindowReview>,
        ticket: ReviewTicket,
    ) -> Result<Result<(), Error>, Error> {
        let ReviewTicket { id, edit } = ticket;
        let current = self.source()?;
        let approved = call(bridge, move |ws, review| review.approve(ws, &id, &current))?;
        let written = approved
            .commit(self.root.clone(), || {})
            .map_err(|_| Error::Unavailable)
            .and_then(|done| match done.recv() {
                Ok(result) => result.map_err(refused),
                Err(_) => Err(Error::Unavailable),
            });
        if let Err(error) = written
            && self.source().as_ref() != Ok(&edit.after)
        {
            let _ = call(bridge, |_, review| {
                review.close();
                Ok(())
            });
            return Err(error);
        }
        Ok(self.load(bridge))
    }

    fn load(&self, bridge: &mut ReviewBridge<WindowReview>) -> Result<(), Error> {
        call(bridge, |_, review| review.written())?;
        if let Err(error) = (self.reload)() {
            let _ = call(bridge, |_, review| {
                review.close();
                Ok(())
            });
            return Err(error);
        }
        call(bridge, |ws, review| review.verify(ws))
    }

    fn source(&self) -> Result<String, Error> {
        let path = self
            .root
            .join("components")
            .join(format!("{}.luau", self.component));
        let mut text = String::new();
        File::open(path)
            .map_err(|_| Error::Unavailable)?
            .take(MAX_SOURCE as u64 + 1)
            .read_to_string(&mut text)
            .map_err(|_| Error::Unavailable)?;
        if text.len() > MAX_SOURCE {
            return Err(Error::TooLarge);
        }
        Ok(text)
    }
}

/// Orders one window's history. The publisher compares the bytes themselves.
fn revision_of(source: &str) -> Result<Revision, Error> {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    Revision::new(format!("{:016x}", hasher.finish()))
}

fn call<T: Send + 'static>(
    bridge: &mut ReviewBridge<WindowReview>,
    run: impl FnOnce(&Workspace, &mut WindowReview) -> Result<T, ReviewError> + Send + 'static,
) -> Result<T, Error> {
    bridge
        .call(move |ws, review| Ok(run(ws, review)))
        .map_err(|_| Error::Unavailable)?
        .map_err(code)
}

fn code(error: ReviewError) -> Error {
    match error {
        ReviewError::Denied => Error::Denied,
        ReviewError::Stale => Error::Stale,
        ReviewError::Conflict => Error::Conflict,
        ReviewError::Unsupported => Error::Unsupported,
        ReviewError::Limit => Error::TooLarge,
        ReviewError::Missing | ReviewError::Capture(_) => Error::Unavailable,
    }
}

fn refused(error: CommitError) -> Error {
    match error {
        CommitError::Conflict | CommitError::Recovery => Error::Conflict,
        CommitError::Denied => Error::Denied,
        CommitError::Io => Error::Unavailable,
        CommitError::Unsupported => Error::Unsupported,
    }
}
