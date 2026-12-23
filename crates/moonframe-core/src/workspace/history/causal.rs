//! Per-instance dispatch evidence. IDs refer only to observed operations.
//! No message, provider name, state key or data value enters the report.
use {
    super::{CAPACITY, Data, ProviderInput, Versions, ViewCause, Workspace, view_cause_kind},
    crate::{ActionError, ActionScope, workspace::MAX_SENDS},
    std::{
        cell::{Cell, RefCell},
        collections::{BTreeMap, VecDeque},
        hash::{BuildHasher, RandomState},
        rc::{Rc, Weak},
        sync::atomic::{AtomicU64, Ordering},
    },
};

fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A result delivered to a subscriber or observed as a cache invalidation.
/// The request is unknown unless the host carried one exact outbox token.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ResultSource {
    pub input: Option<ProviderInput>,
    pub request: Option<u64>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Origin {
    // keep-sorted start
    /// An actual Workspace::dispatch entry, not necessarily a physical click.
    Control,
    Provider(ResultSource),
    Unknown,
    Update(u64),
    // keep-sorted end
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    // keep-sorted start
    /// An attempted evaluation. Only successful builds have a revision.
    /// A batch groups the updates observed before this evaluation. Its net
    /// state diff cannot be attributed to any individual member.
    Draw {
        revision: Option<String>,
        cause: &'static str,
        batch: Option<u64>,
        update_count: u64,
        /// Net shallow changes (overflow counts as one), if comparable.
        changed_keys: Option<usize>,
        /// First invalidating direct provider, not all dependencies.
        provider: Option<ResultSource>,
    },
    Request {
        id: u64,
        origin: Origin,
    },
    Update {
        id: u64,
        origin: Origin,
        batch: u64,
        succeeded: bool,
    },
    // keep-sorted end
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    /// Oldest first. References outside the retained window are unknown.
    pub steps: Vec<Step>,
    pub truncated: bool,
}

/// Opaque correlation handle. Carry it outside of provider message bodies.
#[derive(Clone, Copy)]
pub struct RequestCause {
    id: u64,
    key: u64,
}

// The workspace holds only a weak handle. Dropping the last traced slot
// (including via unmount) disables queue tracking and releases the buffers.
#[derive(Default)]
pub(in crate::workspace) struct Session {
    keys: RandomState,
    outbox: RefCell<BTreeMap<usize, RequestCause>>,
    publication: Cell<Option<RequestCause>>,
    frames: Cell<u64>,
}

pub(in crate::workspace) fn drained(session: &Weak<Session>) {
    if let Some(session) = session.upgrade() {
        session.outbox.borrow_mut().clear();
    }
}

/// A provider message and its optional matching sidecar.
pub type Outgoing = (String, String, Data, Option<RequestCause>);

/// Backend that converted a checked view to elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    // keep-sorted start
    Gpui,
    Rune,
    // keep-sorted end
}

/// One native construction pass. Neither layout nor presentation.
pub struct Frame<'a> {
    session: &'a Weak<Session>,
    renderer: Renderer,
    pass: u64,
}

impl crate::Slot {
    /// Called after converting this exact slot's checked view to elements.
    pub fn record_frame(&self, frame: &Frame<'_>) {
        let Some(history) = &self.history else {
            return;
        };
        let chain = &history.chain;
        if self.dirty.is_none()
            && self.drawn.is_some()
            && Weak::ptr_eq(&Rc::downgrade(&chain.session), frame.session)
            && chain
                .frame
                .get()
                .is_none_or(|(_, _, pass)| pass < frame.pass)
        {
            chain
                .frame
                .set(Some(((self.loads, self.draws), frame.renderer, frame.pass)));
        }
    }
}

