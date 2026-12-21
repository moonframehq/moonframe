//! A bounded sequence of semantic clicks on one frozen owner. Only the
//! checked controls supply messages. No Workspace enters the worker.

mod target;

use {
    super::Inputs,
    crate::{
        APP, ActionError, ActionPermission, ActionScope, CaptureError, CaptureGrant,
        ComponentCapture, Data, ListWindow, Node, PROVIDER, SemanticAction, Stylesheet, TOPIC,
        Workspace,
        component::{Library, LibrarySnapshot},
        module::{AppData, Interface, Module, Program, Reads, Send},
        workspace::capture::{
            collect::{Budget, MAX_BYTES, check_view_budget},
            edit::same_data,
        },
    },
    std::{
        collections::BTreeMap,
        rc::Rc,
        sync::{Arc, Weak},
    },
};

const MAX_STEPS: usize = 16;
const MAX_TARGET_BYTES: usize = 8 * 1024;
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_EFFECTS: usize = 32;

enum Code {
    // keep-sorted start
    Component(String),
    Mod(String),
    // keep-sorted end
}

impl Code {
    fn program(&self) -> Program<'_> {
        match self {
            Self::Component(name) => Program::Component(name),
            Self::Mod(source) => Program::Mod(source),
        }
    }
}

/// Single-use, private worker input. Contains authorized source and data.
/// Keep it in memory and submit it to a bounded executor.
pub struct InteractionReplay {
    owner: String,
    code: Code,
    library: LibrarySnapshot,
    sheet: Stylesheet,
    interface: Interface,
    state: Data,
    props: Data,
    app: AppData,
    reads: Reads,
    lists: BTreeMap<String, ListWindow>,
    strict: bool,
    expected: Arc<Node>,
    targets: Vec<SemanticAction>,
}

/// No VM, message, owner name, target, effect destination or view escapes.
/// The weak ticket binds a result to the exact capture that prepared it.
pub struct InteractionPreview {
    original: Weak<Node>,
    steps: Vec<Result<Outcome, CaptureError>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    state_changed: bool,
    view_changed: bool,
    effects: Vec<&'static str>,
}

struct Limits {
    bytes: Budget,
    effects: usize,
}

impl Limits {
    fn new() -> Self {
        Self {
            bytes: Budget(MAX_PAYLOAD_BYTES),
            effects: MAX_EFFECTS,
        }
    }

    // Never resolve recipients, parse app requests or enqueue sends.
    // Preserve the order of the requests, including repeated destinations.
    fn intercept(&mut self, sends: Vec<Send>) -> Result<Vec<&'static str>, CaptureError> {
        self.effects = self
            .effects
            .checked_sub(sends.len())
            .ok_or(CaptureError::Limit)?;
        let mut effects = Vec::with_capacity(sends.len());
        for send in sends {
            self.bytes.spend(send.to.len())?;
            self.bytes.data(&send.msg, 0)?;
            let kind = if send.to.starts_with(PROVIDER) {
                "provider"
            } else if send.to.starts_with(APP) {
                "app"
            } else if send.to.starts_with(TOPIC) {
                "topic"
            } else {
                "message"
            };
            effects.push(kind);
        }
        Ok(effects)
    }
}

fn check_targets(targets: &[SemanticAction]) -> Result<(), CaptureError> {
    if targets.is_empty() {
        return Err(CaptureError::Missing);
    }
    if targets.len() > MAX_STEPS {
        return Err(CaptureError::Limit);
    }
    let mut bytes = Budget(MAX_TARGET_BYTES);
    for target in targets {
        bytes.spend(target.action.len())?;
        bytes.spend(target.id.len())?;
        if target.action.len() > 128 || target.id.len() > 4096 {
            return Err(CaptureError::Limit);
        }
        if target.action.is_empty()
            || target.id.is_empty()
            || target.id.contains('\0')
            || target.id.contains(char::REPLACEMENT_CHARACTER)
            || !target
                .action
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(CaptureError::Unsupported);
        }
    }
    Ok(())
}

