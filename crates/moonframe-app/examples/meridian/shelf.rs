//! The session worker pairs two bundled owners. Only an explicit user action
//! can obtain a client and a one-shot grant. Neither crosses the Luau boundary.
use {
    super::{
        Data,
        mount::Controls,
        sound::{self, NAMES},
    },
    moonframe_audio::{BitDepth, decode_wav, encode_wav},
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppId, AppIdentity, AppPolicy, BytesSource, Choice, Client,
        CommandHandler, CommandId, CommandSpec, Description, DesktopClient, DesktopRuntime, Error,
        InputSpec, InstanceId, Invocation, ObjectRef, OperationId, Reporter, RequestId, Resolution,
        ResolvedObject, ShelfItemId, ShelfOwner, Shortcut, State,
    },
    std::{
        collections::BTreeMap,
        io::Read,
        sync::{
            Arc, OnceLock,
            mpsc::{Receiver, SyncSender, sync_channel},
        },
    },
};

struct Recording {
    object: ObjectRef,
    // Synthesized studies are immutable for the lifetime of this Studio.
    source: OnceLock<Result<Arc<BytesSource>, Error>>,
}

struct Recordings(Vec<Recording>);

impl Recordings {
    fn track(&self, object: &ObjectRef) -> Result<usize, Error> {
        self.0
            .iter()
            .position(|r| &r.object == object)
            .ok_or(Error::Stale)
    }
}

impl ShelfOwner for Recordings {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        let track = self.track(object)?;
        let source = self.0[track]
            .source
            .get_or_init(|| {
                let bytes = encode_wav(
                    &[sound::samples(track as i32)],
                    sound::RATE as u32,
                    BitDepth::Float32,
                )
                .map_err(|_| Error::Invalid)?;
                BytesSource::wav(NAMES[track], bytes).map(Arc::new)
            })
            .clone()?;
        Ok(Resolution::Ready(ResolvedObject {
            object: object.clone(),
            description: Description::wav(NAMES[track]),
            source,
        }))
    }
}

// Each receiver runs synchronously on this worker. Match the actual operation,
// never a previous result left in a mailbox, and never wait for a callback.
struct Handler<T> {
    send: SyncSender<(OperationId, T)>,
    receive: Box<dyn Fn(AdmittedInput) -> Result<T, Error> + Send + Sync>,
}

impl<T: Send> CommandHandler for Handler<T> {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        reporter.running();
        let value = (self.receive)(input)?;
        self.send
            .try_send((reporter.id(), value))
            .map_err(|_| Error::Busy)?;
        reporter.complete();
        Ok(())
    }
}

struct Owner<T> {
    instance: InstanceId,
    results: Receiver<(OperationId, T)>,
}

impl<T: Send + 'static> Owner<T> {
    fn start(
        runtime: &mut DesktopRuntime,
        shortcut: &Shortcut,
        receive: impl Fn(AdmittedInput) -> Result<T, Error> + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let (send, results) = sync_channel(1);
        let handler: Arc<dyn CommandHandler> = Arc::new(Handler {
            send,
            receive: Box::new(receive),
        });
        let instance = runtime.start(
            &shortcut.app,
            BTreeMap::from([(shortcut.command.clone(), handler)]),
        )?;
        Ok(Self { instance, results })
    }

    fn invoke(&self, client: &Client, call: Invocation) -> Result<T, Error> {
        if call.target.instance != self.instance {
            return Err(Error::Stale);
        }
        let id = client.invoke(call)?;
        let status = client.status(id)?;
        if status.state != State::Completed {
            return Err(status.code.unwrap_or(Error::Unavailable));
        }
        let (op, value) = self.results.try_recv().map_err(|_| Error::Unavailable)?;
        if op != id {
            return Err(Error::Stale);
        }
        Ok(value)
    }
}

