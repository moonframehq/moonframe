//! Regression tests for Shelf::resolve / relink concurrency & identity guards,
//! extreme TTL arithmetic, and ExportRegistry standard-type allowlist +
//! changed-identity fail-closed behavior.
#![allow(clippy::unwrap_used)]

use {
    moonframe_audio::{BitDepth, encode_wav},
    moonframe_desktop::{
        BoundedReader, BytesSource, DescribePermit, Description, Error, ExportAdapter,
        ExportRegistry, ExportedPayload, HostId, Kind, MAX_BYTES, ObjectId, ObjectRef,
        ObjectSource, OwnerLease, ProviderId, ReadOnce, Resolution, ResolvedObject, Revision,
        Shelf, ShelfItemId, ShelfOwner, ShelfState,
    },
    std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
};

fn sample_wav(sample: f32) -> Vec<u8> {
    encode_wav(&[vec![sample; 256]], 48_000, BitDepth::Float32).unwrap()
}

struct DummyAdapter {
    kind: Kind,
    source: &'static str,
    target: &'static str,
}

impl ExportAdapter for DummyAdapter {
    fn source_kind(&self) -> &Kind {
        &self.kind
    }

    fn source_representation(&self) -> &str {
        self.source
    }

    fn target_media_type(&self) -> &str {
        self.target
    }

    fn export(
        &self,
        _: &Description,
        _: BoundedReader,
        _: usize,
    ) -> Result<ExportedPayload, Error> {
        Ok(ExportedPayload {
            media_type: self.target.into(),
            suggested_name: "ok.bin".into(),
            bytes: vec![1, 2, 3],
        })
    }
}

struct SimpleOwner {
    bytes: Vec<u8>,
}

impl ShelfOwner for SimpleOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        Ok(Resolution::Ready(ResolvedObject {
            object: staged.clone(),
            description: Description::wav("clip.wav"),
            source: Arc::new(BytesSource::wav("clip.wav", self.bytes.clone())?),
        }))
    }

    fn relink(
        &self,
        staged: &ObjectRef,
        hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        let mut next = hint.cloned().unwrap_or_else(|| staged.clone());
        next.revision = Revision::new("2")?;
        Ok(ResolvedObject {
            object: next,
            description: Description::wav("clip.wav"),
            source: Arc::new(BytesSource::wav("clip.wav", self.bytes.clone())?),
        })
    }
}

#[test]
fn extreme_ttl_rejected_without_panic_on_stage_and_relink() {
    let shelf = Shelf::new();
    let owner = Arc::new(SimpleOwner {
        bytes: sample_wav(0.1),
    });
    let lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            owner,
        )
        .unwrap();
    let obj = ObjectRef::wav("cabinet", "fs", "1").unwrap();

    assert_eq!(
        lease.stage(obj.clone(), Description::wav("a.wav"), Some(Duration::ZERO)),
        Err(Error::Invalid)
    );
    assert_eq!(
        lease.stage(obj.clone(), Description::wav("a.wav"), Some(Duration::MAX)),
        Err(Error::Invalid)
    );

    let staged = lease
        .stage(
            obj,
            Description::wav("a.wav"),
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    assert_eq!(
        shelf.relink(&staged.id, None, Some(Duration::ZERO)),
        Err(Error::Invalid)
    );
    assert_eq!(
        shelf.relink(&staged.id, None, Some(Duration::MAX)),
        Err(Error::Invalid)
    );
    // Original item remains intact after rejected relinks.
    assert_eq!(shelf.get(&staged.id).unwrap().object.revision.as_str(), "1");
}