fn action_error(error: ActionError) -> CaptureError {
    match error {
        ActionError::Unauthorized => CaptureError::Denied,
        ActionError::Stale => CaptureError::Stale,
        ActionError::Missing => CaptureError::Missing,
        ActionError::Truncated => CaptureError::Limit,
        ActionError::Ambiguous | ActionError::Disabled | ActionError::Unsupported => {
            CaptureError::Unsupported
        },
    }
}

impl ComponentCapture {
    /// Freeze a host-approved sequence of local semantic clicks. The first
    /// target belongs to `revision`. Later targets are resolved in order on
    /// the newly drawn trees and may first appear after an earlier update.
    ///
    /// The host supplies both grants independently. Never accept a grant
    /// from a client or reinterpret capture permission as operation access.
    /// A picked capture additionally binds the first click to its pick.
    pub fn prepare_interaction_replay(
        &self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        scope: ActionScope<'_>,
        revision: &str,
        targets: &[SemanticAction],
    ) -> Result<InteractionReplay, CaptureError> {
        if scope.permission != ActionPermission::Operate
            || !scope.reaches(self.owner())
            || grant.owner != self.owner()
        {
            return Err(CaptureError::Denied);
        }
        if revision != self.revision() {
            return Err(CaptureError::Stale);
        }
        check_targets(targets)?;
        let first = targets.first().ok_or(CaptureError::Missing)?;
        if self.picked_action().is_some_and(|picked| picked != first) {
            return Err(CaptureError::Denied);
        }
        let slot = self.review_slot(ws, grant)?;
        ws.checked_action_reference(self.owner(), scope, first, revision)
            .map_err(action_error)?;
        let library = self.library.snapshot();
        if !ws.library_for(self.owner()).matches_snapshot(&library) || ws.stylesheet != self.sheet {
            return Err(CaptureError::Stale);
        }
        let code = match (self.source.as_deref(), self.component.as_deref()) {
            (Some(source), None) => Code::Mod(source.into()),
            (None, Some(name)) => Code::Component(name.into()),
            _ => return Err(CaptureError::Unsupported),
        };
        let live = slot.module.as_ref().ok_or(CaptureError::Missing)?;
        Ok(InteractionReplay {
            owner: self.owner.clone(),
            code,
            library,
            sheet: (*self.sheet).clone(),
            interface: live.interface(),
            state: self.state.clone(),
            props: self.props.clone(),
            app: (*self.app).clone(),
            reads: self.reads.clone(),
            lists: self.lists.clone(),
            strict: self.strict,
            expected: Arc::clone(&self.expected),
            targets: targets.to_vec(),
        })
    }
}

impl InteractionReplay {
    /// Run on a worker. The original draw must reproduce exactly before
    /// the first update. A failed step terminates the sequence and drops
    /// the entire VM, including any partial in-place state mutation.
    pub fn run(self) -> Result<InteractionPreview, CaptureError> {
        let library = Library::from_snapshot(self.library);
        let app = Rc::new(self.app);
        let inputs = Inputs {
            owner: &self.owner,
            state: &self.state,
            props: &self.props,
            app: &app,
            lists: &self.lists,
            strict: self.strict,
        };
        let mut module = inputs.open(self.code.program(), &library, &self.sheet)?;
        if module.interface() != self.interface {
            return Err(CaptureError::Unsupported);
        }
        let (mut view, reads) = inputs.draw(&mut module, &self.sheet)?;
        if view != *self.expected || reads != self.reads {
            return Err(CaptureError::Replay);
        }
        if !same_data(&module, &self.state, &self.props)? {
            return Err(CaptureError::Unsupported);
        }
        let mut limits = Limits::new();
        let mut steps = Vec::with_capacity(self.targets.len());
        for target in &self.targets {
            let result = inputs.click(
                &mut module,
                &self.sheet,
                &self.reads,
                &mut view,
                target,
                &mut limits,
            );
            let failed = result.is_err();
            steps.push(result);
            if failed {
                break;
            }
        }
        Ok(InteractionPreview {
            original: Arc::downgrade(&self.expected),
            steps,
        })
    }
}

