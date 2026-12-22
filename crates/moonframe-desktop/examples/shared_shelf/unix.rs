#![allow(clippy::unwrap_used)]

use {
    moonframe_audio::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer,
        encode_wav,
    },
    moonframe_core::{AppLayer, Data, Roots, Workspace},
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy, BytesSource,
        Choice, CommandHandler, CommandId, CommandSpec, Description, DesktopClient, Error,
        ExportRegistry, HostId, Invocation, Kind, MAX_BYTES, ObjectRef, ProviderId, Registry,
        Reporter, RequestId, Resolution, ResolvedObject, Shelf, ShelfOwner, ShelfState, State,
    },
    moonframe_fs::offer::WavOffer,
    moonframe_providers::{Event, Handle, from_json},
    serde_json::json,
    std::{
        collections::BTreeMap,
        env, fs,
        io::Read,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, mpsc},
        time::{Duration, Instant},
    },
};

struct Ended;
impl PlaybackStream for Ended {
    fn playhead_frame(&self) -> usize {
        0
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        true
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}

#[derive(Default)]
struct RecordingSink(Mutex<Vec<Vec<f32>>>);

impl AudioBackend for RecordingSink {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        vec![]
    }

    fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        panic!("preview must never open audio capture")
    }

    fn start_play(
        &self,
        mut channels: Vec<Vec<f32>>,
        _rate: u32,
        _from: usize,
        _to: usize,
        _looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        self.0.lock().unwrap().push(channels.remove(0));
        Ok(Box::new(Ended))
    }
}

impl CommandHandler for RecordingSink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        let player = PreviewPlayer::start_owned(self, bytes).map_err(|_| Error::DeviceFailed)?;
        assert!(reporter.running());
        assert!(player.finished().unwrap());
        assert!(reporter.complete());
        Ok(())
    }
}

struct ChildPeerHandler;

impl CommandHandler for ChildPeerHandler {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        use {
            moonframe_desktop::transport::{Outcome, Peer},
            std::{process::Command, sync::atomic::AtomicBool},
        };
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        let exe = env::current_exe().map_err(|_| Error::Unavailable)?;
        let peer = Peer::spawn(Command::new(exe).arg("--shelf-player-peer"))
            .map_err(|_| Error::Unavailable)?;
        let outcome = peer
            .play(
                &reporter.id().to_string(),
                &bytes,
                &AtomicBool::new(false),
                || {
                    reporter.running();
                },
            )
            .map_err(|_| Error::Unavailable)?;
        match outcome {
            Outcome::Completed => {
                reporter.complete();
                Ok(())
            },
            Outcome::Cancelled => {
                reporter.cancelled();
                Ok(())
            },
            Outcome::Unknown => {
                reporter.unknown();
                Ok(())
            },
            Outcome::Failed(_) => Err(Error::DeviceFailed),
        }
    }
}

struct CapturedEntry {
    label: String,
    snapshot: Data,
    ticket: String,
}

struct CabinetWavOwner {
    dir: PathBuf,
    entries: Mutex<BTreeMap<ObjectRef, CapturedEntry>>,
}

impl CabinetWavOwner {
    fn open_cabinet(snapshot: &Data) -> Workspace {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
            path: root.join("examples/cabinet"),
            keep: vec![],
        });
        let mut ws = Workspace::open_with(roots, false, None);
        ws.set_host("fs", snapshot.clone());
        ws.send("browser", "browser", "move-down".into());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        ws
    }

    fn capture_selection(dir: &Path) -> (ObjectRef, Description, CapturedEntry) {
        let (tx, rx) = mpsc::channel();
        let settings = from_json(&json!({
            "start": dir,
            "writers": ["browser"],
            "file_exchange": "browser",
        }))
        .unwrap();
        let host = Handle::new(
            "fs",
            dir,
            settings,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    let _ = tx.send(data);
                }
            }),
        );
        let mut provider = moonframe_fs::native();
        provider.start(&host).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let (snapshot, ticket, label) = loop {
            let snapshot = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            let found = {
                let Some(listing) = snapshot
                    .get("directories")
                    .and_then(|d| d.get(dir.to_str().unwrap()))
                else {
                    continue;
                };
                if listing.get("partial").and_then(Data::as_bool) != Some(false) {
                    continue;
                }
                let Some(Data::VirtualList(rows)) = listing.get("entries") else {
                    continue;
                };
                let Some(first) = rows.get(0) else {
                    continue;
                };
                let id = first.get("id").and_then(Data::as_str).unwrap();
                let name = first.get("name").and_then(Data::as_str).unwrap().to_owned();
                (format!("{}.1.{id}", rows.revision()), name)
            };
            break (snapshot, found.0, found.1);
        };
        let ws = Self::open_cabinet(&snapshot);
        let offer = WavOffer::selected(&ws, "browser", &ticket).unwrap();
        let object = ObjectRef::wav("cabinet", "fs", &offer.revision().to_string()).unwrap();
        let entry = CapturedEntry {
            label: label.clone(),
            snapshot,
            ticket,
        };
        (object, Description::wav(label), entry)
    }
}

