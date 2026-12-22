//! Acceptance tests for the host-scoped typed shelf (independent owners,
//! cursor pagination, offline, expiry, relink, revoke, remove), foreign
//! standard representation export adapters, real Cabinet WAV handoff and
//! preservation of Cabinet's existing path shelf.
#![allow(clippy::unwrap_used)]

use {
    moonframe_audio::{BitDepth, encode_wav},
    moonframe_core::{AppLayer, Roots, Workspace},
    moonframe_desktop::{
        BoundedReader, BytesSource, Description, Error, ExportAdapter, ExportRegistry,
        ExportedPayload, HostId, Kind, MAX_BYTES, MAX_PAGE_SIZE, ObjectRef, PlainTextExportAdapter,
        ProviderId, Resolution, ResolvedObject, Revision, Shelf, ShelfItemId, ShelfOwner,
        ShelfState, sanitize_name,
    },
    std::{
        collections::BTreeMap,
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    },
};

fn sample_wav(sample: f32) -> Vec<u8> {
    encode_wav(&[vec![sample; 512]], 48_000, BitDepth::Float32).unwrap()
}

struct DynamicOwner {
    shelf: Shelf,
    origin: HostId,
    provider: ProviderId,
    current_rev: Mutex<u64>,
    current_bytes: Mutex<Vec<u8>>,
    spoof_origin: Mutex<Option<HostId>>,
    reentrant_list_seen: AtomicUsize,
}

impl ShelfOwner for DynamicOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        let page = self.shelf.list(None, 16)?;
        self.reentrant_list_seen
            .store(page.total, Ordering::Relaxed);

        let rev = *self.current_rev.lock().unwrap();
        if staged.revision.as_str() != rev.to_string() {
            return Ok(Resolution::Expired);
        }
        let mut obj = staged.clone();
        if let Some(spoof) = self.spoof_origin.lock().unwrap().clone() {
            obj.origin = spoof;
        }
        let bytes = self.current_bytes.lock().unwrap().clone();
        Ok(Resolution::Ready(ResolvedObject {
            object: obj,
            description: Description::wav(format!("Take-{rev}.wav")),
            source: Arc::new(BytesSource::wav(format!("Take-{rev}.wav"), bytes)?),
        }))
    }

    fn relink(
        &self,
        staged: &ObjectRef,
        hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        let rev = *self.current_rev.lock().unwrap();
        let next_obj = match hint {
            Some(h) => h.clone(),
            None => ObjectRef {
                origin: self.origin.clone(),
                provider: self.provider.clone(),
                kind: staged.kind.clone(),
                id: staged.id.clone(),
                revision: Revision::new(rev.to_string())?,
            },
        };
        let bytes = self.current_bytes.lock().unwrap().clone();
        let label = format!("Take-{rev}.wav");
        Ok(ResolvedObject {
            object: next_obj,
            description: Description::wav(label.clone()),
            source: Arc::new(BytesSource::wav(label, bytes)?),
        })
    }
}