impl Workspace {
    /// No ID, allocation or clock read outside a trace.
    pub fn causal_frame(&self, renderer: Renderer) -> Option<Frame<'_>> {
        let session = self.trace.upgrade()?;
        let pass = session.frames.get().checked_add(1)?;
        session.frames.set(pass);
        Some(Frame {
            session: &self.trace,
            renderer,
            pass,
        })
    }

    /// Drain exactly once. Snapshot only retained indices, never zip a
    /// sparse token list directly with messages (init may have no token).
    pub fn take_causal_outbox(&mut self) -> impl Iterator<Item = Outgoing> + use<> {
        let mut causes = self.trace.upgrade().map(|session| {
            session
                .outbox
                .borrow()
                .keys()
                .filter_map(|&i| self.outbox_cause(i).map(|token| (i, token)))
                .collect::<VecDeque<_>>()
        });
        self.take_outbox()
            .into_iter()
            .enumerate()
            .map(move |(i, (key, owner, data))| {
                let cause = causes.as_mut().and_then(|entries| {
                    if entries.front()?.0 == i {
                        entries.pop_front().map(|(_, token)| token)
                    } else {
                        None
                    }
                });
                (key, owner, data, cause)
            })
    }

    /// Only an observed successful draw of this revision can have a pass.
    pub fn causal_construction(
        &self,
        owner: &str,
        scope: ActionScope<'_>,
        revision: &str,
    ) -> Result<Option<(Renderer, u64)>, ActionError> {
        let slot = self.causal_slot(owner, scope, revision)?;
        let Some(history) = &slot.history else {
            return Ok(None);
        };
        let chain = &history.chain;
        Ok(chain.frame.get().and_then(|(stamp, renderer, pass)| {
            (stamp == (slot.loads, slot.draws)
                && chain.steps.iter().any(|(_, s)| *s == Some(stamp)))
            .then_some((renderer, pass))
        }))
    }

    fn causal_slot(
        &self,
        owner: &str,
        scope: ActionScope<'_>,
        revision: &str,
    ) -> Result<&crate::Slot, ActionError> {
        if !scope.reaches(owner) {
            return Err(ActionError::Unauthorized);
        }
        let slot = self.slot(owner).ok_or(ActionError::Missing)?;
        if slot.view().is_none() {
            return Err(ActionError::Missing);
        }
        if slot.dirty.is_some() || slot.drawn.is_none() || slot.action_revision(owner) != revision {
            return Err(ActionError::Stale);
        }
        Ok(slot)
    }

    /// Read before take_outbox, using the exact index in that batch.
    pub fn outbox_cause(&self, index: usize) -> Option<RequestCause> {
        let (_, owner, _) = self.outbox.get(index)?;
        let chain = &self.slot(owner)?.history.as_ref()?.chain;
        let token = *chain.session.outbox.borrow().get(&index)?;
        chain
            .steps
            .iter()
            .any(|(s, _)| matches!(s, Step::Request {id, ..} if *id == token.id))
            .then_some(token)
    }

    /// Like set_host_input. Supply the exact originating outbox handle(s)
    /// only when the host can prove that correspondence. Multiple candidates
    /// never resolve to a single request. Metadata cannot veto publication.
    pub fn set_host_input_from(
        &mut self,
        key: &str,
        value: Data,
        input: ProviderInput,
        candidates: &[RequestCause],
    ) -> usize {
        let Some(session) = self.trace.upgrade() else {
            return self.set_host_input(key, value, Some(input));
        };
        if let [one] = candidates
            && one.key == session.keys.hash_one(key)
        {
            session.publication.set(Some(*one));
        }
        let ran = self.set_host_input(key, value, Some(input));
        session.publication.set(None);
        ran
    }

    /// Query with the same owner, scope and revision as view_actions.
    /// None means tracing is off. An empty timeline has no observed build.
    pub fn causal_history(
        &self,
        owner: &str,
        scope: ActionScope<'_>,
        revision: &str,
    ) -> Result<Option<Timeline>, ActionError> {
        let slot = self.causal_slot(owner, scope, revision)?;
        let Some(history) = &slot.history else {
            return Ok(None);
        };
        let chain = &history.chain;
        // Check references on demand, after eviction. IDs are monotonic and
        // unique across operation kinds, slots, reloads and workspaces.
        let mut retained = Vec::with_capacity(chain.steps.len());
        let steps = chain
            .steps
            .iter()
            .map(|(step, stamp)| {
                let mut step = step.clone();
                let known = |id: &u64| retained.binary_search(id).is_ok();
                match &mut step {
                    Step::Draw {
                        revision, provider, ..
                    } => {
                        *revision =
                            stamp.map(|(loads, draws)| slot.revision_at(owner, loads, draws));
                        if let Some(source) = provider {
                            source.request = source.request.filter(known);
                        }
                    },
                    Step::Update { id, origin, .. } | Step::Request { id, origin } => {
                        match origin {
                            Origin::Update(parent) if !known(parent) => *origin = Origin::Unknown,
                            Origin::Provider(source) => {
                                source.request = source.request.filter(known)
                            },
                            _ => {},
                        }
                        retained.push(*id);
                    },
                }
                step
            })
            .collect();
        Ok(Some(Timeline {
            steps,
            truncated: chain.truncated,
        }))
    }
}

/// A shadow of the delivery queue, only while tracing. Never grow past
/// the number of sends the dispatcher can process, even under fanout.
pub(in crate::workspace) struct Cascade {
    queue: VecDeque<Option<Origin>>,
    pub(in crate::workspace) current: Option<Origin>,
}

