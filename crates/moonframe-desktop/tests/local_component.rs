#![allow(clippy::unwrap_used)]
use moonframe_desktop::{
    ComponentId, ComponentSpec, Error, LocalCommand, LocalComponent, LocalValue, MountBinding,
    StateSchema, TransportCommand,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Reset,
    Zoom,
}
enum Magnifier {
    // keep-sorted start
    Reset,
    Zoom(u8),
    // keep-sorted end
}
impl LocalCommand for Magnifier {
    type Kind = Kind;

    fn kind(&self) -> Kind {
        match self {
            Self::Reset => Kind::Reset,
            Self::Zoom(_) => Kind::Zoom,
        }
    }
}

fn spec() -> ComponentSpec<Kind> {
    ComponentSpec {
        id: ComponentId::new("canvas.zoom").unwrap(),
        version: 1,
        title_key: "canvas.zoom".into(),
        size: ComponentSpec::player_transport().size,
        state_schema: StateSchema {
            name: "zoom".into(),
            version: 1,
            fields: vec!["percent".into()],
        },
        commands: vec![Kind::Zoom],
    }
}

#[test]
fn zoom_is_owner_checked_and_consumes_the_rendered_revision() {
    let mut c = LocalComponent::<Magnifier>::new(spec(), vec![LocalValue::Unsigned(100)]).unwrap();
    let id = c
        .mount(MountBinding::controlled("canvas", [Kind::Zoom, Kind::Reset]).unwrap())
        .unwrap();
    let reader = c
        .mount(MountBinding::controlled("viewer", []).unwrap())
        .unwrap();
    let seq = c.take_update(&id).unwrap().unwrap().seq;
    c.take_update(&reader).unwrap().unwrap();
    for (mount, sender, version, cmd, error) in [
        (&reader, "viewer", 1, Magnifier::Zoom(90), Error::Denied),
        (&id, "canvas", 1, Magnifier::Reset, Error::Denied),
        (&id, "other", 1, Magnifier::Zoom(75), Error::Denied),
        (&id, "canvas", 2, Magnifier::Zoom(80), Error::Unsupported),
    ] {
        assert_eq!(
            c.dispatch(mount, sender, version, seq, cmd, |_| unreachable!()),
            Err::<(), _>(error)
        );
    }
    let scale = c
        .dispatch(
            &id,
            "canvas",
            1,
            seq,
            Magnifier::Zoom(125),
            |cmd| match cmd {
                Magnifier::Zoom(n) => Ok(u64::from(n)),
                Magnifier::Reset => unreachable!(),
            },
        )
        .unwrap();
    assert_eq!(
        c.dispatch(
            &id,
            "canvas",
            1,
            seq,
            Magnifier::Zoom(75),
            |_| unreachable!()
        ),
        Err::<(), _>(Error::Stale)
    );
    c.publish(vec![LocalValue::Unsigned(scale)]).unwrap();
    assert_eq!(c.take_update(&reader).unwrap().unwrap().values, &[
        LocalValue::Unsigned(125)
    ]);
    assert!(c.revoke(&id));
    assert_eq!(c.take_update(&id), Err(Error::Stale));
    assert_eq!(
        c.dispatch(
            &id,
            "canvas",
            1,
            seq,
            Magnifier::Zoom(80),
            |_| unreachable!()
        ),
        Err::<(), _>(Error::Stale)
    );
}