#[test]
fn shelf_independent_owners_pagination_and_reentrant_resolve() {
    let shelf = Shelf::new();
    let owner_a = Arc::new(DynamicOwner {
        shelf: shelf.clone(),
        origin: HostId::new("cabinet").unwrap(),
        provider: ProviderId::new("fs").unwrap(),
        current_rev: Mutex::new(1),
        current_bytes: Mutex::new(sample_wav(0.2)),
        spoof_origin: Mutex::new(None),
        reentrant_list_seen: AtomicUsize::new(0),
    });
    let owner_b = Arc::new(DynamicOwner {
        shelf: shelf.clone(),
        origin: HostId::new("studio").unwrap(),
        provider: ProviderId::new("recordings").unwrap(),
        current_rev: Mutex::new(1),
        current_bytes: Mutex::new(sample_wav(0.4)),
        spoof_origin: Mutex::new(None),
        reentrant_list_seen: AtomicUsize::new(0),
    });

    let lease_a = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner_a.clone(),
        )
        .unwrap();
    assert_eq!(
        shelf
            .register_owner(
                HostId::new("cabinet").unwrap(),
                ProviderId::new("fs").unwrap(),
                owner_a.clone(),
            )
            .err(),
        Some(Error::Conflict)
    );
    let lease_b = shelf
        .register_owner(
            HostId::new("studio").unwrap(),
            ProviderId::new("recordings").unwrap(),
            owner_b.clone(),
        )
        .unwrap();

    let foreign_obj = ObjectRef::wav("studio", "recordings", "1").unwrap();
    assert_eq!(
        lease_a.stage(foreign_obj.clone(), Description::wav("spoof.wav"), None),
        Err(Error::Denied)
    );

    let i1 = lease_a
        .stage(
            ObjectRef::wav("cabinet", "fs", "1").unwrap(),
            Description::wav("One.wav"),
            None,
        )
        .unwrap();
    let i2 = lease_b
        .stage(foreign_obj, Description::wav("Two.wav"), None)
        .unwrap();
    let i3 = lease_a
        .stage(
            ObjectRef::wav("cabinet", "fs", "1").unwrap(),
            Description::wav("Three.wav"),
            None,
        )
        .unwrap();

    assert_eq!(lease_a.revoke(&i2.id), Err(Error::Denied));
    assert_eq!(shelf.list(None, 0), Err(Error::Invalid));
    assert_eq!(shelf.list(None, MAX_PAGE_SIZE + 1), Err(Error::Invalid));

    let p1 = shelf.list(None, 2).unwrap();
    assert_eq!(p1.total, 3);
    assert_eq!(
        p1.items
            .iter()
            .map(|i| i.label.as_str())
            .collect::<Vec<_>>(),
        ["One.wav", "Two.wav"]
    );
    assert!(p1.next.is_some());
    let p2 = shelf.list(p1.next, 2).unwrap();
    assert_eq!(
        p2.items
            .iter()
            .map(|i| i.label.as_str())
            .collect::<Vec<_>>(),
        ["Three.wav"]
    );
    assert!(p2.next.is_none());

    let resolved = shelf.resolve(&i1.id).unwrap();
    assert_eq!(owner_a.reentrant_list_seen.load(Ordering::Relaxed), 3);
    assert_eq!(resolved.object, i1.object);

    *owner_a.spoof_origin.lock().unwrap() = Some(HostId::new("studio").unwrap());
    assert_eq!(shelf.resolve(&i3.id).err(), Some(Error::Denied));
    *owner_a.spoof_origin.lock().unwrap() = None;
}

