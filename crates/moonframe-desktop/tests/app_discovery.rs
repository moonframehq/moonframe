//! Acceptance tests for application registration, authenticated peer identity,
//! policy enforcement, atomic reload rollback, explicit choice and shortcuts.
#![allow(clippy::unwrap_used)]

use {
    moonframe_audio::{BitDepth, encode_wav},
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy, BytesSource,
        Choice, CommandHandler, CommandId, CommandSpec, DesktopClient, Effect, Error, InputSpec,
        Invocation, Kind, ObjectRef, Registry, Reporter, RequestId, Scope, Shortcut, State,
    },
    std::{
        collections::BTreeMap,
        io::Read,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

const GOOD_DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER_DIGEST: &str =
    "sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn sample_wav(sample: f32) -> Vec<u8> {
    encode_wav(&[vec![sample; 512]], 48_000, BitDepth::Float32).unwrap()
}

#[derive(Default)]
struct CountingHandler {
    calls: AtomicUsize,
    received: Mutex<Vec<Vec<u8>>>,
}

impl CommandHandler for CountingHandler {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.received.lock().unwrap().push(bytes);
        assert!(reporter.running());
        assert!(reporter.complete());
        Ok(())
    }
}

fn play_handlers(handler: Arc<dyn CommandHandler>) -> BTreeMap<CommandId, Arc<dyn CommandHandler>> {
    let mut map = BTreeMap::new();
    map.insert(CommandId::new("audio.play-object").unwrap(), handler);
    map
}

fn player_descriptor(app: &str, title: &str) -> AppDescriptor {
    AppDescriptor {
        app: AppId::new(app).unwrap(),
        title: title.into(),
        commands: vec![CommandSpec::play_wav()],
    }
}

#[test]
fn app_policy_admits_authenticated_identities_and_rejects_untrusted_or_malformed() {
    let registry = Registry::new();
    let policy = AppPolicy::default()
        .allow_package("app.moonframe.player", GOOD_DIGEST)
        .unwrap()
        .allow_command(CommandId::new("audio.play-object").unwrap())
        .allow_representation("audio/wav")
        .unwrap();
    let directory = AppDirectory::new(registry, policy);
    let handler: Arc<dyn CommandHandler> = Arc::new(CountingHandler::default());

    assert_eq!(
        directory
            .register(
                "child-1",
                AppIdentity::TrustedChild,
                player_descriptor("player.child", "Child"),
                play_handlers(handler.clone()),
            )
            .err(),
        Some(Error::Denied)
    );
    assert_eq!(
        directory
            .register(
                "pkg-bad-digest",
                AppIdentity::AuthenticatedPackage {
                    package: "app.moonframe.player".into(),
                    digest: OTHER_DIGEST.into(),
                },
                player_descriptor("player.a", "Player A"),
                play_handlers(handler.clone()),
            )
            .err(),
        Some(Error::Denied)
    );
    assert_eq!(
        directory
            .register(
                "pkg-path",
                AppIdentity::AuthenticatedPackage {
                    package: "/tmp/player.sock".into(),
                    digest: GOOD_DIGEST.into(),
                },
                player_descriptor("player.a", "Player A"),
                play_handlers(handler.clone()),
            )
            .err(),
        Some(Error::Invalid)
    );
    assert_eq!(
        directory
            .register(
                "pkg-dup",
                AppIdentity::AuthenticatedPackage {
                    package: "app.moonframe.player".into(),
                    digest: GOOD_DIGEST.into(),
                },
                AppDescriptor {
                    app: AppId::new("player.dup").unwrap(),
                    title: "Dup".into(),
                    commands: vec![CommandSpec::play_wav(), CommandSpec::play_wav()],
                },
                play_handlers(handler.clone()),
            )
            .err(),
        Some(Error::Conflict)
    );

    let mut other_cmd = CommandSpec::play_wav();
    other_cmd.id = CommandId::new("audio.other").unwrap();
    let mut other_handlers = BTreeMap::new();
    other_handlers.insert(other_cmd.id.clone(), handler.clone());
    assert_eq!(
        directory
            .register(
                "pkg-other",
                AppIdentity::AuthenticatedPackage {
                    package: "app.moonframe.player".into(),
                    digest: GOOD_DIGEST.into(),
                },
                AppDescriptor {
                    app: AppId::new("player.other").unwrap(),
                    title: "Other".into(),
                    commands: vec![other_cmd],
                },
                other_handlers,
            )
            .err(),
        Some(Error::Denied)
    );

    let lease = directory
        .register(
            "pkg-ok",
            AppIdentity::AuthenticatedPackage {
                package: "app.moonframe.player".into(),
                digest: GOOD_DIGEST.into(),
            },
            player_descriptor("player.ok", "Verified Player"),
            play_handlers(handler.clone()),
        )
        .unwrap();
    assert_eq!(lease.app().as_str(), "player.ok");
    assert_eq!(
        directory
            .register(
                "pkg-ok",
                AppIdentity::AuthenticatedPackage {
                    package: "app.moonframe.player".into(),
                    digest: GOOD_DIGEST.into(),
                },
                player_descriptor("player.ok", "Verified Player"),
                play_handlers(handler),
            )
            .err(),
        Some(Error::Conflict)
    );
}

