//! Opt-in host bridge connecting [`AppDirectory`], [`Shelf`] and
//! [`ExportRegistry`] to a Moonframe [`Workspace`] via a native provider.
//!
//! No global service is installed: each host session constructs its own
//! [`DesktopShelfHost`], registers independent [`ShelfOwner`]s and eligible
//! apps, and exposes only display metadata and explicit user actions to one
//! approved UI owner mod. Never exposes paths, raw bytes or permits to Luau.
use {
    crate::native::{Handle, Native, Origin},
    moonframe_core::{Data, DesktopCommand, DesktopScope, Workspace},
    moonframe_desktop::{
        AppCandidate, AppDescriptor, AppDirectory, AppId, ChangeGuard, Choice, CommandId,
        CommandRef, CommandSpec, DesktopClient, Effect, Error, ExportRegistry, ExportedPayload,
        Grant, InputSpec, InstanceId, Invocation, Kind, MAX_BYTES, OperationId, RequestId, Scope,
        Shelf, ShelfItem, ShelfItemId, ShelfState, Snapshot, State,
    },
    std::{
        collections::BTreeMap,
        sync::{Arc, Condvar, Mutex, PoisonError},
        thread::{self, JoinHandle},
        time::Duration,
    },
};

const PLAY_COMMAND: &str = "audio.play-object";
const DEFAULT_RELINK_TTL: Duration = Duration::from_secs(300);
const MAX_ACTIVE_TRANSFERS: usize = 16;

/// Convert a loaded root mod's static `desktop.commands` table into a validated
/// [`AppDescriptor`]. The caller still pairs it with a host-verified
/// [`moonframe_desktop::AppIdentity`] and trusted handlers.
pub fn descriptor_from_workspace(
    app: AppId,
    title: impl Into<String>,
    ws: &Workspace,
) -> Result<AppDescriptor, Error> {
    let mut commands = Vec::with_capacity(ws.desktop_commands().len());
    for declared in ws.desktop_commands() {
        commands.push(spec_from_core(declared)?);
    }
    let descriptor = AppDescriptor {
        app,
        title: title.into(),
        commands,
    };
    descriptor.validate()?;
    Ok(descriptor)
}

fn spec_from_core(declared: &DesktopCommand) -> Result<CommandSpec, Error> {
    let scope = match declared.scope {
        DesktopScope::App => Scope::App,
        DesktopScope::Document => Scope::Document,
    };
    if declared.effect != "preview" {
        return Err(Error::Unsupported);
    }
    Ok(CommandSpec {
        id: CommandId::new(declared.id.clone())?,
        scope,
        title_key: declared.title_key.clone(),
        input: InputSpec::One {
            kind: Kind::new(declared.kind.clone())?,
            representation: declared.representation.clone(),
        },
        effect: Effect::Preview,
    })
}

/// Callback receiving deliberately exported standard payloads for unprivileged consumers.
pub type ForeignConsumer = Arc<dyn Fn(ExportedPayload) + Send + Sync>;

/// Host-scoped coordinator combining application discovery, typed shelf and foreign exports.
#[derive(Clone)]
pub struct DesktopShelfHost {
    directory: AppDirectory,
    shelf: Shelf,
    exports: Arc<ExportRegistry>,
    relink_ttl: Option<Duration>,
}

impl DesktopShelfHost {
    pub fn new(directory: AppDirectory, shelf: Shelf, exports: ExportRegistry) -> Self {
        Self {
            directory,
            shelf,
            exports: Arc::new(exports),
            relink_ttl: Some(DEFAULT_RELINK_TTL),
        }
    }

    pub fn with_relink_ttl(mut self, ttl: Option<Duration>) -> Self {
        self.relink_ttl = ttl;
        self
    }

    pub fn directory(&self) -> &AppDirectory {
        &self.directory
    }

    pub fn shelf(&self) -> &Shelf {
        &self.shelf
    }

    pub fn exports(&self) -> &ExportRegistry {
        &self.exports
    }

    /// Build a native provider bound to one approved UI owner mod and a
    /// foreign export sink. Never opens files from Luau messages.
    pub fn provider(
        &self,
        allowed_owner: impl Into<String>,
        foreign_sink: ForeignConsumer,
    ) -> ShelfProvider {
        ShelfProvider {
            host: self.clone(),
            allowed_owner: allowed_owner.into(),
            foreign_sink,
            client: self.directory.registry().client(),
            active_transfers: Arc::default(),
            last_published: Arc::default(),
            sync: None,
        }
    }