fn import(input: AdmittedInput) -> Result<Vec<f32>, Error> {
    const LIMIT: usize = sound::END * 4 + 4096;
    let mut bytes = Vec::new();
    input
        .open()?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Denied)?;
    if bytes.len() > LIMIT {
        return Err(Error::TooLarge);
    }
    let decoded = decode_wav(&bytes).map_err(|_| Error::Invalid)?;
    if decoded.sample_rate != sound::RATE as u32 || decoded.channels.len() != 1 {
        return Err(Error::Invalid);
    }
    decoded
        .channels
        .into_iter()
        .next()
        .filter(|pcm| pcm.len() == sound::END)
        .ok_or(Error::Invalid)
}

fn install(
    runtime: &mut DesktopRuntime,
    title: &str,
    spec: CommandSpec,
) -> Result<Shortcut, Error> {
    let shortcut = Shortcut {
        app: AppId::new(title.to_ascii_lowercase())?,
        command: spec.id.clone(),
        document: None,
    };
    runtime.install(AppIdentity::TrustedChild, AppDescriptor {
        app: shortcut.app.clone(),
        title: title.into(),
        commands: vec![spec],
    })?;
    Ok(shortcut)
}

struct Studio {
    transport: Owner<Controls>,
    recordings: Arc<Recordings>,
}

pub(super) struct Tray {
    runtime: DesktopRuntime,
    artwork: Owner<Vec<f32>>,
    load: Shortcut,
    connect: Shortcut,
    studio: Option<Studio>,
}

impl Tray {
    pub(super) fn new() -> Result<Self, Error> {
        let load = CommandId::new("artwork.load-recording")?;
        let connect = CommandId::new("studio.connect-recorder")?;
        let mut runtime = DesktopRuntime::new(
            AppPolicy::trusted_children()
                .allow_command(load.clone())
                .allow_command(connect.clone())
                .allow_representation("audio/wav")?,
        );
        let load = install(&mut runtime, "Artwork", CommandSpec {
            id: load,
            title_key: "artwork.load".into(),
            ..CommandSpec::play_wav()
        })?;
        let connect = install(&mut runtime, "Studio", CommandSpec {
            id: connect,
            title_key: "studio.connect".into(),
            input: InputSpec::None,
            ..CommandSpec::play_wav()
        })?;
        let artwork = Owner::start(&mut runtime, &load, import)?;
        Ok(Self {
            runtime,
            artwork,
            load,
            connect,
            studio: None,
        })
    }

    pub(super) fn start(&mut self) -> Result<(), Error> {
        if self.studio.is_some() {
            return Err(Error::Conflict);
        }
        let recordings = Arc::new(Recordings(
            NAMES
                .iter()
                .map(|_| {
                    ObjectRef::wav("studio", "recorder", "1").map(|object| Recording {
                        object,
                        source: OnceLock::new(),
                    })
                })
                .collect::<Result<_, _>>()?,
        ));
        let viewer = self.artwork.instance.clone();
        let transport = Owner::start(&mut self.runtime, &self.connect, move |_| {
            Controls::new(viewer.clone())
        })?;
        let first = &recordings.0[0].object;
        if let Err(error) = self.runtime.register_owner(
            first.origin.clone(),
            first.provider.clone(),
            recordings.clone(),
        ) {
            self.runtime.stop(&transport.instance)?;
            return Err(error);
        }
        self.studio = Some(Studio {
            transport,
            recordings,
        });
        Ok(())
    }

    pub(super) fn stop(&mut self) -> Result<(), Error> {
        let Some(studio) = self.studio.take() else {
            return Ok(());
        };
        let first = &studio.recordings.0[0].object;
        let stopped = self.runtime.stop(&studio.transport.instance);
        self.runtime
            .unregister_owner(&first.origin, &first.provider)?;
        // The session stages at most one entry per recording. Remove only
        // this instance's references before reusing the provider name.
        let shelf = self.runtime.shelf();
        for item in shelf.list(None, NAMES.len())?.items {
            if studio.recordings.track(&item.object).is_ok() {
                shelf.remove(&item.id)?;
            }
        }
        match stopped {
            Err(Error::Stale) => Ok(()), // Already exited.
            result => result,
        }
    }

    pub(super) fn instance(&self) -> Option<&str> {
        Some(self.studio.as_ref()?.transport.instance.as_str())
    }

