//! Cabinet, the one-shot Play command and two independently authorized mounts.
use moonframe_desktop::{
    AdmittedInput, AppCandidate, AppDescriptor, AppId, AppIdentity, AppPolicy, BytesSource, Choice,
    Client, CommandHandler, CommandSpec, ComponentExport, ComponentRegistry, ComponentSpec,
    Description, DesktopClient, DesktopRuntime, Error, Invocation, MountBinding, MountedComponent,
    ObjectId, ObjectRef, Reporter, RequestId, Resolution, ResolvedObject, ShelfItem, ShelfOwner,
    TransportCommand, TransportCommandKind, TransportController, TransportSnapshot, TransportState,
};
use std::{
    collections::BTreeMap,
    io::Read,
    sync::{Arc, Mutex},
};

const TITLE: &str = "Tidal Light";
const RATE: u32 = 8000;
const FRAMES: u32 = RATE * 24;

// A deterministic, unsigned mono triangle wave. Check the whole RIFF including
// sample bytes before accepting it, and address samples on the fake device.
fn recording() -> Vec<u8> {
    let mut data = b"RIFF".to_vec();
    data.extend((36 + FRAMES).to_le_bytes());
    data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    data.extend(RATE.to_le_bytes());
    data.extend(RATE.to_le_bytes());
    data.extend(b"\x01\0\x08\0data");
    data.extend(FRAMES.to_le_bytes());
    data.extend((0..FRAMES).map(|i| 48 + (i % 80).abs_diff(40) as u8 * 4));
    data
}

struct Cabinet(ObjectRef);
impl ShelfOwner for Cabinet {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        if object != &self.0 {
            return Err(Error::Denied);
        }
        Ok(Resolution::Ready(ResolvedObject {
            object: object.clone(),
            description: Description::wav(TITLE),
            source: Arc::new(BytesSource::wav(TITLE, recording())?),
        }))
    }
    fn relink(&self, _: &ObjectRef, _: Option<&ObjectRef>) -> Result<ResolvedObject, Error> {
        Err(Error::Denied)
    }
}

struct Device {
    state: Mutex<TransportSnapshot>,
    samples: Vec<u8>,
    _operation: Reporter,
}
impl TransportController for Device {
    fn snapshot(&self) -> TransportSnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn control(&self, command: TransportCommand) -> Result<TransportSnapshot, Error> {
        let mut s = self.state.lock().map_err(|_| Error::DeviceFailed)?;
        match command {
            TransportCommand::Pause => s.state = TransportState::Paused,
            TransportCommand::Resume => s.state = TransportState::Playing,
            TransportCommand::Seek { frame } if frame < s.total_frames => {
                s.position_frames = frame;
                println!("seek frame={frame} sample={}", self.samples[frame as usize]);
            },
            _ => return Err(Error::Denied),
        }
        Ok(s.clone())
    }
}

#[derive(Default)]
struct Sink(Mutex<Option<Arc<Device>>>);
impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut wav = Vec::new();
        input
            .open()?
            .take(u64::from(FRAMES) + 45)
            .read_to_end(&mut wav)
            .map_err(|_| Error::Invalid)?;
        if wav != recording() {
            return Err(Error::Invalid);
        }
        let mut slot = self.0.lock().map_err(|_| Error::DeviceFailed)?;
        if slot.is_some() || !reporter.running() {
            return Err(Error::Conflict);
        }
        *slot = Some(Arc::new(Device {
            state: Mutex::new(TransportSnapshot::initial(
                reporter.id(),
                1,
                TransportState::Playing,
                0,
                FRAMES.into(),
                RATE,
            )),
            samples: wav.split_off(44),
            _operation: reporter,
        }));
        println!("start audio/wav frames={FRAMES} verified=true");
        Ok(())
    }
}

struct Link {
    export: ComponentExport,
    studio: MountedComponent,
    artwork: Option<MountedComponent>,
}

pub(super) struct Player {
    runtime: DesktopRuntime,
    item: ShelfItem,
    client: Client,
    sink: Arc<Sink>,
    selected: AppCandidate,
    link: Option<Link>,
    registry: ComponentRegistry,
    // Selection is not authority. Grant only on a matched destination drop.
    pending: Option<RequestId>,
}

fn launch(
    runtime: &mut DesktopRuntime,
    item: &ShelfItem,
    sink: Arc<Sink>,
) -> Result<AppCandidate, Error> {
    let command = CommandSpec::play_wav().id;
    let handler: Arc<dyn CommandHandler> = sink;
    let instance = runtime.start(
        &AppId::new("studio")?,
        BTreeMap::from([(command.clone(), handler)]),
    )?;
    match runtime.choose(&item.id, &command)? {
        Choice::Single(chosen) if chosen.instance == instance => Ok(chosen),
        _ => Err(Error::Conflict),
    }
}