#[test]
fn shelf_offline_expiry_relink_revoke_and_remove() {
    let clock = Arc::new(Mutex::new(Instant::now()));
    let now = clock.clone();
    let shelf = Shelf::with_clock(Arc::new(move || *now.lock().unwrap()));

    let owner = Arc::new(DynamicOwner {
        shelf: shelf.clone(),
        origin: HostId::new("cabinet").unwrap(),
        provider: ProviderId::new("fs").unwrap(),
        current_rev: Mutex::new(1),
        current_bytes: Mutex::new(sample_wav(0.25)),
        spoof_origin: Mutex::new(None),
        reentrant_list_seen: AtomicUsize::new(0),
    });
    let lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner.clone(),
        )
        .unwrap();
    let item = lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "1").unwrap(),
            Description::wav("Pacific.wav"),
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    let doomed = lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "1").unwrap(),
            Description::wav("Temp.wav"),
            Some(Duration::from_secs(30)),
        )
        .unwrap();

    drop(lease);
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Offline);
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Unavailable));
    let lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner.clone(),
        )
        .unwrap();
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Active);

    *clock.lock().unwrap() += Duration::from_secs(31);
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Expired);
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));

    let removed = shelf.remove(&doomed.id).unwrap();
    assert_eq!(removed.state, ShelfState::Expired);
    assert_eq!(shelf.get(&doomed.id), Err(Error::Stale));

    let bad_hint = ObjectRef::wav("other", "fs", "2").unwrap();
    assert_eq!(
        shelf.relink(&item.id, Some(bad_hint), Some(Duration::from_secs(60))),
        Err(Error::Denied)
    );

    *owner.current_rev.lock().unwrap() = 2;
    *owner.current_bytes.lock().unwrap() = sample_wav(0.75);
    let relinked = shelf
        .relink(&item.id, None, Some(Duration::from_secs(60)))
        .unwrap();
    assert_eq!(relinked.id, item.id);
    assert_eq!(relinked.order, item.order);
    assert_eq!(relinked.object.revision.as_str(), "2");
    assert_eq!(relinked.state, ShelfState::Active);
    assert!(shelf.resolve(&item.id).is_ok());

    *owner.current_rev.lock().unwrap() = 3;
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Expired);

    let revoked = lease.revoke(&item.id).unwrap();
    assert_eq!(revoked.state, ShelfState::Revoked);
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Denied));
    assert_eq!(shelf.relink(&item.id, None, None), Err(Error::Denied));
    assert_eq!(shelf.remove(&item.id).unwrap().state, ShelfState::Revoked);
    assert_eq!(shelf.remove(&ShelfItemId::random()), Err(Error::Stale));
}

struct BadNameAdapter(Kind);
impl ExportAdapter for BadNameAdapter {
    fn source_kind(&self) -> &Kind {
        &self.0
    }

    fn source_representation(&self) -> &str {
        "text/plain"
    }

    fn target_media_type(&self) -> &str {
        "text/markdown"
    }

    fn export(
        &self,
        _: &Description,
        _: BoundedReader,
        _: usize,
    ) -> Result<ExportedPayload, Error> {
        Ok(ExportedPayload {
            media_type: "text/markdown".into(),
            suggested_name: "../escape.md".into(),
            bytes: b"# hi".to_vec(),
        })
    }
}