impl Cascade {
    pub(in crate::workspace) fn new(
        actor: Option<&str>,
        publication: Option<&str>,
        versions: &Versions,
        len: usize,
    ) -> Self {
        let origin = if actor.is_some() {
            Some(Origin::Control)
        } else {
            publication.map(|key| {
                Origin::Provider(ResultSource {
                    input: versions.sources.get(key).copied(),
                    request: None,
                })
            })
        };
        let mut this = Self {
            queue: VecDeque::new(),
            current: origin,
        };
        this.forward(0, len);
        this
    }

    pub(in crate::workspace) fn advance(&mut self) {
        self.current = self.queue.pop_front().flatten();
    }

    pub(in crate::workspace) fn children(&mut self, offset: usize, n: usize, parent: Origin) {
        self.current = Some(parent);
        self.forward(offset, n);
    }

    pub(in crate::workspace) fn forward(&mut self, offset: usize, n: usize) {
        if n != 0 && self.current.is_some() && offset < MAX_SENDS {
            self.queue.resize(offset, None);
            self.queue.resize((offset + n).min(MAX_SENDS), self.current);
        }
    }

    pub(in crate::workspace) fn requeue(&mut self, catch_up: usize) {
        self.queue.push_front(self.current);
        for _ in 0..catch_up.min(MAX_SENDS) {
            self.queue.push_front(None);
        }
        self.queue.truncate(MAX_SENDS);
    }
}

type Stamp = (u64, u64);

#[derive(Default)]
pub(in crate::workspace) struct Chain {
    session: Rc<Session>,
    steps: VecDeque<(Step, Option<Stamp>)>,
    frame: Cell<Option<(Stamp, Renderer, u64)>>,
    truncated: bool,
    batch: Option<u64>,
    updates: u64,
    failed: bool,
    pub(super) changed: Option<usize>,
}

impl Chain {
    pub(super) fn attach(&mut self, weak: &mut Weak<Session>) {
        if let Some(active) = weak.upgrade() {
            self.session = active;
        } else {
            *weak = Rc::downgrade(&self.session);
        }
    }

    pub(in crate::workspace) fn reset(&mut self) {
        self.steps.clear();
        self.frame.set(None);
        self.truncated = false;
        self.batch = None;
        self.updates = 0;
        self.failed = false;
        self.changed = None;
    }

    fn push(&mut self, step: Step, stamp: Option<Stamp>) {
        if self.steps.len() == CAPACITY {
            self.steps.pop_front();
            self.truncated = true;
        }
        self.steps.push_back((step, stamp));
    }

    fn origin(&self, origin: Option<Origin>) -> Origin {
        match origin {
            Some(Origin::Provider(mut result)) => {
                result.request = self.session.publication.get().map(|token| token.id);
                Origin::Provider(result)
            },
            other => other.unwrap_or(Origin::Unknown),
        }
    }

    pub(in crate::workspace) fn update(
        &mut self,
        origin: Option<Origin>,
        succeeded: bool,
    ) -> Origin {
        let id = next();
        let batch = *self.batch.get_or_insert_with(next);
        self.updates += 1;
        self.failed |= !succeeded;
        self.push(
            Step::Update {
                id,
                batch,
                origin: self.origin(origin),
                succeeded,
            },
            None,
        );
        Origin::Update(id)
    }

    pub(in crate::workspace) fn request(
        &mut self,
        index: usize,
        key: &str,
        origin: Option<Origin>,
    ) {
        let id = next();
        self.push(
            Step::Request {
                id,
                origin: self.origin(origin),
            },
            None,
        );
        let mut outbox = self.session.outbox.borrow_mut();
        if outbox.len() == CAPACITY {
            outbox.pop_first();
        }
        outbox.insert(index, RequestCause {
            id,
            key: self.session.keys.hash_one(key),
        });
    }

    pub(in crate::workspace) fn draw(
        &mut self,
        loads: u64,
        draws: u64,
        cause: &ViewCause,
        ok: bool,
        versions: &Versions,
    ) {
        let provider = match cause {
            ViewCause::App { key, .. } if !super::BUILT.contains(&key.as_str()) => {
                versions.sources.get(key).map(|input| {
                    let request = self
                        .session
                        .publication
                        .get()
                        .filter(|token| token.key == self.session.keys.hash_one(key))
                        .map(|token| token.id);
                    ResultSource {
                        input: Some(*input),
                        request,
                    }
                })
            },
            _ => None,
        };
        let batch = self.batch.take();
        let update_count = std::mem::take(&mut self.updates);
        let changed_keys = self.changed.take().filter(|_| !self.failed);
        self.failed = false;
        self.push(
            Step::Draw {
                revision: None,
                cause: view_cause_kind(cause),
                batch,
                update_count,
                changed_keys,
                provider,
            },
            ok.then_some((loads, draws)),
        );
    }
}