#[test]
fn atomic_reload_swaps_generation_and_preserves_previous_on_error() {
    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let first = Arc::new(CountingHandler::default());
    let second = Arc::new(CountingHandler::default());
    let play_cmd = CommandId::new("audio.play-object").unwrap();

    let mut lease = directory
        .register(
            "player-1",
            AppIdentity::TrustedChild,
            player_descriptor("player.studio", "Studio Player"),
            play_handlers(first.clone()),
        )
        .unwrap();
    let old_target = lease.targets().get(&play_cmd).unwrap().clone();

    assert_eq!(
        lease.reload(
            AppDescriptor {
                app: AppId::new("player.studio").unwrap(),
                title: "Broken".into(),
                commands: vec![],
            },
            BTreeMap::new(),
        ),
        Err(Error::Invalid)
    );
    assert_eq!(
        lease.reload(
            player_descriptor("player.other", "Other"),
            play_handlers(second.clone()),
        ),
        Err(Error::Invalid)
    );
    let bad_spec = CommandSpec {
        id: play_cmd.clone(),
        scope: Scope::App,
        title_key: "player.play".into(),
        input: InputSpec::One {
            kind: Kind::text(),
            representation: "text/plain".into(),
        },
        effect: Effect::Preview,
    };
    assert_eq!(
        lease.reload(
            AppDescriptor {
                app: AppId::new("player.studio").unwrap(),
                title: "Bad Rep".into(),
                commands: vec![bad_spec],
            },
            play_handlers(second.clone()),
        ),
        Err(Error::Unsupported)
    );
    assert_eq!(lease.targets().get(&play_cmd), Some(&old_target));

    let client = registry.client();
    let obj = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let src = Arc::new(BytesSource::wav("a.wav", sample_wav(0.1)).unwrap());
    let _grant = directory
        .offer_to(&client, &old_target, obj.clone(), src)
        .unwrap();
    let op = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: old_target.clone(),
            object: Some(obj),
        })
        .unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Completed);
    assert_eq!(first.calls.load(Ordering::Relaxed), 1);

    lease
        .reload(
            player_descriptor("player.studio", "Studio Player v2"),
            play_handlers(second.clone()),
        )
        .unwrap();
    let new_target = lease.targets().get(&play_cmd).unwrap().clone();
    assert_ne!(new_target.generation, old_target.generation);

    let obj2 = ObjectRef::wav("cabinet", "fs", "2").unwrap();
    let src2 = Arc::new(BytesSource::wav("b.wav", sample_wav(0.2)).unwrap());
    assert_eq!(
        directory
            .offer_to(&client, &old_target, obj2.clone(), src2.clone())
            .err(),
        Some(Error::Stale)
    );
    let _grant2 = directory
        .offer_to(&client, &new_target, obj2.clone(), src2)
        .unwrap();
    let op2 = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: new_target,
            object: Some(obj2),
        })
        .unwrap();
    assert_eq!(client.status(op2).unwrap().state, State::Completed);
    assert_eq!(second.calls.load(Ordering::Relaxed), 1);

    drop(lease);
    assert_eq!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::None)
    );
}