#[test]
fn foreign_export_adapters_deliberate_standard_representations_only() {
    assert_eq!(
        sanitize_name("../../etc/passwd", "audio", Some("wav")),
        "passwd.wav"
    );
    assert_eq!(
        sanitize_name("/Users/alice/Private/Take 1.wav", "audio", Some("wav")),
        "Take 1.wav"
    );
    assert_eq!(sanitize_name("...", "audio", Some("wav")), "audio.wav");

    let mut exports = ExportRegistry::standard();
    assert_eq!(
        exports.register(Arc::new(PlainTextExportAdapter::default())),
        Err(Error::Conflict)
    );
    exports
        .register(Arc::new(BadNameAdapter(Kind::text())))
        .unwrap();

    let clock = Arc::new(Mutex::new(Instant::now()));
    let now = clock.clone();
    let shelf = Shelf::with_clock(Arc::new(move || *now.lock().unwrap()));

    struct StaticOwner(Mutex<BTreeMap<ObjectRef, (Description, Vec<u8>)>>);
    impl ShelfOwner for StaticOwner {
        fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
            let guard = self.0.lock().unwrap();
            let Some((desc, bytes)) = guard.get(staged) else {
                return Ok(Resolution::Expired);
            };
            Ok(Resolution::Ready(ResolvedObject {
                object: staged.clone(),
                description: desc.clone(),
                source: Arc::new(BytesSource::new(desc.clone(), bytes.clone())?),
            }))
        }
    }

    let wav_obj = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let bad_wav_obj = ObjectRef::wav("cabinet", "fs", "2").unwrap();
    let txt_obj = ObjectRef {
        origin: HostId::new("cabinet").unwrap(),
        provider: ProviderId::new("fs").unwrap(),
        kind: Kind::text(),
        id: moonframe_desktop::ObjectId::random(),
        revision: Revision::new("1").unwrap(),
    };
    let bad_utf8_obj = ObjectRef {
        origin: HostId::new("cabinet").unwrap(),
        provider: ProviderId::new("fs").unwrap(),
        kind: Kind::text(),
        id: moonframe_desktop::ObjectId::random(),
        revision: Revision::new("2").unwrap(),
    };

    let wav_bytes = sample_wav(0.35);
    let mut map = BTreeMap::new();
    map.insert(
        wav_obj.clone(),
        (
            Description::wav("/secret/dir/Pacific.wav"),
            wav_bytes.clone(),
        ),
    );
    map.insert(
        bad_wav_obj.clone(),
        (Description::wav("fake.wav"), b"not a wav file".to_vec()),
    );
    map.insert(
        txt_obj.clone(),
        (
            Description::new("notes", vec!["text/plain".into()]),
            b"hello world".to_vec(),
        ),
    );
    map.insert(
        bad_utf8_obj.clone(),
        (Description::new("bad", vec!["text/plain".into()]), vec![
            0xff, 0xfe, 0xfd,
        ]),
    );
    let owner = Arc::new(StaticOwner(Mutex::new(map)));
    let lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner,
        )
        .unwrap();

    let wav_item = lease
        .stage(
            wav_obj,
            Description::wav("/secret/dir/Pacific.wav"),
            Some(Duration::from_secs(60)),
        )
        .unwrap();
    let bad_wav_item = lease
        .stage(bad_wav_obj, Description::wav("fake.wav"), None)
        .unwrap();
    let txt_item = lease
        .stage(
            txt_obj,
            Description::new("notes", vec!["text/plain".into()]),
            None,
        )
        .unwrap();
    let bad_utf8_item = lease
        .stage(
            bad_utf8_obj,
            Description::new("bad", vec!["text/plain".into()]),
            None,
        )
        .unwrap();

    let payload = exports
        .export_from_shelf(&shelf, &wav_item.id, "audio/wav", MAX_BYTES)
        .unwrap();
    assert_eq!(payload.media_type, "audio/wav");
    assert_eq!(payload.suggested_name, "Pacific.wav");
    assert_eq!(payload.bytes, wav_bytes);

    assert_eq!(
        exports.export_from_shelf(&shelf, &wav_item.id, "audio/wav", 64),
        Err(Error::TooLarge)
    );
    assert_eq!(
        exports.export_from_shelf(&shelf, &bad_wav_item.id, "audio/wav", MAX_BYTES),
        Err(Error::Invalid)
    );
    assert_eq!(
        exports.export_from_shelf(&shelf, &wav_item.id, "application/x-moonframe", MAX_BYTES),
        Err(Error::Invalid)
    );
    assert_eq!(
        exports.export_from_shelf(&shelf, &wav_item.id, "text/uri-list", MAX_BYTES),
        Err(Error::Invalid)
    );
    assert_eq!(
        exports.export_from_shelf(&shelf, &wav_item.id, "text/plain", MAX_BYTES),
        Err(Error::Unsupported)
    );

    let text_payload = exports
        .export_from_shelf(&shelf, &txt_item.id, "text/plain", MAX_BYTES)
        .unwrap();
    assert_eq!(text_payload.suggested_name, "notes.txt");
    assert_eq!(text_payload.bytes, b"hello world");
    assert_eq!(
        exports.export_from_shelf(&shelf, &bad_utf8_item.id, "text/plain", MAX_BYTES),
        Err(Error::Invalid)
    );
    assert_eq!(
        exports.export_from_shelf(&shelf, &txt_item.id, "text/markdown", MAX_BYTES),
        Err(Error::Invalid)
    );

    *clock.lock().unwrap() += Duration::from_secs(61);
    assert_eq!(
        exports.export_from_shelf(&shelf, &wav_item.id, "audio/wav", MAX_BYTES),
        Err(Error::Stale)
    );
    shelf.revoke(&txt_item.id).unwrap();
    assert_eq!(
        exports.export_from_shelf(&shelf, &txt_item.id, "text/plain", MAX_BYTES),
        Err(Error::Denied)
    );
    drop(lease);
    assert_eq!(
        exports.export_from_shelf(&shelf, &bad_wav_item.id, "audio/wav", MAX_BYTES),
        Err(Error::Unavailable)
    );
}

