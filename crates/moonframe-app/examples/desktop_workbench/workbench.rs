// keep-sorted start
mod search;
// keep-sorted end

use {
    super::{cabinet::Catalog, controls::VIEW, player::Player},
    moonframe_core::{Data, SHELL},
    moonframe_desktop::{
        AppDescriptor, AppId, AppIdentity, AppPolicy, Choice, Client, CommandHandler, CommandSpec,
        DesktopClient, DesktopRuntime, Error, Grant, HostId, Invocation, Kind, OperationId,
        ProviderId, RequestId, ShelfItem, ShelfItemId, State, TransportCommand,
    },
    moonframe_providers::{Handle, Native, Origin},
    std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{Arc, PoisonError},
    },
};

pub(super) struct Host {
    root: PathBuf,
    silent: bool,
    session: Option<Session>,
}

struct Active {
    client: Client,
    _grant: Grant,
    origin: Origin,
    op: OperationId,
}

struct Session {
    search: search::Finder,
    runtime: DesktopRuntime,
    catalog: Arc<Catalog>,
    _watcher: Box<dyn Native>,
    player: Player,
    active: Option<Active>,
}

impl Session {
    fn open(root: PathBuf, ui: &Handle) -> Result<Self, Error> {
        let spec = CommandSpec::play_wav();
        let mut runtime =
            DesktopRuntime::new(AppPolicy::trusted_children().allow_command(spec.id.clone()));
        let app = AppId::new("player")?;
        let player = Player::new(ui);
        // This registration is the long-lived command receiver. Each preview
        // has its own disposable audio process, never an app chosen by Luau.
        runtime.install(AppIdentity::TrustedChild, AppDescriptor {
            app: app.clone(),
            title: "Player".into(),
            commands: vec![spec.clone()],
        })?;
        let handler: Arc<dyn CommandHandler> = Arc::new(player.clone());
        runtime.start(&app, BTreeMap::from([(spec.id, handler)]))?;
        let catalog = Arc::new(Catalog::default());
        runtime.register_owner(
            HostId::new("workbench")?,
            ProviderId::new("cabinet")?,
            catalog.clone(),
        )?;
        let watcher = catalog.watch(root, ui)?;
        Ok(Self {
            search: search::Finder::new(&runtime, &catalog, ui),
            runtime,
            catalog,
            _watcher: watcher,
            player,
            active: None,
        })
    }

    fn snapshot(&self, ui: &Handle, silent: bool) -> Result<(), Error> {
        let eligible = self.runtime.directory().eligible(
            &Kind::audio(),
            "audio/wav",
            Some(&CommandSpec::play_wav().id),
        )?;
        let items = self
            .runtime
            .shelf()
            .list(None, 16)?
            .items
            .into_iter()
            .map(|item| Data::map([("name", item.label.into()), ("id", item.id.as_str().into())]))
            .collect();
        ui.send(
            SHELL,
            Data::map([
                ("shelf", Data::List(items)),
                ("silent", silent.into()),
                (
                    "receiver",
                    eligible
                        .iter()
                        .find(|v| v.offer.enabled)
                        .map_or(Data::Nil, |v| v.app_title.clone().into()),
                ),
            ]),
        );
        Ok(())
    }

    fn stage(&self, key: &str) -> Result<ShelfItem, Error> {
        let row = self.catalog.selected(key)?;
        let description = row.describe_file()?;
        let shelf = self.runtime.shelf();
        let page = shelf.list(None, 16)?;
        if let Some(item) = page.items.into_iter().find(|i| i.object == row.object) {
            return Ok(item);
        }
        if page.total >= 16 {
            return Err(Error::Busy);
        }
        shelf.stage(row.object, description, None)
    }

    fn check_idle(&self) -> Result<(), Error> {
        if let Some(active) = &self.active {
            let state = active.client.status(active.op)?.state;
            if !state.is_terminal() && state != State::Unknown {
                return Err(Error::Busy);
            }
        }
        Ok(())
    }

    fn play(&mut self, item: ShelfItem, ui: &Handle) -> Result<(), Error> {
        self.check_idle()?;
        let Choice::Single(chosen) = self.runtime.choose(&item.id, &CommandSpec::play_wav().id)?
        else {
            return Err(Error::Unavailable);
        };
        let client = self.runtime.registry().client();
        let grant = self.runtime.offer_checked(&client, &item, &chosen)?;
        ui.send(SHELL, Data::map([("title", item.label.into())]));
        let op = client.invoke(Invocation {
            request: RequestId::random(),
            target: chosen.offer.target,
            object: Some(item.object),
        })?;
        // A failed worker spawn is recorded by the registry at admission.
        if let Some(code) = client.status(op)?.code {
            return Err(code);
        }
        self.active = Some(Active {
            client,
            _grant: grant,
            origin: ui.origin(),
            op,
        });
        Ok(())
    }

