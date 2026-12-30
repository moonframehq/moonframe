//! Opt-in developer capture of a single drawn owner. A capture is private
//! to its host. It never serializes state, props, application data or code.

// keep-sorted start
mod collect;
mod edit;
mod picker;
mod portable;
mod replay;
// keep-sorted end

pub use {
    edit::{
        EditPreview, EditUndo,
        library::ComponentReplay,
        worker::{ReplayJob, ReplayedEdit},
    },
    picker::CapturePicker,
    replay::{InteractionPreview, InteractionReplay},
};

use {
    crate::{
        Data, ListWindow, Node, SemanticAction, Stylesheet,
        component::Library,
        module::{AppData, Reads},
    },
    std::{collections::BTreeMap, fmt, rc::Rc, sync::Arc},
};

/// The host authorizes one exact owner, its state, props and loaded code,
/// plus these app inputs. Never construct a grant from untrusted requests.
/// Neither read nor operate permissions imply developer access.
#[derive(Clone, Copy)]
pub struct CaptureGrant<'a> {
    pub owner: &'a str,
    pub inputs: &'a [&'a str],
}

/// No source paths, state, keys, values or raw VM errors cross this boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureError {
    // keep-sorted start
    Broken,
    Denied,
    Limit,
    Missing,
    Replay,
    Stale,
    Unsupported,
    // keep-sorted end
}

impl CaptureError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Denied => "denied",
            Self::Limit => "limit",
            Self::Missing => "missing",
            Self::Replay => "replay",
            Self::Stale => "stale",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for CaptureError {}

/// An in-process reproduction. Keep it for as short a time as possible.
/// It retains the loaded component library and a copy of the owner's view.
/// Dropping it releases its references even after the owner has gone.
pub struct ComponentCapture {
    owner: String,
    revision: String,
    picked_action: Option<SemanticAction>,
    lifetime: u64,
    source: Option<Arc<str>>,
    component: Option<String>,
    library: Library,
    sheet: Rc<Stylesheet>,
    state: Data,
    props: Data,
    app: Rc<AppData>,
    reads: Reads,
    lists: BTreeMap<String, ListWindow>,
    strict: bool,
    // Only this immutable, budget-checked tree is shared with the replay job.
    // The live slot and the rest of the capture remain on the window thread.
    expected: Arc<Node>,
}

/// A checked Luau view for the trusted host. The tree may contain private
/// labels, messages and paths. Only expose the verdict to other clients.
pub struct ReplayResult {
    pub matches: bool,
    pub view: Node,
}

impl ComponentCapture {
    /// Exact instance key. Keep this private when the name contains user data.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// Opaque token identifying the original draw, including after a pick.
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Original target recorded by a trusted picker, absent for private
    /// controls, owner-only picks and direct captures. Before disclosing it,
    /// check the live owner, revision and separate action discovery grant.
    pub fn picked_action(&self) -> Option<&SemanticAction> {
        self.picked_action.as_ref()
    }

    /// Versioned diagnostics safe to share without exporting a view, user
    /// data, app key names, instance IDs, or executable code.
    pub fn summary(&self) -> Data {
        let kind = if self.component.is_some() {
            "component"
        } else {
            "module"
        };
        let reads = match &self.reads {
            Reads::Keys(keys) => Data::Integer(keys.len() as i64),
            Reads::All => Data::Nil,
        };
        Data::map([
            ("version", Data::Integer(1)),
            ("kind", Data::from(kind)),
            ("inputs", Data::Integer(self.app.len() as i64)),
            ("reads", reads),
            ("windows", Data::Integer(self.lists.len() as i64)),
            ("state", Data::Bool(self.state != Data::Nil)),
            ("props", Data::Bool(self.props != Data::Nil)),
        ])
    }
}