    pub(super) fn runtime(&self) -> &DesktopRuntime {
        &self.runtime
    }

    pub(super) fn identity(&self, screen: super::ScreenId) -> Result<(AppId, InstanceId), Error> {
        match screen {
            super::ART => Ok((self.load.app.clone(), self.artwork.instance.clone())),
            super::SOUND => Ok((
                self.connect.app.clone(),
                self.studio
                    .as_ref()
                    .ok_or(Error::Unavailable)?
                    .transport
                    .instance
                    .clone(),
            )),
            _ => Err(Error::Invalid),
        }
    }

    // A transient reference cannot consume an item already on the user's shelf.
    pub(super) fn transfer(&self, track: usize, deck: &mut sound::Deck) -> Result<(), Error> {
        let studio = self.studio.as_ref().ok_or(Error::Unavailable)?;
        let object = &studio.recordings.0.get(track).ok_or(Error::Invalid)?.object;
        let item =
            self.runtime
                .shelf()
                .stage(object.clone(), Description::wav(NAMES[track]), None)?;
        let result = self.load(&item.id, deck);
        let removed = self.remove(&item.id);
        result.and(removed)
    }

    pub(super) fn connect(&self) -> Result<Controls, Error> {
        let studio = self.studio.as_ref().ok_or(Error::Unavailable)?;
        let directory = self.runtime.directory();
        let target = directory.resolve_shortcut(&self.connect)?.offer.target;
        let client = self.runtime.registry().client();
        let _grant = directory.offer_empty_to(&client, &target)?;
        studio.transport.invoke(&client, Invocation {
            request: RequestId::random(),
            target,
            object: None,
        })
    }

    pub(super) fn stage(&self, track: usize) -> Result<(), Error> {
        let studio = self.studio.as_ref().ok_or(Error::Unavailable)?;
        let object = &studio.recordings.0.get(track).ok_or(Error::Invalid)?.object;
        let shelf = self.runtime.shelf();
        if !shelf
            .list(None, NAMES.len())?
            .items
            .iter()
            .any(|item| &item.object == object)
        {
            shelf.stage(object.clone(), Description::wav(NAMES[track]), None)?;
        }
        Ok(())
    }

    pub(super) fn remove(&self, id: &ShelfItemId) -> Result<(), Error> {
        self.runtime.shelf().remove(id).map(|_| ())
    }

    pub(super) fn load(&self, id: &ShelfItemId, deck: &mut sound::Deck) -> Result<(), Error> {
        let studio = self.studio.as_ref().ok_or(Error::Unavailable)?;
        let item = self.runtime.shelf().get(id)?;
        let track = studio.recordings.track(&item.object)?;
        let Choice::Single(chosen) = self.runtime.choose(id, &self.load.command)? else {
            return Err(Error::Denied);
        };
        if chosen.instance != self.artwork.instance {
            return Err(Error::Stale);
        }
        let client = self.runtime.registry().client();
        let _grant = self.runtime.offer_checked(&client, &item, &chosen)?;
        let samples = self.artwork.invoke(&client, Invocation {
            request: RequestId::random(),
            target: chosen.offer.target,
            object: Some(item.object),
        })?;
        deck.load(track as i32, samples);
        Ok(())
    }

    pub(super) fn snapshot(&self) -> Data {
        let items = self
            .runtime
            .shelf()
            .list(None, NAMES.len())
            .into_iter()
            .flat_map(|page| page.items);
        Data::List(
            items
                .map(|item| {
                    Data::map([
                        ("item", item.id.as_str().into()),
                        ("label", item.label.into()),
                    ])
                })
                .collect(),
        )
    }
}

#[cfg(test)]
impl Tray {
    pub(super) fn block_restart(&self) -> Result<moonframe_desktop::OwnerLease, Error> {
        let object = ObjectRef::wav("studio", "recorder", "1")?;
        self.runtime.shelf().register_owner(
            object.origin,
            object.provider,
            Arc::new(Recordings(vec![])),
        )
    }
}