#[test]
fn shape_visibility_versions_and_capacity() {
    let new = |s, v| LocalComponent::<Magnifier>::new(s, v);
    let mut bad = spec();
    bad.version = 2;
    assert!(matches!(new(bad, vec![]), Err(Error::Unsupported)));
    let mut bad = spec();
    bad.state_schema.version = 2;
    assert!(matches!(new(bad, vec![]), Err(Error::Unsupported)));
    assert!(new(spec(), vec![LocalValue::Text("a".repeat(129))]).is_err());
    assert!(new(spec(), vec![]).is_err());
    let mut c = new(spec(), vec![LocalValue::Unsigned(100)]).unwrap();
    let binding = MountBinding::controlled("canvas", [Kind::Zoom]).unwrap();
    assert_eq!(
        c.mount(binding.clone().with_versions(2..=3)),
        Err(Error::Unsupported)
    );
    let id = c.mount(binding.clone().with_visible(false)).unwrap();
    assert_eq!(
        c.publish(vec![LocalValue::Bool(false)]),
        Err(Error::Invalid)
    );
    assert_eq!(
        c.dispatch(&id, "canvas", 1, 1, Magnifier::Zoom(80), |_| unreachable!()),
        Err::<(), _>(Error::Denied)
    );
    for n in 1..=10 {
        c.publish(vec![LocalValue::Unsigned(n)]).unwrap();
        assert_eq!(c.take_update(&id), Ok(None));
    }
    c.set_visible(&id, true).unwrap();
    assert_eq!(c.take_update(&id).unwrap().unwrap().values, &[
        LocalValue::Unsigned(10)
    ]);
    assert!(!c.publish(vec![LocalValue::Unsigned(10)]).unwrap());
    assert_eq!(c.take_update(&id), Ok(None));
    for _ in 1..64 {
        c.mount(binding.clone()).unwrap();
    }
    assert_eq!(c.mount(binding.clone()), Err(Error::Busy));
    c.revoke(&id);
    assert_ne!(c.mount(binding).unwrap(), id);
}

#[test]
fn every_field_keeps_its_initial_type_and_failed_publish_is_atomic() {
    use LocalValue::{Bool, Text, Unsigned};
    let mut descriptor = spec();
    descriptor.state_schema.fields = vec!["label".into(), "pinned".into(), "percent".into()];
    let values = vec![Text("Canvas".into()), Bool(true), Unsigned(100)];
    let mut c = LocalComponent::<Magnifier>::new(descriptor, values.clone()).unwrap();
    let binding = MountBinding::controlled("canvas", [Kind::Zoom]).unwrap();
    let first = c.mount(binding.clone()).unwrap();
    let seq = c.take_update(&first).unwrap().unwrap().seq;
    for (index, original) in values.iter().enumerate() {
        for wrong_type in &values {
            if wrong_type == original {
                continue;
            }
            let mut candidate = vec![Text("Artwork".into()), Bool(false), Unsigned(125)];
            candidate[index] = wrong_type.clone();
            assert_eq!(c.publish(candidate), Err(Error::Invalid));
            assert_eq!(c.take_update(&first), Ok(None));
        }
    }
    let late = c.mount(binding).unwrap();
    let snapshot = c.take_update(&late).unwrap().unwrap();
    assert_eq!(snapshot.seq, seq);
    assert_eq!(snapshot.values, values);
    let changed = vec![Text("Artwork".into()), Bool(false), Unsigned(125)];
    assert!(c.publish(changed.clone()).unwrap());
    let update = c.take_update(&first).unwrap().unwrap();
    assert_eq!(update.seq, seq + 1);
    assert_eq!(update.values, changed);
}