impl ShelfOwner for CabinetWavOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        let (label, snapshot, ticket) = {
            let guard = self.entries.lock().unwrap();
            let Some(entry) = guard.get(staged) else {
                return Ok(Resolution::Expired);
            };
            (
                entry.label.clone(),
                entry.snapshot.clone(),
                entry.ticket.clone(),
            )
        };
        let ws = Self::open_cabinet(&snapshot);
        let offer = match WavOffer::selected(&ws, "browser", &ticket) {
            Ok(offer) => offer,
            Err(moonframe_fs::offer::Error::Stale) => return Ok(Resolution::Expired),
            Err(_) => return Err(Error::Denied),
        };
        match offer.snapshot(MAX_BYTES, || false) {
            Ok(bytes) => Ok(Resolution::Ready(ResolvedObject {
                object: staged.clone(),
                description: Description::wav(label.clone()),
                source: Arc::new(BytesSource::wav(label, bytes)?),
            })),
            Err(moonframe_fs::offer::Error::Stale) => Ok(Resolution::Expired),
            Err(_) => Err(Error::Denied),
        }
    }

    fn relink(
        &self,
        _staged: &ObjectRef,
        _hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        let (object, description, entry) = Self::capture_selection(&self.dir);
        let ws = Self::open_cabinet(&entry.snapshot);
        let offer = WavOffer::selected(&ws, "browser", &entry.ticket).map_err(|_| Error::Stale)?;
        let bytes = offer
            .snapshot(MAX_BYTES, || false)
            .map_err(|_| Error::Stale)?;
        let label = description.label.clone();
        self.entries.lock().unwrap().insert(object.clone(), entry);
        Ok(ResolvedObject {
            object,
            description,
            source: Arc::new(BytesSource::wav(label, bytes)?),
        })
    }
}

struct StudioOwner {
    bytes: Vec<u8>,
}

impl ShelfOwner for StudioOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        Ok(Resolution::Ready(ResolvedObject {
            object: staged.clone(),
            description: Description::wav("Studio Take 4.wav"),
            source: Arc::new(BytesSource::wav("Studio Take 4.wav", self.bytes.clone())?),
        }))
    }
}