    /// Build the public display snapshot published to `app.desktop_shelf`.
    /// Contains display references and candidate titles only — never paths or grants.
    pub fn snapshot(&self) -> Data {
        let page = self.shelf.list(None, 256).ok();
        let (items, total) = match page {
            Some(page) => (page.items, page.total),
            None => (Vec::new(), 0),
        };
        let audio = Kind::audio();
        let play_id = CommandId::new(PLAY_COMMAND).ok();
        let players = self
            .directory
            .eligible(&audio, "audio/wav", play_id.as_ref())
            .unwrap_or_default();
        let preference = play_id
            .as_ref()
            .and_then(|id| self.directory.preference(&audio, "audio/wav", id));

        let item_rows: Vec<Data> = items
            .iter()
            .map(|item| {
                let exports = self
                    .exports
                    .available(&item.object.kind, &item.representations);
                item_data(item, &exports)
            })
            .collect();
        let player_rows: Vec<Data> = players.iter().map(candidate_data).collect();
        Data::map([
            ("available", Data::Bool(true)),
            ("total", Data::Integer(total as i64)),
            ("items", Data::List(item_rows)),
            ("players", Data::List(player_rows)),
            (
                "preference",
                preference.map_or(Data::Nil, |app| Data::String(app.as_str().to_owned())),
            ),
        ])
    }
}

struct ActiveTransfer {
    item: ShelfItemId,
    _grant: Grant,
}

#[derive(Default)]
struct SyncState {
    dirty: bool,
    closed: bool,
}

struct SyncSignal {
    state: Mutex<SyncState>,
    changed: Condvar,
}

impl SyncSignal {
    fn wake(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.dirty = true;
        self.changed.notify_one();
    }

    fn close(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.closed = true;
        self.changed.notify_all();
    }
}

struct SyncWorker {
    signal: Arc<SyncSignal>,
    _guards: [ChangeGuard; 2],
    thread: Option<JoinHandle<()>>,
}

