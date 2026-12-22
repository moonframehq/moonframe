//! One shelf item, two eligible receivers and two authorized views of the same operation.
#![allow(clippy::unwrap_used)]
use {
    moonframe_desktop::*,
    std::{
        collections::BTreeMap,
        io::Read,
        sync::{Arc, Mutex},
    },
};

struct Owner(Vec<u8>);
impl ShelfOwner for Owner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        Ok(Resolution::Ready(ResolvedObject {
            object: staged.clone(),
            description: Description::new("Pacific.wav", vec!["audio/wav".into()]),
            source: Arc::new(BytesSource::wav("Pacific.wav", self.0.clone())?),
        }))
    }
}
#[derive(Default)]
struct Sink(Mutex<Option<(Reporter, Vec<u8>)>>);
impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut audio = Vec::new();
        input.open()?.read_to_end(&mut audio).unwrap();
        assert!(reporter.running());
        assert!(self.0.lock().unwrap().replace((reporter, audio)).is_none());
        Ok(())
    }
}
struct Controls(Mutex<TransportSnapshot>);
impl TransportController for Controls {
    fn snapshot(&self) -> TransportSnapshot {
        self.0.lock().unwrap().clone()
    }

    fn control(&self, action: TransportCommand) -> Result<TransportSnapshot, Error> {
        let mut s = self.0.lock().unwrap();
        match action {
            TransportCommand::Pause => s.state = TransportState::Paused,
            TransportCommand::Seek { frame } => s.position_frames = frame,
            _ => return Err(Error::Denied),
        }
        s.seq += 1;
        Ok(s.clone())
    }
}
#[test]
fn choose_play_detach_cancel_watch_and_keep_playing() -> Result<(), Error> {
    let bytes = moonframe_audio::encode_wav(
        &[vec![0.25_f32; 48000]],
        48000,
        moonframe_audio::BitDepth::Float32,
    )
    .unwrap();
    let object = ObjectRef::wav("cabinet", "fs", "1")?;
    let shelf = Shelf::new();
    let owner = shelf.register_owner(
        object.origin.clone(),
        object.provider.clone(),
        Arc::new(Owner(bytes.clone())),
    )?;
    let item = owner.stage(
        object.clone(),
        Description::new("Pacific.wav", vec!["audio/wav".into()]),
        None,
    )?;
    let apps = AppDirectory::new(Registry::new(), AppPolicy::trusted_children());
    let spec = CommandSpec::play_wav();
    let receiver = Arc::new(Sink::default());
    let other = Arc::new(Sink::default());
    let register = |name: &str, handler: Arc<dyn CommandHandler>| {
        apps.register(
            name,
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new(name).unwrap(),
                title: name.to_string(),
                commands: vec![spec.clone()],
            },
            BTreeMap::from([(spec.id.clone(), handler)]),
        )
    };
    let _a = register("chosen", receiver.clone())?;
    let _b = register("other", other.clone())?;
    let Choice::Ambiguous(candidates) = apps.choose(&object.kind, "audio/wav", &spec.id)? else {
        panic!("expected explicit choice")
    };
    let target = candidates
        .into_iter()
        .find(|c| c.app.as_str() == "chosen")
        .unwrap()
        .offer
        .target;
    let client = apps.registry().client();
    let fresh = shelf.resolve(&item.id)?;
    let _grant = apps.offer_to(&client, &target, fresh.object, fresh.source)?;
    let req = Invocation {
        request: RequestId::random(),
        target,
        object: Some(object),
    };
    let op = client.invoke(req.clone())?;
    assert_eq!(client.invoke(req)?, op);
    let (reporter, copy) = receiver.0.lock().unwrap().take().unwrap();
    assert_eq!(copy, bytes);
    assert!(other.0.lock().unwrap().is_none());
    let mut watch = client.watch(op, 0)?;
    let mut second = client.watch(op, 0)?;
    assert_eq!(watch.recv()?.state, State::Running);
    watch.canceller().cancel();
    assert!(matches!(watch.try_recv(), Err(Error::Unavailable)));
    let views = ComponentRegistry::new();
    let live = views.export(
        "player",
        ComponentSpec::player_transport(),
        op,
        Arc::new(Controls(Mutex::new(TransportSnapshot::initial(
            op,
            PLAYER_TRANSPORT_VERSION,
            TransportState::Playing,
            0,
            48000,
            48000,
        )))),
    )?;
    let cabinet = views.mount(
        &live,
        MountBinding::controlled("cabinet", [TransportCommandKind::Seek])?,
    )?;
    let floating = views.mount(
        &live,
        MountBinding::controlled("floating", [TransportCommandKind::Pause])?,
    )?;
    assert!(matches!(
        cabinet.send(TransportCommand::Pause),
        Err(Error::Denied)
    ));
    floating.send(TransportCommand::Pause)?;
    cabinet.send(TransportCommand::Seek { frame: 24000 })?;
    assert_eq!(floating.snapshot()?, cabinet.snapshot()?);
    assert_eq!(floating.snapshot()?.position_frames, 24000);
    assert_eq!(cabinet.snapshot()?.state, TransportState::Paused);
    drop(floating);
    assert_eq!(client.status(op)?.state, State::Running);
    assert!(reporter.complete());
    assert_eq!(second.recv()?.state, State::Completed);
    Ok(())
}