impl Player {
    pub fn new() -> Result<Self, Error> {
        let play = CommandSpec::play_wav();
        let mut runtime =
            DesktopRuntime::new(AppPolicy::trusted_children().allow_command(play.id.clone()));
        runtime.install(
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new("studio")?,
                title: "Studio".into(),
                commands: vec![play],
            },
        )?;
        let mut object = ObjectRef::wav("cabinet", "recordings", "tide-1")?;
        object.id = ObjectId::new("tidal-light")?;
        runtime.register_owner(
            object.origin.clone(),
            object.provider.clone(),
            Arc::new(Cabinet(object.clone())),
        )?;
        let item = runtime
            .shelf()
            .stage(object, Description::wav(TITLE), None)?;
        let client = runtime.registry().client();
        let sink = Arc::new(Sink::default());
        let selected = launch(&mut runtime, &item, sink.clone())?;
        Ok(Self {
            runtime,
            item,
            client,
            sink,
            selected,
            link: None,
            registry: ComponentRegistry::new(),
            pending: None,
        })
    }

    pub fn title(&self) -> &str {
        &self.item.label
    }

    pub fn recording(&self) -> ObjectId {
        self.item.object.id.clone()
    }

    fn call(&self, request: RequestId) -> Invocation {
        Invocation {
            request,
            target: self.selected.offer.target.clone(),
            object: Some(self.item.object.clone()),
        }
    }

    pub fn prepare(&mut self) -> Result<String, Error> {
        self.cancel()?;
        let token = RequestId::random();
        let id = token.to_string();
        self.pending = Some(token);
        Ok(id)
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        self.pending = None;
        if !self.client.discover(&self.item.object)?.is_empty() {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub fn accept(&mut self, token: &str) -> Result<(), Error> {
        if self.link.is_some() || self.pending.as_ref().is_none_or(|id| id.as_str() != token) {
            return Err(Error::Denied);
        }
        let id = self.pending.take().ok_or(Error::Denied)?;
        let _grant = self
            .runtime
            .offer_checked(&self.client, &self.item, &self.selected)?;
        let call = self.call(id);
        let op = self.client.invoke(call.clone())?;
        if self.client.invoke(call)? != op
            || self.client.invoke(self.call(RequestId::random())) != Err(Error::Denied)
        {
            return Err(Error::Conflict);
        }
        let device = self
            .sink
            .0
            .lock()
            .map_err(|_| Error::DeviceFailed)?
            .clone()
            .ok_or(Error::Unavailable)?;
        let export = self.registry.export(
            self.selected.instance.as_str(),
            ComponentSpec::player_transport(),
            op,
            device,
        )?;
        let studio = self.registry.mount(&export, binding("studio")?)?;
        self.link = Some(Link {
            export,
            studio,
            artwork: None,
        });
        self.detach()
    }

    pub fn detach(&mut self) -> Result<(), Error> {
        let link = self.link.as_mut().ok_or(Error::Unavailable)?;
        if link.artwork.is_none() {
            link.artwork = Some(self.registry.mount(&link.export, binding("artwork")?)?);
        }
        Ok(())
    }

    pub fn close(&mut self) {
        if let Some(link) = &mut self.link {
            link.artwork = None;
        }
    }

    fn mount(&self, studio: bool) -> Option<&MountedComponent> {
        let link = self.link.as_ref()?;
        if studio {
            Some(&link.studio)
        } else {
            link.artwork.as_ref()
        }
    }

    pub fn snapshot(&self, studio: bool) -> Option<TransportSnapshot> {
        self.mount(studio)?.snapshot().ok()
    }

    pub fn visible(&self, show: bool) -> Result<(), Error> {
        self.mount(false)
            .ok_or(Error::Unavailable)?
            .set_visible(show);
        Ok(())
    }

    pub fn control(&self, studio: bool, command: TransportCommand) -> Result<(), Error> {
        let mount = self.mount(studio).ok_or(Error::Unavailable)?;
        if !mount.is_visible() {
            return Err(Error::Denied);
        }
        mount.send(command)?;
        Ok(())
    }

    pub fn replace(&mut self) -> Result<(), Error> {
        let old = self.call(RequestId::random());
        self.runtime.stop(&self.selected.instance)?;
        if let Some(link) = self.link.take() {
            link.export.revoke();
            if link.studio.send(TransportCommand::Resume) != Err(Error::Unavailable)
                || link.artwork.is_some_and(|a| a.is_active())
            {
                return Err(Error::Conflict);
            }
        }
        self.sink = Arc::new(Sink::default());
        self.selected = launch(&mut self.runtime, &self.item, self.sink.clone())?;
        if self.client.invoke(old) != Err(Error::Stale)
            || self.client.invoke(self.call(RequestId::random())) != Err(Error::Denied)
        {
            return Err(Error::Conflict);
        }
        self.cancel()?;
        println!("replacement old=stale mounts=revoked fresh=denied");
        Ok(())
    }
}

fn binding(name: &str) -> Result<MountBinding, Error> {
    use TransportCommandKind::*;
    MountBinding::controlled(name, [Pause, Resume, Seek])
}

#[test]
fn checked_once_and_scoped() -> Result<(), Error> {
    let mut p = Player::new()?;
    let cancelled = p.prepare()?;
    p.cancel()?;
    assert_eq!(p.accept(&cancelled), Err(Error::Denied));
    let ok = p.prepare()?;
    assert_eq!(p.accept(&cancelled), Err(Error::Denied));
    p.accept(&ok)?;
    assert_eq!(p.accept(&ok), Err(Error::Denied));
    p.control(false, TransportCommand::Pause)?;
    p.control(true, TransportCommand::Seek { frame: 12000 })?;
    assert_eq!(p.snapshot(false), p.snapshot(true));
    assert_eq!(
        p.snapshot(false).ok_or(Error::Invalid)?.position_frames,
        12000
    );
    p.visible(false)?;
    assert_eq!(
        p.control(false, TransportCommand::Resume),
        Err(Error::Denied)
    );
    p.visible(true)?;
    p.close();
    p.control(true, TransportCommand::Resume)?;
    p.detach()?;
    let stale = p.prepare()?;
    p.replace()?;
    assert_eq!(p.accept(&stale), Err(Error::Denied));
    Ok(())
}