impl Inputs<'_> {
    fn click(
        &self,
        module: &mut Module,
        sheet: &Stylesheet,
        expected_reads: &Reads,
        view: &mut Node,
        target: &SemanticAction,
        limits: &mut Limits,
    ) -> Result<Outcome, CaptureError> {
        let message = target::message(view, target)?;
        limits.bytes.data(message, 0)?;
        let before = module.state().map_err(|_| CaptureError::Unsupported)?;
        let sends = module.update(message).map_err(|_| CaptureError::Replay)?;
        // An update can close over a previous view's app table. A new key
        // would have received nil even if the live host supplied a value.
        if !module.capture_reads_match(expected_reads) {
            return Err(CaptureError::Unsupported);
        }
        let effects = limits.intercept(sends)?;
        let after = module.state().map_err(|_| CaptureError::Unsupported)?;
        Budget(MAX_BYTES).data(&after, 0)?;
        if module.props().map_err(|_| CaptureError::Unsupported)? != *self.props {
            return Err(CaptureError::Unsupported);
        }
        let (next, reads) = self.draw(module, sheet)?;
        check_view_budget(&next)?;
        // A conditional read of an uncaptured input must not silently
        // substitute nil. Reject narrowed reads too for this first version.
        if &reads != expected_reads || !same_data(module, &after, self.props)? {
            return Err(CaptureError::Unsupported);
        }
        let outcome = Outcome {
            state_changed: before != after,
            view_changed: *view != next,
            effects,
        };
        *view = next;
        Ok(outcome)
    }
}

impl InteractionPreview {
    /// Every requested click completed its isolated update and checked draw.
    /// This makes no claim about delivery or completion of external work.
    pub fn complete(&self) -> bool {
        self.steps.iter().all(Result::is_ok)
    }

    /// Revalidate before using a worker result in a live review. A stale
    /// result can still describe history but cannot stand for a current run.
    pub fn check_current(
        &self,
        capture: &ComponentCapture,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        scope: ActionScope<'_>,
    ) -> Result<(), CaptureError> {
        if scope.permission != ActionPermission::Operate
            || !scope.reaches(capture.owner())
            || grant.owner != capture.owner()
        {
            return Err(CaptureError::Denied);
        }
        // Weak keeps the allocation reserved, but lets the private tree
        // expire. Even a recapture at the same revision has a new tree.
        let original = self.original.upgrade().ok_or(CaptureError::Stale)?;
        if !Arc::ptr_eq(&original, &capture.expected) {
            return Err(CaptureError::Stale);
        }
        capture.review_slot(ws, grant)?;
        if !ws
            .library_for(capture.owner())
            .matches_snapshot(&capture.library.snapshot())
            || ws.stylesheet != capture.sheet
        {
            return Err(CaptureError::Stale);
        }
        Ok(())
    }

    /// Allowlisted, versioned output for an authorized reviewer. The last
    /// entry describes a failure when complete is false. Subsequent steps
    /// were never attempted. Keep even this summary behind host policy.
    pub fn summary(&self) -> Data {
        let steps = self
            .steps
            .iter()
            .map(|step| match step {
                Ok(outcome) => Data::map([
                    ("ok", Data::Bool(true)),
                    ("state_changed", Data::Bool(outcome.state_changed)),
                    ("view_changed", Data::Bool(outcome.view_changed)),
                    (
                        "effects",
                        Data::List(outcome.effects.iter().copied().map(Data::from).collect()),
                    ),
                ]),
                Err(error) => Data::map([
                    ("ok", Data::Bool(false)),
                    ("error", Data::from(error.code())),
                ]),
            })
            .collect();
        Data::map([
            ("version", Data::Integer(1)),
            ("complete", Data::Bool(self.complete())),
            ("steps", Data::List(steps)),
        ])
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