fn wav(sample: f32) -> Vec<u8> {
    encode_wav(&[vec![sample; 1024]], 48_000, BitDepth::Float32).unwrap()
}

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    if env::args_os().nth(1).as_deref() == Some("--shelf-player-peer".as_ref()) {
        use moonframe_desktop::transport::{self, Playback};
        struct PeerSink;
        impl Playback for PeerSink {
            fn finished(&mut self) -> Result<bool, String> {
                Ok(true)
            }
        }
        transport::serve(|bytes| {
            let sink = RecordingSink::default();
            let preview = PreviewPlayer::start(&sink, bytes).map_err(|_| "invalid".to_owned())?;
            if !preview.finished().map_err(|_| "device_failed".to_owned())? {
                return Err("device_failed".into());
            }
            Ok(PeerSink)
        })?;
        return Ok(());
    }

    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().canonicalize()?;
    let wav_path = dir.join("Pacific.wav");
    fs::write(&wav_path, wav(0.25))?;

    // 1. Construct host-scoped registry, directory, shelf and foreign exporter.
    let registry = Registry::new();
    let policy = AppPolicy::trusted_children()
        .allow_package(
            "app.moonframe.player-monitor",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        )?
        .allow_command(CommandId::new("audio.play-object")?)
        .allow_representation("audio/wav")?;
    let directory = AppDirectory::new(registry.clone(), policy);
    let shelf = Shelf::new();
    let exports = ExportRegistry::standard();

    // 2. Register two eligible players with authenticated identities.
    let primary_sink = Arc::new(RecordingSink::default());
    let mut primary_handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
    primary_handlers.insert(CommandId::new("audio.play-object")?, primary_sink.clone());
    let _primary_lease = directory.register(
        "player-primary",
        AppIdentity::TrustedChild,
        AppDescriptor {
            app: AppId::new("player.primary")?,
            title: "Primary Player".into(),
            commands: vec![CommandSpec::play_wav()],
        },
        primary_handlers,
    )?;

    let monitor_handler: Arc<dyn CommandHandler> = Arc::new(ChildPeerHandler);
    let mut monitor_handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
    monitor_handlers.insert(CommandId::new("audio.play-object")?, monitor_handler);
    let _monitor_lease = directory.register(
        "player-monitor",
        AppIdentity::AuthenticatedPackage {
            package: "app.moonframe.player-monitor".into(),
            digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .into(),
        },
        AppDescriptor {
            app: AppId::new("player.monitor")?,
            title: "Monitor Player".into(),
            commands: vec![CommandSpec::play_wav()],
        },
        monitor_handlers,
    )?;

    // 3. Register two independent owners on the host-scoped shelf.
    let (cab_obj, cab_desc, cab_entry) = CabinetWavOwner::capture_selection(&dir);
    let mut cab_map = BTreeMap::new();
    cab_map.insert(cab_obj.clone(), cab_entry);
    let cabinet_owner = Arc::new(CabinetWavOwner {
        dir: dir.clone(),
        entries: Mutex::new(cab_map),
    });
    let cabinet_lease = shelf.register_owner(
        HostId::new("cabinet")?,
        ProviderId::new("fs")?,
        cabinet_owner,
    )?;
    let studio_owner = Arc::new(StudioOwner { bytes: wav(0.5) });
    let studio_lease = shelf.register_owner(
        HostId::new("studio")?,
        ProviderId::new("recordings")?,
        studio_owner,
    )?;

    let cab_item = cabinet_lease.stage(cab_obj, cab_desc, Some(Duration::from_secs(60)))?;
    let studio_obj = ObjectRef::wav("studio", "recordings", "take-4")?;
    let studio_item = studio_lease.stage(
        studio_obj,
        Description::wav("Studio Take 4.wav"),
        Some(Duration::from_secs(60)),
    )?;
    let page = shelf.list(None, 10)?;
    assert_eq!(page.items.len(), 2);
    println!("staged {} items from independent owners", page.total);

    // 4. Two eligible players require an explicit choice.
    let play_cmd = CommandId::new("audio.play-object")?;
    let Choice::Ambiguous(candidates) = directory.choose(&Kind::audio(), "audio/wav", &play_cmd)?
    else {
        panic!("two eligible players must require an explicit choice");
    };
    assert_eq!(candidates.len(), 2);
    let monitor_choice = candidates
        .iter()
        .find(|c| c.app.as_str() == "player.monitor")
        .unwrap();
    let primary_choice = candidates
        .iter()
        .find(|c| c.app.as_str() == "player.primary")
        .unwrap();

    // 5. Cross app boundary with a fresh recipient-bound offer to Monitor Player.
    let client = registry.client();
    let resolved = shelf.resolve(&cab_item.id)?;
    let _grant = directory.offer_to(
        &client,
        &monitor_choice.offer.target,
        resolved.object.clone(),
        resolved.source,
    )?;
    // Unchosen player receives no grant and cannot invoke.
    assert_eq!(
        client.invoke(Invocation {
            request: RequestId::random(),
            target: primary_choice.offer.target.clone(),
            object: Some(resolved.object.clone()),
        }),
        Err(Error::Denied)
    );
    let op = client.invoke(Invocation {
        request: RequestId::random(),
        target: monitor_choice.offer.target.clone(),
        object: Some(resolved.object),
    })?;
    assert_eq!(client.watch(op, 0)?.recv()?.state, State::Completed);
    println!("explicitly chose player.monitor and completed cross-boundary playback");

    // 6. Save preference and play Studio item through Primary Player.
    directory.set_preference(
        Kind::audio(),
        "audio/wav",
        play_cmd.clone(),
        AppId::new("player.primary")?,
    )?;
    let Choice::Preferred { chosen, .. } =
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd)?
    else {
        panic!("expected saved preference");
    };
    let resolved = shelf.resolve(&studio_item.id)?;
    let _grant = directory.offer_to(
        &client,
        &chosen.offer.target,
        resolved.object.clone(),
        resolved.source,
    )?;
    let op = client.invoke(Invocation {
        request: RequestId::random(),
        target: chosen.offer.target,
        object: Some(resolved.object),
    })?;
    assert_eq!(client.watch(op, 0)?.recv()?.state, State::Completed);
    assert_eq!(primary_sink.0.lock().unwrap().len(), 1);
    println!("saved preference routed studio item to player.primary");

    // 7. Replace Cabinet file -> stale/expired -> relink -> export to unprivileged consumer.
    fs::rename(&wav_path, dir.join("Zephyr-old.wav"))?;
    fs::write(&wav_path, wav(-0.75))?;
    assert_eq!(shelf.resolve(&cab_item.id).err(), Some(Error::Stale));
    assert_eq!(shelf.get(&cab_item.id)?.state, ShelfState::Expired);
    let relinked = shelf.relink(&cab_item.id, None, Some(Duration::from_secs(60)))?;
    assert_eq!(relinked.state, ShelfState::Active);
    let exported = exports.export_from_shelf(&shelf, &cab_item.id, "audio/wav", MAX_BYTES)?;
    assert_eq!(exported.media_type, "audio/wav");
    assert_eq!(exported.suggested_name, "Pacific.wav");
    assert!(!exported.bytes.is_empty());
    println!(
        "relinked expired Cabinet item and exported {} ({} bytes) for foreign consumer",
        exported.suggested_name,
        exported.bytes.len()
    );

    // 8. Owner offline, revoke, remove.
    drop(studio_lease);
    assert_eq!(shelf.get(&studio_item.id)?.state, ShelfState::Offline);
    cabinet_lease.revoke(&cab_item.id)?;
    assert_eq!(shelf.get(&cab_item.id)?.state, ShelfState::Revoked);
    assert_eq!(
        exports
            .export_from_shelf(&shelf, &cab_item.id, "audio/wav", MAX_BYTES)
            .err(),
        Some(Error::Denied)
    );
    shelf.remove(&cab_item.id)?;
    shelf.remove(&studio_item.id)?;
    assert_eq!(shelf.list(None, 10)?.total, 0);
    println!("shared_shelf fixture verified cleanly");
    Ok(())
}