#[test]
fn resolve_requires_exact_staged_id_kind_and_revision_except_explicit_relink() {
    #[derive(Clone, Copy)]
    enum Mode {
        WrongId,
        WrongKind,
        WrongRevision,
        RelinkWrongKind,
    }

    struct MutatingOwner {
        mode: Mutex<Mode>,
        bytes: Vec<u8>,
    }

    impl ShelfOwner for MutatingOwner {
        fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
            let mut obj = staged.clone();
            match *self.mode.lock().unwrap() {
                Mode::WrongId => obj.id = ObjectId::random(),
                Mode::WrongKind => obj.kind = Kind::text(),
                Mode::WrongRevision => obj.revision = Revision::new("999")?,
                Mode::RelinkWrongKind => {},
            }
            Ok(Resolution::Ready(ResolvedObject {
                object: obj,
                description: Description::wav("clip.wav"),
                source: Arc::new(BytesSource::wav("clip.wav", self.bytes.clone())?),
            }))
        }

        fn relink(
            &self,
            staged: &ObjectRef,
            _: Option<&ObjectRef>,
        ) -> Result<ResolvedObject, Error> {
            let mut obj = staged.clone();
            if matches!(*self.mode.lock().unwrap(), Mode::RelinkWrongKind) {
                obj.kind = Kind::text();
            }
            Ok(ResolvedObject {
                object: obj,
                description: Description::wav("clip.wav"),
                source: Arc::new(BytesSource::wav("clip.wav", self.bytes.clone())?),
            })
        }
    }

    let shelf = Shelf::new();
    let owner = Arc::new(MutatingOwner {
        mode: Mutex::new(Mode::WrongId),
        bytes: sample_wav(0.2),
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
            Description::wav("clip.wav"),
            None,
        )
        .unwrap();

    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Denied));
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Active);

    *owner.mode.lock().unwrap() = Mode::WrongKind;
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Denied));

    // Hint changing kind on relink is rejected before owner is called.
    let mut bad_hint = item.object.clone();
    bad_hint.kind = Kind::text();
    assert_eq!(
        shelf.relink(&item.id, Some(bad_hint), None),
        Err(Error::Denied)
    );

    // Owner attempting to change kind on relink is rejected.
    *owner.mode.lock().unwrap() = Mode::RelinkWrongKind;
    assert_eq!(shelf.relink(&item.id, None, None), Err(Error::Denied));

    // Silent revision change during resolve without explicit relink fails stale & expires.
    *owner.mode.lock().unwrap() = Mode::WrongRevision;
    assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Expired);
}

type Hook = Box<dyn Fn(&Shelf, &ShelfItemId) + Send + Sync>;

struct ReentrantOwner {
    shelf: Shelf,
    item_id: Mutex<Option<ShelfItemId>>,
    hook: Mutex<Option<Hook>>,
    reply: Mutex<fn(&ObjectRef, &[u8]) -> Result<Resolution, Error>>,
    bytes: Vec<u8>,
    relink_rev: Mutex<u64>,
}

impl ShelfOwner for ReentrantOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        let hook = self.hook.lock().unwrap().take();
        let id = self.item_id.lock().unwrap().clone();
        if let (Some(hook), Some(id)) = (hook, id) {
            hook(&self.shelf, &id);
        }
        let reply = *self.reply.lock().unwrap();
        reply(staged, &self.bytes)
    }

    fn relink(&self, staged: &ObjectRef, _: Option<&ObjectRef>) -> Result<ResolvedObject, Error> {
        let mut rev = self.relink_rev.lock().unwrap();
        *rev += 1;
        let mut next = staged.clone();
        next.revision = Revision::new(rev.to_string())?;
        Ok(ResolvedObject {
            object: next,
            description: Description::wav("relinked.wav"),
            source: Arc::new(BytesSource::wav("relinked.wav", self.bytes.clone())?),
        })
    }
}

fn reply_ready(staged: &ObjectRef, bytes: &[u8]) -> Result<Resolution, Error> {
    Ok(Resolution::Ready(ResolvedObject {
        object: staged.clone(),
        description: Description::wav("clip.wav"),
        source: Arc::new(BytesSource::wav("clip.wav", bytes.to_vec())?),
    }))
}

fn reply_revoked(_: &ObjectRef, _: &[u8]) -> Result<Resolution, Error> {
    Ok(Resolution::Revoked)
}

fn reply_expired(_: &ObjectRef, _: &[u8]) -> Result<Resolution, Error> {
    Ok(Resolution::Expired)
}

fn reply_denied(_: &ObjectRef, _: &[u8]) -> Result<Resolution, Error> {
    Err(Error::Denied)
}

#[test]
fn resolve_guards_all_returns_against_concurrent_relink_and_version_change() {
    for reply_fn in [reply_ready, reply_revoked, reply_expired, reply_denied] {
        let shelf = Shelf::new();
        let owner = Arc::new(ReentrantOwner {
            shelf: shelf.clone(),
            item_id: Mutex::new(None),
            hook: Mutex::new(Some(Box::new(|s, id| {
                s.relink(id, None, Some(Duration::from_secs(60))).unwrap();
            }))),
            reply: Mutex::new(reply_fn),
            bytes: sample_wav(0.3),
            relink_rev: Mutex::new(1),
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
                Description::wav("clip.wav"),
                None,
            )
            .unwrap();
        *owner.item_id.lock().unwrap() = Some(item.id.clone());

        // Every stale callback return (including Revoked and Err(Denied)) is rejected
        // with Stale and must NOT revoke or expire the concurrently relinked entry.
        assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));
        let after = shelf.get(&item.id).unwrap();
        assert_eq!(after.state, ShelfState::Active);
        assert_eq!(after.object.revision.as_str(), "2");
    }
}