#[test]
fn two_eligible_players_require_explicit_choice_and_isolate_grants() {
    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let play_cmd = CommandId::new("audio.play-object").unwrap();

    assert_eq!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::None)
    );

    let sink_b = Arc::new(CountingHandler::default());
    let lease_b = directory
        .register(
            "inst-b",
            AppIdentity::TrustedChild,
            player_descriptor("player.beta", "Player"),
            play_handlers(sink_b.clone()),
        )
        .unwrap();
    assert!(matches!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::Single(ref c)) if c.app.as_str() == "player.beta"
    ));

    let sink_a = Arc::new(CountingHandler::default());
    let lease_a = directory
        .register(
            "inst-a",
            AppIdentity::TrustedChild,
            player_descriptor("player.alpha", "Player"),
            play_handlers(sink_a.clone()),
        )
        .unwrap();
    let Choice::Ambiguous(candidates) = directory
        .choose(&Kind::audio(), "audio/wav", &play_cmd)
        .unwrap()
    else {
        panic!("expected Choice::Ambiguous with two eligible players");
    };
    let ids: Vec<&str> = candidates.iter().map(|c| c.app.as_str()).collect();
    assert_eq!(ids, ["player.alpha", "player.beta"]);

    let client = registry.client();
    let foreign = registry.client();
    let obj = ObjectRef::wav("cabinet", "fs", "10").unwrap();
    let src = Arc::new(BytesSource::wav("Track.wav", sample_wav(0.3)).unwrap());
    let _grant = directory
        .offer_to(&client, &candidates[1].offer.target, obj.clone(), src)
        .unwrap();

    let offers = client.discover(&obj).unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].target, candidates[1].offer.target);
    assert!(foreign.discover(&obj).unwrap().is_empty());
    assert_eq!(
        client.invoke(Invocation {
            request: RequestId::random(),
            target: candidates[0].offer.target.clone(),
            object: Some(obj.clone()),
        }),
        Err(Error::Denied)
    );
    assert_eq!(
        foreign.invoke(Invocation {
            request: RequestId::random(),
            target: candidates[1].offer.target.clone(),
            object: Some(obj.clone()),
        }),
        Err(Error::Denied)
    );
    let op = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: candidates[1].offer.target.clone(),
            object: Some(obj),
        })
        .unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Completed);
    assert_eq!(sink_b.calls.load(Ordering::Relaxed), 1);
    assert_eq!(sink_a.calls.load(Ordering::Relaxed), 0);

    directory
        .set_preference(
            Kind::audio(),
            "audio/wav",
            play_cmd.clone(),
            AppId::new("player.alpha").unwrap(),
        )
        .unwrap();
    let Choice::Preferred {
        chosen,
        alternatives,
    } = directory
        .choose(&Kind::audio(), "audio/wav", &play_cmd)
        .unwrap()
    else {
        panic!("expected Choice::Preferred");
    };
    assert_eq!(chosen.app.as_str(), "player.alpha");
    assert_eq!(alternatives.len(), 1);

    lease_a.set_enabled(&play_cmd, false).unwrap();
    let shortcut = Shortcut {
        app: AppId::new("player.alpha").unwrap(),
        command: play_cmd.clone(),
        document: None,
    };
    assert_eq!(directory.resolve_shortcut(&shortcut), Err(Error::Disabled));
    assert!(matches!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::Single(ref c)) if c.app.as_str() == "player.beta"
    ));

    lease_a.set_enabled(&play_cmd, true).unwrap();
    assert_eq!(
        directory.resolve_shortcut(&shortcut).unwrap().instance,
        *lease_a.instance()
    );
    assert!(directory.clear_preference(&Kind::audio(), "audio/wav", &play_cmd));
    assert!(matches!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::Ambiguous(ref c)) if c.len() == 2
    ));

    drop(lease_a);
    assert_eq!(
        directory.resolve_shortcut(&shortcut),
        Err(Error::Unavailable)
    );
    drop(lease_b);
}

#[test]
fn choose_any_searches_all_representations_without_duplicates() {
    let registry = Registry::new();
    let directory = AppDirectory::new(registry, AppPolicy::trusted_children());
    let play_cmd = CommandId::new("audio.play-object").unwrap();
    let handler: Arc<dyn CommandHandler> = Arc::new(CountingHandler::default());
    let _lease = directory
        .register(
            "inst-wav",
            AppIdentity::TrustedChild,
            player_descriptor("player.wav", "WAV Player"),
            play_handlers(handler),
        )
        .unwrap();

    // Non-first representation matches cleanly.
    let reps = vec!["audio/flac".into(), "audio/wav".into(), "audio/wav".into()];
    let choice = directory
        .choose_any(&Kind::audio(), &reps, &play_cmd)
        .unwrap();
    assert!(matches!(choice, Choice::Single(ref c) if c.app.as_str() == "player.wav"));

    // Only unsupported format returns None.
    assert_eq!(
        directory.choose_any(&Kind::audio(), &["audio/flac".into()], &play_cmd),
        Ok(Choice::None)
    );
}