#[test]
fn callback_failure_consumes_the_revision_for_every_view() {
    let mut c = LocalComponent::<Magnifier>::new(spec(), vec![LocalValue::Unsigned(100)]).unwrap();
    let binding = MountBinding::controlled("canvas", [Kind::Zoom]).unwrap();
    let a = c.mount(binding.clone()).unwrap();
    let b = c.mount(binding).unwrap();
    let seq = c.take_update(&a).unwrap().unwrap().seq;
    assert_eq!(c.take_update(&b).unwrap().unwrap().seq, seq);
    let mut calls = 0;
    let mut apply = |_: Magnifier| {
        calls += 1;
        Err::<(), _>(Error::Unavailable)
    };
    assert_eq!(
        c.dispatch(&a, "canvas", 1, seq, Magnifier::Zoom(125), &mut apply),
        Err(Error::Unavailable)
    );
    let next = c.take_update(&a).unwrap().unwrap().seq;
    assert!(next > seq);
    // The same action, a stale sibling and a guessed undelivered revision.
    for (id, revision) in [(&a, seq), (&b, seq), (&b, next)] {
        assert_eq!(
            c.dispatch(id, "canvas", 1, revision, Magnifier::Zoom(125), &mut apply),
            Err(Error::Stale)
        );
    }
    assert_eq!(calls, 1);
    assert_eq!(c.take_update(&b).unwrap().unwrap().seq, next);
    assert_eq!(c.take_update(&a), Ok(None));
    assert_eq!(
        c.dispatch(&b, "canvas", 1, next, Magnifier::Zoom(150), |_| Ok(())),
        Ok(())
    );
}

#[test]
fn reveal_coalesces_missed_changes_and_rejects_old_commands() {
    let mut c = LocalComponent::<Magnifier>::new(spec(), vec![LocalValue::Unsigned(100)]).unwrap();
    let id = c
        .mount(MountBinding::controlled("canvas", [Kind::Zoom]).unwrap())
        .unwrap();
    let seq = c.take_update(&id).unwrap().unwrap().seq;
    c.set_visible(&id, false).unwrap();
    c.set_visible(&id, true).unwrap();
    assert_eq!(c.take_update(&id), Ok(None));
    c.set_visible(&id, false).unwrap();
    for n in [125, 150, 175] {
        assert!(c.publish(vec![LocalValue::Unsigned(n)]).unwrap());
        assert_eq!(c.take_update(&id), Ok(None));
    }
    c.set_visible(&id, true).unwrap();
    let latest = c.take_update(&id).unwrap().unwrap();
    assert_eq!(latest.values, &[LocalValue::Unsigned(175)]);
    let current = latest.seq;
    c.set_visible(&id, true).unwrap();
    assert_eq!(c.take_update(&id), Ok(None));
    assert_eq!(
        c.dispatch(
            &id,
            "canvas",
            1,
            seq,
            Magnifier::Zoom(200),
            |_| unreachable!()
        ),
        Err::<(), _>(Error::Stale)
    );
    assert_eq!(
        c.dispatch(&id, "canvas", 1, current, Magnifier::Zoom(200), |_| Ok(())),
        Ok(())
    );
}

#[test]
#[ignore = "release timing for coalesced local state"]
fn local_fanout() {
    use std::time::Instant;
    let values = |n| {
        vec![
            LocalValue::Text("playing".into()),
            LocalValue::Unsigned(n),
            LocalValue::Unsigned(480000),
            LocalValue::Unsigned(48000),
            LocalValue::Text("preview".into()),
            LocalValue::Unsigned(n),
        ]
    };
    let mut c =
        LocalComponent::<TransportCommand>::new(ComponentSpec::player_transport(), values(0))
            .unwrap();
    let views: Vec<_> = (0..32)
        .map(|i| {
            c.mount(
                MountBinding::read_only("viewer")
                    .unwrap()
                    .with_visible(i < 16),
            )
            .unwrap()
        })
        .collect();
    let mut samples = Vec::new();
    for n in 1..=500 {
        let start = Instant::now();
        c.publish(values(n)).unwrap();
        for (i, id) in views.iter().enumerate() {
            assert_eq!(c.take_update(id).unwrap().is_some(), i < 16);
        }
        samples.push(start.elapsed());
    }
    let first = samples[0];
    samples.sort_unstable();
    println!(
        "16 visible + 16 hidden, first {first:?}, p50 {:?}, p95 {:?}, p99 {:?}, misses {}, hidden deliveries 0",
        samples[249],
        samples[474],
        samples[494],
        samples.iter().filter(|t| t.as_micros() > 8333).count()
    );
}