impl Drop for SyncWorker {
    fn drop(&mut self) {
        self.signal.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Native provider exposing host-scoped shelf operations to one approved mod.
pub struct ShelfProvider {
    host: DesktopShelfHost,
    allowed_owner: String,
    foreign_sink: ForeignConsumer,
    client: moonframe_desktop::Client,
    active_transfers: Arc<Mutex<BTreeMap<OperationId, ActiveTransfer>>>,
    last_published: Arc<Mutex<Option<Data>>>,
    sync: Option<SyncWorker>,
}

impl Drop for ShelfProvider {
    fn drop(&mut self) {
        self.sync.take();
        if let Ok(mut transfers) = self.active_transfers.lock() {
            transfers.clear();
        }
    }
}

impl Native for ShelfProvider {
    fn start(&mut self, handle: &Handle) -> Result<(), String> {
        self.start_sync_worker(handle);
        publish_if_changed(&self.host, &self.last_published, handle);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        // The dedicated worker sleeps until a change or the next expiry.
        // Fall back to ticks only if its thread could not be started.
        self.sync.as_ref().is_none_or(|sync| sync.thread.is_none())
    }

    fn tick(&mut self, handle: &Handle) {
        publish_if_changed(&self.host, &self.last_published, handle);
    }

    fn receive(&mut self, handle: &Handle, from: &str, message: Data) {
        let origin = handle.origin();
        let request = field_str(&message, "request").unwrap_or("req").to_owned();
        if from != self.allowed_owner {
            send_reply(
                handle,
                origin,
                from,
                reply_error(&request, "denied", Error::Denied),
            );
            return;
        }
        let Some(action) = field_str(&message, "action") else {
            send_reply(
                handle,
                origin,
                from,
                reply_error(&request, "invalid", Error::Invalid),
            );
            return;
        };
        let reply = match action {
            "refresh" => {
                publish_if_changed(&self.host, &self.last_published, handle);
                return;
            },
            "remove" => Some(self.handle_remove(&request, &message)),
            "revoke" => Some(self.handle_revoke(&request, &message)),
            "relink" => Some(self.handle_relink(&request, &message)),
            "set_preference" => Some(self.handle_set_preference(&request, &message)),
            "clear_preference" => Some(self.handle_clear_preference(&request, &message)),
            "choose_play" => self.handle_choose_play(handle, origin, from, &request, &message),
            "pick_player" => self.handle_pick_player(handle, origin, from, &request, &message),
            "export_foreign" => Some(self.handle_export_foreign(&request, &message)),
            _ => Some(reply_error(&request, "invalid", Error::Invalid)),
        };
        publish_if_changed(&self.host, &self.last_published, handle);
        if let Some(reply) = reply {
            send_reply(handle, origin, from, reply);
        }
    }
}

impl ShelfProvider {
    fn start_sync_worker(&mut self, handle: &Handle) {
        self.sync.take();
        let signal = Arc::new(SyncSignal {
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let wake_shelf = signal.clone();
        let shelf_guard = self.host.shelf.on_change(Arc::new(move || {
            wake_shelf.wake();
        }));
        let wake_dir = signal.clone();
        let dir_guard = self.host.directory.on_change(Arc::new(move || {
            wake_dir.wake();
        }));

        let worker_signal = signal.clone();
        let host = self.host.clone();
        let last_published = self.last_published.clone();
        let handle = handle.clone();
        let thread = thread::Builder::new()
            .name("desktop-shelf-sync".into())
            .spawn(move || {
                loop {
                    // Read the deadline first. An item expiring during publication
                    // then either appears expired or causes an immediate wake.
                    let next_expiry = host.shelf.next_expiry();
                    publish_if_changed(&host, &last_published, &handle);
                    let mut guard = worker_signal
                        .state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    if guard.closed {
                        break;
                    }
                    if !guard.dirty {
                        guard = match next_expiry {
                            Some(deadline) => {
                                let wait = deadline.saturating_duration_since(host.shelf.now());
                                if wait.is_zero() {
                                    guard
                                } else {
                                    worker_signal
                                        .changed
                                        .wait_timeout(guard, wait)
                                        .unwrap_or_else(PoisonError::into_inner)
                                        .0
                                }
                            },
                            None => worker_signal
                                .changed
                                .wait(guard)
                                .unwrap_or_else(PoisonError::into_inner),
                        };
                    }
                    if guard.closed {
                        break;
                    }
                    guard.dirty = false;
                    drop(guard);
                }
            })
            .ok();

        self.sync = Some(SyncWorker {
            signal,
            _guards: [shelf_guard, dir_guard],
            thread,
        });
    }

    fn revoke_active_grants(&self, id: &ShelfItemId) {
        let removed: Vec<ActiveTransfer> = {
            let mut transfers = self
                .active_transfers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let matching: Vec<OperationId> = transfers
                .iter()
                .filter_map(|(&op, transfer)| (&transfer.item == id).then_some(op))
                .collect();
            matching
                .into_iter()
                .filter_map(|op| transfers.remove(&op))
                .collect()
        };
        drop(removed);
    }

    fn prune_finished_transfers(&self) -> usize {
        let mut transfers = self
            .active_transfers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let finished: Vec<OperationId> = transfers
            .keys()
            .copied()
            .filter(|&op| match self.client.status(op) {
                Ok(snapshot) => snapshot.state.is_terminal(),
                Err(_) => true,
            })
            .collect();
        for op in finished {
            transfers.remove(&op);
        }
        transfers.len()
    }

    fn handle_remove(&self, request: &str, msg: &Data) -> Data {
        let Ok(id) = parse_item_id(msg) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        self.revoke_active_grants(&id);
        match self.host.shelf.remove(&id) {
            Ok(removed) => Data::map([
                ("request", request.into()),
                ("status", "removed".into()),
                ("item", removed.id.as_str().into()),
            ]),
            Err(err) => reply_error(request, "failed", err),
        }
    }

    fn handle_revoke(&self, request: &str, msg: &Data) -> Data {
        let Ok(id) = parse_item_id(msg) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        self.revoke_active_grants(&id);
        match self.host.shelf.revoke(&id) {
            Ok(item) => Data::map([
                ("request", request.into()),
                ("status", "revoked".into()),
                ("item", item.id.as_str().into()),
            ]),
            Err(err) => reply_error(request, "failed", err),
        }
    }

    fn handle_relink(&self, request: &str, msg: &Data) -> Data {
        let Ok(id) = parse_item_id(msg) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        match self.host.shelf.relink(&id, None, self.host.relink_ttl) {
            Ok(item) => Data::map([
                ("request", request.into()),
                ("status", "relinked".into()),
                ("item", item.id.as_str().into()),
                ("revision", item.object.revision.as_str().into()),
            ]),
            Err(err) => reply_error(request, "failed", err),
        }
    }

    fn handle_set_preference(&self, request: &str, msg: &Data) -> Data {
        let Some(app_str) = field_str(msg, "app") else {
            return reply_error(request, "failed", Error::Invalid);
        };
        let command_str = field_str(msg, "command").unwrap_or(PLAY_COMMAND);
        let rep = field_str(msg, "representation").unwrap_or("audio/wav");
        let kind_str = field_str(msg, "kind").unwrap_or("audio");
        let (Ok(app), Ok(command), Ok(kind)) = (
            AppId::new(app_str),
            CommandId::new(command_str),
            Kind::new(kind_str),
        ) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        match self.host.directory.set_preference(kind, rep, command, app) {
            Ok(()) => Data::map([
                ("request", request.into()),
                ("status", "preference_saved".into()),
                ("app", app_str.into()),
            ]),
            Err(err) => reply_error(request, "failed", err),
        }
    }

    fn handle_clear_preference(&self, request: &str, msg: &Data) -> Data {
        let command_str = field_str(msg, "command").unwrap_or(PLAY_COMMAND);
        let rep = field_str(msg, "representation").unwrap_or("audio/wav");
        let kind_str = field_str(msg, "kind").unwrap_or("audio");
        let (Ok(command), Ok(kind)) = (CommandId::new(command_str), Kind::new(kind_str)) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        self.host.directory.clear_preference(&kind, rep, &command);
        Data::map([
            ("request", request.into()),
            ("status", "preference_cleared".into()),
        ])
    }

    fn handle_choose_play(
        &mut self,
        handle: &Handle,
        origin: Origin,
        from: &str,
        request: &str,
        msg: &Data,
    ) -> Option<Data> {
        let Ok(id) = parse_item_id(msg) else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let command_str = field_str(msg, "command").unwrap_or(PLAY_COMMAND);
        let Ok(command) = CommandId::new(command_str) else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let item = match self.host.shelf.get(&id) {
            Ok(item) => item,
            Err(err) => return Some(reply_error(request, "failed", err)),
        };
        match item.state {
            ShelfState::Revoked => return Some(reply_error(request, "failed", Error::Denied)),
            ShelfState::Expired => return Some(reply_error(request, "failed", Error::Stale)),
            ShelfState::Offline => return Some(reply_error(request, "failed", Error::Unavailable)),
            ShelfState::Active => {},
        }
        if item.representations.is_empty() {
            return Some(reply_error(request, "failed", Error::Unsupported));
        }
        let choice =
            match self
                .host
                .directory
                .choose_any(&item.object.kind, &item.representations, &command)
            {
                Ok(choice) => choice,
                Err(err) => return Some(reply_error(request, "failed", err)),
            };
        match choice {
            Choice::None => Some(reply_error(request, "failed", Error::Unavailable)),
            Choice::Ambiguous(candidates) => Some(Data::map([
                ("request", request.into()),
                ("status", "choose".into()),
                ("item", item.id.as_str().into()),
                ("command", command.as_str().into()),
                (
                    "candidates",
                    Data::List(candidates.iter().map(candidate_data).collect()),
                ),
            ])),
            Choice::Single(chosen) | Choice::Preferred { chosen, .. } => self
                .dispatch_to_candidate(
                    handle,
                    origin,
                    from,
                    request,
                    &id,
                    &chosen.app,
                    &chosen.offer.target,
                ),
        }
    }

    fn handle_pick_player(
        &mut self,
        handle: &Handle,
        origin: Origin,
        from: &str,
        request: &str,
        msg: &Data,
    ) -> Option<Data> {
        let Ok(id) = parse_item_id(msg) else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let Some(instance_str) = field_str(msg, "instance") else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let Some(app_str) = field_str(msg, "app") else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let Some(gen_str) = field_str(msg, "generation") else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let command_str = field_str(msg, "command").unwrap_or(PLAY_COMMAND);
        let (Ok(instance), Ok(app), Ok(command), Ok(generation)) = (
            InstanceId::new(instance_str),
            AppId::new(app_str),
            CommandId::new(command_str),
            gen_str.parse::<u64>(),
        ) else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        let target = CommandRef {
            instance,
            command,
            generation,
            document: None,
        };
        self.dispatch_to_candidate(handle, origin, from, request, &id, &app, &target)
    }

    fn invoke_with_rotation(
        &mut self,
        id: &ShelfItemId,
        target: &CommandRef,
        request: RequestId,
    ) -> Result<(Grant, OperationId), Error> {
        let resolved = self.host.shelf.resolve(id)?;
        let grant = self.host.directory.offer_to(
            &self.client,
            target,
            resolved.object.clone(),
            resolved.source,
        )?;
        match self.client.invoke(Invocation {
            request: request.clone(),
            target: target.clone(),
            object: Some(resolved.object),
        }) {
            Ok(op) => Ok((grant, op)),
            Err(Error::Busy) if self.prune_finished_transfers() == 0 => {
                // Epoch reached the 1,024-request ceiling and all prior transfers
                // have drained. Rotate to a fresh client and re-validate once.
                drop(grant);
                self.client = self.host.directory.registry().client();
                let resolved = self.host.shelf.resolve(id)?;
                let grant = self.host.directory.offer_to(
                    &self.client,
                    target,
                    resolved.object.clone(),
                    resolved.source,
                )?;
                let op = self.client.invoke(Invocation {
                    request,
                    target: target.clone(),
                    object: Some(resolved.object),
                })?;
                Ok((grant, op))
            },
            Err(err) => Err(err),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_to_candidate(
        &mut self,
        handle: &Handle,
        origin: Origin,
        from: &str,
        request: &str,
        id: &ShelfItemId,
        app: &AppId,
        target: &CommandRef,
    ) -> Option<Data> {
        let Ok(req_id) = RequestId::new(request) else {
            return Some(reply_error(request, "failed", Error::Invalid));
        };
        if self.prune_finished_transfers() >= MAX_ACTIVE_TRANSFERS {
            return Some(reply_error(request, "failed", Error::Busy));
        }
        let (grant, op) = match self.invoke_with_rotation(id, target, req_id) {
            Ok(pair) => pair,
            Err(err) => return Some(reply_error(request, "failed", err)),
        };
        let snapshot = match self.client.status(op) {
            Ok(snap) => snap,
            Err(err) => return Some(reply_error(request, "failed", err)),
        };
        let initial = snapshot_reply(request, id, app, op, &snapshot);

        if snapshot.state.is_terminal() {
            // Release completed grant immediately so the same item can be replayed cleanly.
            drop(grant);
            return Some(initial);
        }

        let mut transfers = self
            .active_transfers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if transfers.len() >= MAX_ACTIVE_TRANSFERS {
            drop(transfers);
            drop(grant);
            return Some(reply_error(request, "failed", Error::Busy));
        }
        transfers.insert(op, ActiveTransfer {
            item: id.clone(),
            _grant: grant,
        });
        drop(transfers);

        // Send the initial accepted/running reply BEFORE spawning the watcher
        // so asynchronous completion or failure can never arrive out of order.
        send_reply(handle, origin, from, initial);

        if let Ok(mut subscription) = self.client.watch(op, snapshot.seq) {
            let transfers = self.active_transfers.clone();
            let handle = handle.clone();
            let to = from.to_owned();
            let req = request.to_owned();
            let item_id = id.clone();
            let app_id = app.clone();
            let spawned = thread::Builder::new()
                .name("desktop-shelf-watch".into())
                .spawn(move || {
                    while let Ok(next) = subscription.recv() {
                        let terminal = next.state.is_terminal();
                        if terminal {
                            transfers
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .remove(&op);
                        }
                        send_reply(
                            &handle,
                            origin,
                            &to,
                            snapshot_reply(&req, &item_id, &app_id, op, &next),
                        );
                        if terminal {
                            return;
                        }
                    }
                    transfers
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&op);
                });
            if spawned.is_err() {
                self.active_transfers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&op);
            }
        }
        None
    }

    fn handle_export_foreign(&self, request: &str, msg: &Data) -> Data {
        let Ok(id) = parse_item_id(msg) else {
            return reply_error(request, "failed", Error::Invalid);
        };
        let media_type = field_str(msg, "media_type").unwrap_or("audio/wav");
        match self
            .host
            .exports
            .export_from_shelf(&self.host.shelf, &id, media_type, MAX_BYTES)
        {
            Ok(payload) => {
                let len = payload.bytes.len() as i64;
                let media = payload.media_type.clone();
                let name = payload.suggested_name.clone();
                (self.foreign_sink)(payload);
                Data::map([
                    ("request", request.into()),
                    ("status", "exported".into()),
                    ("item", id.as_str().into()),
                    ("media_type", media.into()),
                    ("suggested_name", name.into()),
                    ("bytes", Data::Integer(len)),
                ])
            },
            Err(err) => reply_error(request, "failed", err),
        }
    }
}

fn publish_if_changed(host: &DesktopShelfHost, last: &Mutex<Option<Data>>, handle: &Handle) {
    // Serialize snapshot through publication so the worker cannot overwrite
    // a more recent reply from the provider with an older snapshot.
    let mut guard = last.lock().unwrap_or_else(PoisonError::into_inner);
    let snapshot = host.snapshot();
    if guard.as_ref() == Some(&snapshot) {
        return;
    }
    *guard = Some(snapshot.clone());
    handle.publish(snapshot);
}

fn snapshot_reply(
    request: &str,
    id: &ShelfItemId,
    app: &AppId,
    op: OperationId,
    snapshot: &Snapshot,
) -> Data {
    let state = match snapshot.state {
        State::Accepted => "accepted",
        State::Running => "running",
        State::Completed => "completed",
        State::Failed => "failed",
        State::Cancelled => "cancelled",
        State::Unknown => "unknown",
    };
    Data::map([
        ("request", request.into()),
        ("status", state.into()),
        ("item", id.as_str().into()),
        ("player", app.as_str().into()),
        ("op", op.to_string().into()),
        ("seq", snapshot.seq.to_string().into()),
        (
            "code",
            snapshot
                .code
                .map_or(Data::Nil, |code| Data::String(code.code().to_owned())),
        ),
    ])
}

fn parse_item_id(msg: &Data) -> Result<ShelfItemId, Error> {
    let raw = field_str(msg, "item").ok_or(Error::Invalid)?;
    ShelfItemId::new(raw)
}

fn field_str<'a>(data: &'a Data, key: &str) -> Option<&'a str> {
    data.get(key).and_then(Data::as_str)
}

fn send_reply(handle: &Handle, origin: Origin, to: &str, reply: Data) {
    handle.send_to_origin(origin, to, Data::map([("shelf_reply", reply)]));
}

fn reply_error(request: &str, status: &str, error: Error) -> Data {
    Data::map([
        ("request", request.into()),
        ("status", status.into()),
        ("code", error.code().into()),
    ])
}

fn item_data(item: &ShelfItem, exports: &[String]) -> Data {
    let state = match item.state {
        ShelfState::Active => "active",
        ShelfState::Offline => "offline",
        ShelfState::Expired => "expired",
        ShelfState::Revoked => "revoked",
    };
    Data::map([
        ("id", item.id.as_str().into()),
        ("label", item.label.clone().into()),
        ("kind", item.object.kind.as_str().into()),
        ("origin", item.object.origin.as_str().into()),
        ("provider", item.object.provider.as_str().into()),
        ("revision", item.object.revision.as_str().into()),
        (
            "representations",
            Data::List(
                item.representations
                    .iter()
                    .map(|r| Data::String(r.clone()))
                    .collect(),
            ),
        ),
        (
            "exports",
            Data::List(exports.iter().map(|e| Data::String(e.clone())).collect()),
        ),
        ("state", state.into()),
        ("order", item.order.to_string().into()),
    ])
}

fn candidate_data(candidate: &AppCandidate) -> Data {
    Data::map([
        ("app", candidate.app.as_str().into()),
        ("title", candidate.app_title.clone().into()),
        ("instance", candidate.instance.as_str().into()),
        ("command", candidate.offer.spec.id.as_str().into()),
        (
            "generation",
            candidate.offer.target.generation.to_string().into(),
        ),
        ("enabled", Data::Bool(candidate.offer.enabled)),
    ])
}