#[test]
fn reload_succeeds_during_overlapping_offer_to_describe_and_preserves_on_error() {
    use {
        moonframe_desktop::{BoundedReader, DescribePermit, Description, ObjectSource, ReadOnce},
        std::{sync::Barrier, thread},
    };

    struct BlockingSource {
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
        bytes: Vec<u8>,
    }

    impl ObjectSource for BlockingSource {
        fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
            self.entered.wait();
            self.release.wait();
            Ok(Description::wav("blocked.wav"))
        }

        fn open(&self, _: ReadOnce) -> Result<BoundedReader, Error> {
            BoundedReader::new(self.bytes.clone())
        }
    }

    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let play_cmd = CommandId::new("audio.play-object").unwrap();
    let first = Arc::new(CountingHandler::default());
    let second = Arc::new(CountingHandler::default());

    let mut lease = directory
        .register(
            "player-race",
            AppIdentity::TrustedChild,
            player_descriptor("player.race", "Race Player"),
            play_handlers(first),
        )
        .unwrap();
    let old_target = lease.targets().get(&play_cmd).unwrap().clone();

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let source = Arc::new(BlockingSource {
        entered: entered.clone(),
        release: release.clone(),
        bytes: sample_wav(0.25),
    });

    let dir_bg = directory.clone();
    let client_bg = registry.client();
    let target_bg = old_target.clone();
    let bg = thread::spawn(move || {
        let obj = ObjectRef::wav("cabinet", "fs", "1").unwrap();
        dir_bg.offer_to(&client_bg, &target_bg, obj, source)
    });

    // Wait until offer_to is paused inside source.describe while holding Arc<Registration>.
    entered.wait();

    // Reload MUST succeed atomically without Conflict and install a fresh generation.
    lease
        .reload(
            player_descriptor("player.race", "Race Player v2"),
            play_handlers(second.clone()),
        )
        .unwrap();
    let new_target = lease.targets().get(&play_cmd).unwrap().clone();
    assert_ne!(new_target.generation, old_target.generation);

    // Let the overlapping offer_to finish describe; it must fail Stale, never minting a grant.
    release.wait();
    assert_eq!(bg.join().unwrap().err(), Some(Error::Stale));

    // The reloaded player works normally.
    let client = registry.client();
    let obj = ObjectRef::wav("cabinet", "fs", "2").unwrap();
    let _grant = directory
        .offer_to(
            &client,
            &new_target,
            obj.clone(),
            Arc::new(BytesSource::wav("ok.wav", sample_wav(0.5)).unwrap()),
        )
        .unwrap();
    let op = client
        .invoke(Invocation {
            request: RequestId::random(),
            target: new_target.clone(),
            object: Some(obj),
        })
        .unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Completed);
    assert_eq!(second.calls.load(Ordering::Relaxed), 1);

    // If registry installation fails (external conflict on a newly added command),
    // the existing working app record remains intact and usable.
    let extra_cmd = CommandId::new("audio.extra").unwrap();
    let mut extra_spec = CommandSpec::play_wav();
    extra_spec.id = extra_cmd.clone();
    let _external = registry
        .register(
            "player-race",
            extra_spec.clone(),
            Arc::new(CountingHandler::default()),
        )
        .unwrap();
    let mut conflict_handlers = play_handlers(second.clone());
    conflict_handlers.insert(extra_cmd, second.clone());
    assert_eq!(
        lease.reload(
            AppDescriptor {
                app: AppId::new("player.race").unwrap(),
                title: "Conflicting".into(),
                commands: vec![CommandSpec::play_wav(), extra_spec],
            },
            conflict_handlers,
        ),
        Err(Error::Conflict)
    );
    // Original player-race registration is still alive and discoverable.
    assert!(matches!(
        directory.choose(&Kind::audio(), "audio/wav", &play_cmd),
        Ok(Choice::Single(ref c)) if c.offer.target == new_target
    ));
}