#[test]
fn resolve_guards_all_returns_against_owner_offline_and_reregistration() {
    // 1. Owner goes offline mid-resolve: all returns fail Unavailable without revoking/expiring.
    for reply_fn in [reply_ready, reply_revoked, reply_expired, reply_denied] {
        let shelf = Shelf::new();
        let lease_slot: Arc<Mutex<Option<OwnerLease>>> = Arc::new(Mutex::new(None));
        let drop_slot = lease_slot.clone();
        let owner = Arc::new(ReentrantOwner {
            shelf: shelf.clone(),
            item_id: Mutex::new(None),
            hook: Mutex::new(Some(Box::new(move |_, _| {
                drop(drop_slot.lock().unwrap().take());
            }))),
            reply: Mutex::new(reply_fn),
            bytes: sample_wav(0.3),
            relink_rev: Mutex::new(1),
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
                Description::wav("clip.wav"),
                None,
            )
            .unwrap();
        *owner.item_id.lock().unwrap() = Some(item.id.clone());
        *lease_slot.lock().unwrap() = Some(lease);

        assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Unavailable));
        assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Offline);

        // Re-registering proves the item was never wrongly revoked or expired.
        let _re = shelf
            .register_owner(
                HostId::new("cabinet").unwrap(),
                ProviderId::new("fs").unwrap(),
                Arc::new(SimpleOwner {
                    bytes: sample_wav(0.3),
                }),
            )
            .unwrap();
        assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Active);
    }

    // 2. Owner drops AND re-registers mid-resolve: stale owner's Ready/Revoked rejected Stale.
    for reply_fn in [reply_ready, reply_revoked, reply_denied] {
        let shelf = Shelf::new();
        let lease_slot: Arc<Mutex<Option<OwnerLease>>> = Arc::new(Mutex::new(None));
        let swap_slot = lease_slot.clone();
        let owner = Arc::new(ReentrantOwner {
            shelf: shelf.clone(),
            item_id: Mutex::new(None),
            hook: Mutex::new(Some(Box::new(move |s, _| {
                drop(swap_slot.lock().unwrap().take());
                let fresh = s
                    .register_owner(
                        HostId::new("cabinet").unwrap(),
                        ProviderId::new("fs").unwrap(),
                        Arc::new(SimpleOwner {
                            bytes: sample_wav(0.4),
                        }),
                    )
                    .unwrap();
                *swap_slot.lock().unwrap() = Some(fresh);
            }))),
            reply: Mutex::new(reply_fn),
            bytes: sample_wav(0.3),
            relink_rev: Mutex::new(1),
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
                Description::wav("clip.wav"),
                None,
            )
            .unwrap();
        *owner.item_id.lock().unwrap() = Some(item.id.clone());
        *lease_slot.lock().unwrap() = Some(lease);

        assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));
        // Item stays Active under the newly registered owner.
        assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Active);
        assert!(shelf.resolve(&item.id).is_ok());
    }
}