    fn control(&self, action: &str, msg: &Data) -> Result<(), Error> {
        let active = self.active.as_ref().ok_or(Error::Stale)?;
        let op = msg.get("op").and_then(Data::as_str).ok_or(Error::Invalid)?;
        if op != active.op.to_string() {
            return Err(Error::Stale);
        }
        if action == "stop" {
            active.client.cancel(active.op)?;
            if let Some(ctrl) = self.player.control() {
                ctrl.cancel()
            }
            return Ok(());
        }
        if matches!(action, "seek" | "step") {
            let frame = msg
                .get("frame")
                .and_then(Data::as_i64)
                .and_then(|f| u64::try_from(f).ok())
                .ok_or(Error::Invalid)?;
            let basis = if action == "step" {
                Some(
                    msg.get("seek_epoch")
                        .and_then(Data::as_i64)
                        .ok_or(Error::Invalid)?,
                )
            } else {
                None
            };
            let admitted = self
                .player
                .controls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .owner_seek(op, basis);
            if admitted == Err(Error::Stale) {
                // An earlier seek overtook this queued UI event.
                return Ok(());
            }
            admitted?;
            return self.player.send_seek(op, frame);
        }
        let ctrl = self.player.control().ok_or(Error::Unavailable)?;
        match action {
            "pause" => ctrl.pause(),
            "resume" => ctrl.resume(),
            _ => return Err(Error::Unsupported),
        }
        .map_err(|_| Error::Unavailable)
    }

    fn detached(&self, ui: &Handle, from: &str, msg: &Data) -> Result<(), Error> {
        let (command, delivery) = self
            .player
            .controls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .request(ui.origin(), from, msg)?;
        if let Some(update) = delivery {
            update.send(ui);
        }
        let Some(command) = command else {
            return Ok(());
        };
        match command {
            TransportCommand::Pause => self.player.control().ok_or(Error::Unavailable)?.pause(),
            TransportCommand::Resume => self.player.control().ok_or(Error::Unavailable)?.resume(),
            TransportCommand::Seek { frame } => {
                let op = msg.get("op").and_then(Data::as_str).ok_or(Error::Invalid)?;
                return self.player.send_seek(op, frame);
            },
            TransportCommand::Stop => return Err(Error::Denied),
        }
        .map_err(|_| Error::Unavailable)
    }

    fn receive(&mut self, ui: &Handle, msg: &Data, silent: bool) -> Result<(), Error> {
        let word = |k| msg.get(k).and_then(Data::as_str).ok_or(Error::Invalid);
        let action = word("action")?;
        match action {
            "search" | "reveal" | "dismiss_search" => {
                self.search
                    .receive(&self.runtime, &self.catalog, ui, action, msg);
            },
            "mount" | "unmount" => {
                let active = self.active.as_ref().ok_or(Error::Stale)?;
                if active.origin != ui.origin() {
                    return Err(Error::Denied);
                }
                let delivery = self
                    .player
                    .controls
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .shell(ui.origin(), msg)?;
                if let Some(update) = delivery {
                    update.send(ui);
                }
            },
            "sync" => {
                self.snapshot(ui, silent)?;
                self.catalog.send_listing(ui);
            },
            "stage" | "play" => {
                if action == "play" {
                    self.check_idle()?
                }
                let item = self.stage(word("key")?)?;
                self.snapshot(ui, silent)?;
                if action == "play" {
                    self.play(item, ui)?
                }
            },
            "listen" => {
                let item = self.runtime.shelf().get(&ShelfItemId::new(word("id")?)?)?;
                self.play(item, ui)?;
            },
            "cite" => {
                let resolved = self
                    .runtime
                    .shelf()
                    .resolve(&ShelfItemId::new(word("id")?)?)?;
                ui.send(
                    SHELL,
                    Data::map([("citation", resolved.description.label.into())]),
                );
            },
            "remove" => {
                self.runtime
                    .shelf()
                    .remove(&ShelfItemId::new(word("id")?)?)?;
                self.snapshot(ui, silent)?;
            },
            _ => {
                self.control(action, msg)?;
                let delivery = self
                    .player
                    .controls
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .owner_command(action);
                if let Some(update) = delivery {
                    update.send(ui);
                }
            },
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(active) = self.active.take() {
            let _ = active.client.cancel(active.op);
        }
        if let Some(ctrl) = self.player.control() {
            ctrl.cancel()
        }
        self.runtime.shutdown();
    }
}

impl Host {
    #[cfg(test)]
    pub(super) fn shelf(&self) -> Option<&moonframe_desktop::Shelf> {
        self.session.as_ref().map(|s| s.runtime.shelf())
    }

    pub fn new(root: PathBuf, silent: bool) -> Self {
        Self {
            root,
            silent,
            session: None,
        }
    }
}

impl Native for Host {
    fn start(&mut self, ui: &Handle) -> Result<(), String> {
        let session = Session::open(self.root.clone(), ui).map_err(|e| e.to_string())?;
        self.session = Some(session);
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, ui: &Handle, from: &str, msg: Data) {
        if from == VIEW {
            if let Some(session) = &self.session {
                let _ = session.detached(ui, from, &msg);
            }
            return;
        }
        if from != SHELL {
            return;
        }
        if let Some(session) = &mut self.session
            && let Err(e) = session.receive(ui, &msg, self.silent)
        {
            ui.send(SHELL, Data::map([("problem", e.code().into())]));
        }
    }
}