#[test]
fn cabinet_path_shelf_remains_intact_alongside_typed_shelf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let shelf_component = root.join("examples/cabinet/components/cabinet-shelf.luau");
    assert!(shelf_component.is_file());
    let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/cabinet"),
        keep: vec![],
    });
    let ws = Workspace::open_with(roots, false, None);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[cfg(unix)]
#[test]
fn real_cabinet_wav_crosses_app_boundary_via_chosen_player_and_relinks_on_replace() {
    use {
        moonframe_audio::{AudioBackend, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer},
        moonframe_core::Data,
        moonframe_desktop::{
            AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy, Choice,
            CommandHandler, CommandId, CommandSpec, DesktopClient, Invocation, Registry, Reporter,
            RequestId, State,
        },
        moonframe_fs::offer::WavOffer,
        moonframe_providers::{Event, Handle, from_json},
        serde_json::json,
        std::{fs, io::Read, sync::mpsc},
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
    struct Sink(Mutex<Vec<Vec<f32>>>);
    impl AudioBackend for Sink {
        fn list_inputs(&self) -> Vec<DeviceInfo> {
            vec![]
        }

        fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
            panic!("preview must never open capture")
        }

        fn start_play(
            &self,
            mut channels: Vec<Vec<f32>>,
            _: u32,
            _: usize,
            _: usize,
            _: bool,
        ) -> Result<Box<dyn PlaybackStream>, String> {
            self.0.lock().unwrap().push(channels.remove(0));
            Ok(Box::new(Ended))
        }
    }
    impl CommandHandler for Sink {
        fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            let mut bytes = Vec::new();
            input
                .open()?
                .read_to_end(&mut bytes)
                .map_err(|_| Error::Denied)?;
            let preview = PreviewPlayer::start_owned(self, bytes).map_err(|_| Error::Invalid)?;
            assert!(reporter.running());
            assert!(preview.finished().unwrap());
            assert!(reporter.complete());
            Ok(())
        }
    }

    fn capture_dir(dir: &Path) -> (Data, String, String, ObjectRef) {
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
        let (snapshot, ticket, name) = loop {
            let snapshot = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            let picked = {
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
            break (snapshot, picked.0, picked.1);
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
            path: root.join("examples/cabinet"),
            keep: vec![],
        });
        let mut ws = Workspace::open_with(roots, false, None);
        ws.set_host("fs", snapshot.clone());
        ws.send("browser", "browser", "move-down".into());
        let offer = WavOffer::selected(&ws, "browser", &ticket).unwrap();
        let obj = ObjectRef::wav("cabinet", "fs", &offer.revision().to_string()).unwrap();
        (snapshot, ticket, name, obj)
    }

    struct RealCabinetOwner {
        dir: std::path::PathBuf,
        entries: Mutex<BTreeMap<ObjectRef, (Data, String, String)>>,
    }
    impl ShelfOwner for RealCabinetOwner {
        fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
            let (snapshot, ticket, name) = {
                let guard = self.entries.lock().unwrap();
                let Some(entry) = guard.get(staged) else {
                    return Ok(Resolution::Expired);
                };
                entry.clone()
            };
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
                path: root.join("examples/cabinet"),
                keep: vec![],
            });
            let mut ws = Workspace::open_with(roots, false, None);
            ws.set_host("fs", snapshot);
            ws.send("browser", "browser", "move-down".into());
            let Ok(offer) = WavOffer::selected(&ws, "browser", &ticket) else {
                return Ok(Resolution::Expired);
            };
            match offer.snapshot(MAX_BYTES, || false) {
                Ok(bytes) => Ok(Resolution::Ready(ResolvedObject {
                    object: staged.clone(),
                    description: Description::wav(name.clone()),
                    source: Arc::new(BytesSource::wav(name, bytes)?),
                })),
                Err(_) => Ok(Resolution::Expired),
            }
        }

        fn relink(&self, _: &ObjectRef, _: Option<&ObjectRef>) -> Result<ResolvedObject, Error> {
            let (snapshot, ticket, name, obj) = capture_dir(&self.dir);
            self.entries
                .lock()
                .unwrap()
                .insert(obj.clone(), (snapshot, ticket, name.clone()));
            match self.resolve(&obj)? {
                Resolution::Ready(r) => Ok(r),
                _ => Err(Error::Stale),
            }
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("Pacific.wav");
    fs::write(&file, sample_wav(0.25)).unwrap();

    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let sink_a = Arc::new(Sink::default());
    let sink_b = Arc::new(Sink::default());
    let play_cmd = CommandId::new("audio.play-object").unwrap();
    let mut ha: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
    ha.insert(play_cmd.clone(), sink_a.clone());
    let mut hb: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
    hb.insert(play_cmd.clone(), sink_b.clone());
    let _la = directory
        .register(
            "player-a",
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new("player.a").unwrap(),
                title: "Player A".into(),
                commands: vec![CommandSpec::play_wav()],
            },
            ha,
        )
        .unwrap();
    let _lb = directory
        .register(
            "player-b",
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new("player.b").unwrap(),
                title: "Player B".into(),
                commands: vec![CommandSpec::play_wav()],
            },
            hb,
        )
        .unwrap();

    let shelf = Shelf::new();
    let (snapshot, ticket, name, obj) = capture_dir(&dir);
    let mut map = BTreeMap::new();
    map.insert(obj.clone(), (snapshot, ticket, name.clone()));
    let owner = Arc::new(RealCabinetOwner {
        dir: dir.clone(),
        entries: Mutex::new(map),
    });
    let lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner,
        )
        .unwrap();
    let staged = lease.stage(obj, Description::wav(name), None).unwrap();

    let Choice::Ambiguous(candidates) = directory
        .choose(&Kind::audio(), "audio/wav", &play_cmd)
        .unwrap()
    else {
        panic!("expected Ambiguous");
    };
    let client = registry.client();
    let resolved = shelf.resolve(&staged.id).unwrap();
    let _grant = directory
        .offer_to(
            &client,
            &candidates[1].offer.target,
            resolved.object.clone(),
            resolved.source,
        )
        .unwrap();
    let op = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: candidates[1].offer.target.clone(),
            object: Some(resolved.object),
        })
        .unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Completed);
    assert_eq!(sink_b.0.lock().unwrap().as_slice(), [vec![0.25; 512]]);
    assert!(sink_a.0.lock().unwrap().is_empty());

    fs::rename(&file, dir.join("Zephyr.wav")).unwrap();
    fs::write(&file, sample_wav(-0.5)).unwrap();
    assert_eq!(shelf.resolve(&staged.id).err(), Some(Error::Stale));
    assert_eq!(shelf.get(&staged.id).unwrap().state, ShelfState::Expired);
    let relinked = shelf.relink(&staged.id, None, None).unwrap();
    assert_eq!(relinked.state, ShelfState::Active);

    let resolved2 = shelf.resolve(&staged.id).unwrap();
    let _grant2 = directory
        .offer_to(
            &client,
            &candidates[0].offer.target,
            resolved2.object.clone(),
            resolved2.source,
        )
        .unwrap();
    let op2 = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: candidates[0].offer.target.clone(),
            object: Some(resolved2.object),
        })
        .unwrap();
    assert_eq!(client.status(op2).unwrap().state, State::Completed);
    assert_eq!(sink_a.0.lock().unwrap().as_slice(), [vec![-0.5; 512]]);
}