#[test]
fn resolve_guards_against_concurrent_ttl_expiry() {
    for reply_fn in [reply_ready, reply_revoked] {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let now = clock.clone();
        let shelf = Shelf::with_clock(Arc::new(move || *now.lock().unwrap()));
        let advance = clock.clone();
        let owner = Arc::new(ReentrantOwner {
            shelf: shelf.clone(),
            item_id: Mutex::new(None),
            hook: Mutex::new(Some(Box::new(move |_, _| {
                *advance.lock().unwrap() += Duration::from_secs(60);
            }))),
            reply: Mutex::new(reply_fn),
            bytes: sample_wav(0.3),
            relink_rev: Mutex::new(1),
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
                Description::wav("clip.wav"),
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        *owner.item_id.lock().unwrap() = Some(item.id.clone());

        assert_eq!(shelf.resolve(&item.id).err(), Some(Error::Stale));
        assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Expired);
    }
}

#[test]
fn export_allowlists_actual_standard_types_and_guards_changed_identity() {
    let mut exports = ExportRegistry::standard();
    for disallowed in [
        "application/octet-stream",
        "application/x-sh",
        "application/vnd.custom",
        "application/x-moonframe",
        "text/x-path",
        "text/uri-list",
        "Audio/WAV",
    ] {
        assert_eq!(
            exports.register(Arc::new(DummyAdapter {
                kind: Kind::audio(),
                source: "audio/wav",
                target: disallowed,
            })),
            Err(Error::Invalid),
            "expected {disallowed} to be rejected by standard export allowlist"
        );
    }

    // Mismatched source.describe() fails closed even when ResolvedObject.description lies.
    let wav_obj = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let spoofed = ResolvedObject {
        object: wav_obj.clone(),
        description: Description::wav("lie.wav"),
        source: Arc::new(
            BytesSource::new(
                Description::new("actually-text", vec!["text/plain".into()]),
                sample_wav(0.2),
            )
            .unwrap(),
        ),
    };
    assert_eq!(
        exports.export_for_foreign(&spoofed, "audio/wav", MAX_BYTES),
        Err(Error::Unsupported)
    );

    // Mid-export mutation on source representation fails closed with Stale.
    struct FlakySource {
        calls: Mutex<usize>,
        bytes: Vec<u8>,
    }
    impl ObjectSource for FlakySource {
        fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
            let mut n = self.calls.lock().unwrap();
            *n += 1;
            if *n == 1 {
                Ok(Description::wav("clip.wav"))
            } else {
                Ok(Description::new("changed", vec!["text/plain".into()]))
            }
        }

        fn open(&self, _: ReadOnce) -> Result<BoundedReader, Error> {
            BoundedReader::new(self.bytes.clone())
        }
    }
    let flaky = ResolvedObject {
        object: wav_obj,
        description: Description::wav("clip.wav"),
        source: Arc::new(FlakySource {
            calls: Mutex::new(0),
            bytes: sample_wav(0.2),
        }),
    };
    assert_eq!(
        exports.export_for_foreign(&flaky, "audio/wav", MAX_BYTES),
        Err(Error::Stale)
    );

    // Reentrant mutation during export_from_shelf (revoke, relink, TTL expiry, offline)
    // must fail closed and never hand bytes to a foreign consumer.
    struct HookedSource {
        bytes: Vec<u8>,
        on_open: Mutex<Option<Box<dyn FnOnce() + Send + Sync>>>,
    }
    impl ObjectSource for HookedSource {
        fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
            Ok(Description::wav("clip.wav"))
        }

        fn open(&self, _: ReadOnce) -> Result<BoundedReader, Error> {
            if let Some(cb) = self.on_open.lock().unwrap().take() {
                cb();
            }
            BoundedReader::new(self.bytes.clone())
        }
    }

    struct ExportOwner {
        source: Mutex<Option<Arc<dyn ObjectSource>>>,
        bytes: Vec<u8>,
    }
    impl ShelfOwner for ExportOwner {
        fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
            let source = self.source.lock().unwrap().take().unwrap_or_else(|| {
                Arc::new(BytesSource::wav("clip.wav", self.bytes.clone()).unwrap())
            });
            Ok(Resolution::Ready(ResolvedObject {
                object: staged.clone(),
                description: Description::wav("clip.wav"),
                source,
            }))
        }

        fn relink(
            &self,
            staged: &ObjectRef,
            _: Option<&ObjectRef>,
        ) -> Result<ResolvedObject, Error> {
            let mut next = staged.clone();
            next.revision = Revision::new("2")?;
            Ok(ResolvedObject {
                object: next,
                description: Description::wav("clip.wav"),
                source: Arc::new(BytesSource::wav("clip.wav", self.bytes.clone())?),
            })
        }
    }

    let cases: [(&str, Error); 4] = [
        ("revoke", Error::Denied),
        ("relink", Error::Stale),
        ("expire", Error::Stale),
        ("offline", Error::Unavailable),
    ];
    for (case, expected) in cases {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let now = clock.clone();
        let shelf = Shelf::with_clock(Arc::new(move || *now.lock().unwrap()));
        let owner = Arc::new(ExportOwner {
            source: Mutex::new(None),
            bytes: sample_wav(0.25),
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
                Description::wav("clip.wav"),
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        let lease_slot: Arc<Mutex<Option<OwnerLease>>> = Arc::new(Mutex::new(Some(lease)));
        let shelf_cb = shelf.clone();
        let id_cb = item.id.clone();
        let clock_cb = clock.clone();
        let lease_cb = lease_slot.clone();
        let on_open: Box<dyn FnOnce() + Send + Sync> = Box::new(move || match case {
            "revoke" => {
                shelf_cb.revoke(&id_cb).unwrap();
            },
            "relink" => {
                shelf_cb
                    .relink(&id_cb, None, Some(Duration::from_secs(60)))
                    .unwrap();
            },
            "expire" => {
                *clock_cb.lock().unwrap() += Duration::from_secs(60);
            },
            "offline" => {
                drop(lease_cb.lock().unwrap().take());
            },
            _ => unreachable!(),
        });
        *owner.source.lock().unwrap() = Some(Arc::new(HookedSource {
            bytes: sample_wav(0.25),
            on_open: Mutex::new(Some(on_open)),
        }));
        assert_eq!(
            exports.export_from_shelf(&shelf, &item.id, "audio/wav", MAX_BYTES),
            Err(expected),
            "case {case} must fail closed"
        );
    }
}

#[test]
fn revoking_shelf_item_blocks_held_admitted_input_and_open_reader() {
    use {
        moonframe_desktop::{
            AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy,
            CommandHandler, CommandId, CommandSpec, DesktopClient, Invocation, Registry, Reporter,
            RequestId,
        },
        std::{
            collections::BTreeMap,
            io::{ErrorKind, Read},
        },
    };

    #[derive(Default)]
    struct HoldReceiver(Mutex<Vec<(AdmittedInput, Reporter)>>);
    impl CommandHandler for HoldReceiver {
        fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            self.0.lock().unwrap().push((input, reporter));
            Ok(())
        }
    }

    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let receiver = Arc::new(HoldReceiver::default());
    let play_cmd = CommandId::new("audio.play-object").unwrap();
    let mut handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
    handlers.insert(play_cmd.clone(), receiver.clone());
    let lease_app = directory
        .register(
            "player-hold",
            AppIdentity::TrustedChild,
            AppDescriptor {
                app: AppId::new("player.hold").unwrap(),
                title: "Hold Player".into(),
                commands: vec![CommandSpec::play_wav()],
            },
            handlers,
        )
        .unwrap();
    let target = lease_app.targets().get(&play_cmd).unwrap().clone();

    let shelf = Shelf::new();
    let owner_lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            Arc::new(SimpleOwner {
                bytes: sample_wav(0.25),
            }),
        )
        .unwrap();
    let client = registry.client();

    // Case A: shelf item revoked while receiver still holds unopened AdmittedInput.
    let item_a = owner_lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "1").unwrap(),
            Description::wav("a.wav"),
            None,
        )
        .unwrap();
    let resolved_a = shelf.resolve(&item_a.id).unwrap();
    let _grant_a = directory
        .offer_to(
            &client,
            &target,
            resolved_a.object.clone(),
            resolved_a.source,
        )
        .unwrap();
    client
        .invoke(Invocation {
            request: RequestId::random(),
            target: target.clone(),
            object: Some(resolved_a.object),
        })
        .unwrap();
    let (input_a, _rep_a) = receiver.0.lock().unwrap().pop().unwrap();
    owner_lease.revoke(&item_a.id).unwrap();
    assert_eq!(input_a.open().err(), Some(Error::Denied));

    // Case B: shelf item revoked mid-read on an already-open BoundedReader.
    let item_b = owner_lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "2").unwrap(),
            Description::wav("b.wav"),
            None,
        )
        .unwrap();
    let resolved_b = shelf.resolve(&item_b.id).unwrap();
    let _grant_b = directory
        .offer_to(
            &client,
            &target,
            resolved_b.object.clone(),
            resolved_b.source,
        )
        .unwrap();
    client
        .invoke(Invocation {
            request: RequestId::random(),
            target,
            object: Some(resolved_b.object),
        })
        .unwrap();
    let (input_b, _rep_b) = receiver.0.lock().unwrap().pop().unwrap();
    let mut reader = input_b.open().unwrap();
    let mut one = [0u8; 1];
    assert_eq!(reader.read(&mut one).unwrap(), 1);
    shelf.revoke(&item_b.id).unwrap();
    assert_eq!(
        reader.read(&mut one).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );

    // Case C: open reader stops immediately when the item's TTL expires mid-read.
    let clock = Arc::new(Mutex::new(Instant::now()));
    let now = clock.clone();
    let exp_shelf = Shelf::with_clock(Arc::new(move || *now.lock().unwrap()));
    let exp_lease = exp_shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            Arc::new(SimpleOwner {
                bytes: sample_wav(0.25),
            }),
        )
        .unwrap();
    let exp_item = exp_lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "3").unwrap(),
            Description::wav("ttl.wav"),
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    let resolved_c = exp_shelf.resolve(&exp_item.id).unwrap();
    let _grant_c = directory
        .offer_to(
            &client,
            &lease_app.targets().get(&play_cmd).unwrap().clone(),
            resolved_c.object.clone(),
            resolved_c.source,
        )
        .unwrap();
    client
        .invoke(Invocation {
            request: RequestId::random(),
            target: lease_app.targets().get(&play_cmd).unwrap().clone(),
            object: Some(resolved_c.object),
        })
        .unwrap();
    let (input_c, _rep_c) = receiver.0.lock().unwrap().pop().unwrap();
    let mut reader_c = input_c.open().unwrap();
    assert_eq!(reader_c.read(&mut one).unwrap(), 1);
    *clock.lock().unwrap() += Duration::from_secs(31);
    assert_eq!(
        reader_c.read(&mut one).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        exp_shelf.get(&exp_item.id).unwrap().state,
        ShelfState::Expired
    );

    // Case D: open reader stops immediately when OwnerLease drops (offline) mid-read,
    // and stays blocked even if a new owner re-registers.
    let off_item = exp_lease
        .stage(
            ObjectRef::wav("cabinet", "fs", "4").unwrap(),
            Description::wav("offline.wav"),
            None,
        )
        .unwrap();
    let resolved_d = exp_shelf.resolve(&off_item.id).unwrap();
    let target_d = lease_app.targets().get(&play_cmd).unwrap().clone();
    let _grant_d = directory
        .offer_to(
            &client,
            &target_d,
            resolved_d.object.clone(),
            resolved_d.source,
        )
        .unwrap();
    client
        .invoke(Invocation {
            request: RequestId::random(),
            target: target_d,
            object: Some(resolved_d.object),
        })
        .unwrap();
    let (input_d, _rep_d) = receiver.0.lock().unwrap().pop().unwrap();
    let mut reader_d = input_d.open().unwrap();
    assert_eq!(reader_d.read(&mut one).unwrap(), 1);
    drop(exp_lease);
    assert_eq!(
        reader_d.read(&mut one).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    let _rereg = exp_shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            Arc::new(SimpleOwner {
                bytes: sample_wav(0.25),
            }),
        )
        .unwrap();
    assert_eq!(
        reader_d.read(&mut one).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[test]
fn sanitize_name_preserves_extension_for_long_ascii_and_utf8_names() {
    use moonframe_desktop::sanitize_name;

    // Short multibyte names whose byte length minus suffix lands inside a UTF-8 char.
    assert_eq!(sanitize_name("éabc", "audio", Some("wav")), "éabc.wav");
    assert_eq!(sanitize_name("éeee.wav", "audio", Some("wav")), "éeee.wav");
    assert_eq!(sanitize_name("🎵a.wav", "audio", Some("wav")), "🎵a.wav");
    assert_eq!(
        sanitize_name("日本語.WAV", "audio", Some("wav")),
        "日本語.wav"
    );
    assert_eq!(sanitize_name("aé", "audio", Some("wav")), "aé.wav");

    let long_wav = format!("{}.wav", "a".repeat(94));
    let sanitized = sanitize_name(&long_wav, "audio", Some("wav"));
    assert_eq!(sanitized.len(), 96);
    assert!(sanitized.ends_with(".wav"), "got {sanitized}");

    let long_upper = format!("{}.WAV", "b".repeat(120));
    let sanitized_upper = sanitize_name(&long_upper, "audio", Some("wav"));
    assert_eq!(sanitized_upper.len(), 96);
    assert!(sanitized_upper.ends_with(".wav"), "got {sanitized_upper}");

    let long_utf8 = format!("{}.wav", "é".repeat(60));
    let sanitized_utf8 = sanitize_name(&long_utf8, "audio", Some("wav"));
    assert!(sanitized_utf8.len() <= 96);
    assert!(sanitized_utf8.ends_with(".wav"), "got {sanitized_utf8}");

    assert_eq!(sanitize_name("foo..wav", "audio", Some("wav")), "foo.wav");
}
