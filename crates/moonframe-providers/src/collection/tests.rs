#![allow(clippy::unwrap_used)]

use {
    super::{Collection, Edit, PAGE, Rejected},
    crate::{Event, Handle, Publish},
    moonframe_core::{Data, SharedList},
    std::{
        hint::black_box,
        path::Path,
        sync::{Arc, mpsc},
        time::Instant,
    },
};

fn items(n: usize) -> impl Iterator<Item = (String, Data)> {
    (0..n).map(|i| (i.to_string(), Data::Integer(i as i64)))
}

fn update(i: usize, value: i64) -> Edit {
    Edit::Update {
        key: i.to_string(),
        value: Data::Integer(value),
    }
}

#[test]
fn stale_batch_and_late_failure_preserve_snapshot_and_index() {
    let mut state = Collection::default();
    let old = state.reset(0, 5, items(3)).unwrap();
    let never = std::iter::from_fn(|| -> Option<Edit> { panic!("read stale input") });
    assert_eq!(
        state.apply(4, 6, never),
        Err(Rejected::Stale {
            current: 5,
            base: 4
        })
    );
    assert_eq!(
        state.apply(5, 5, []),
        Err(Rejected::NonIncreasing {
            current: 5,
            next: 5
        })
    );
    for (invalid, error) in [
        (update(0, 42), Rejected::Missing("0".into())),
        (
            Edit::Append {
                key: "2".into(),
                value: Data::Nil,
            },
            Rejected::Duplicate("2".into()),
        ),
        (
            Edit::Move {
                key: "1".into(),
                to: 2,
            },
            Rejected::OutOfBounds(2),
        ),
        (
            Edit::Insert {
                key: "0".into(),
                at: 3,
                value: Data::Nil,
            },
            Rejected::OutOfBounds(3),
        ),
    ] {
        assert_eq!(
            state.apply(5, 6, [
                update(1, 99),
                Edit::Remove { key: "0".into() },
                invalid
            ]),
            Err(error)
        );
        assert_eq!(old, state.snapshot());
    }
    assert_eq!(
        state.reset(5, 6, items(2).chain(items(1))),
        Err(Rejected::Duplicate("0".into()))
    );
    assert_eq!(old, state.snapshot());
    let changed = state.apply(5, 6, [update(0, 10), update(1, 11)]).unwrap();
    assert_eq!(changed.get(0), Some(Data::Integer(10)));
    assert_eq!(changed.get(1), Some(Data::Integer(11)));
    assert_eq!(old.get(1), Some(Data::Integer(1)));
    assert_eq!(
        state.reset(5, 9, items(1)),
        Err(Rejected::Stale {
            current: 6,
            base: 5
        })
    );
    assert_eq!(changed, state.snapshot());
    let recovered = state.reset(6, 9, items(1)).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered.revision(), 9);
    assert_eq!(
        state.apply(9, 10, [update(1, 22)]),
        Err(Rejected::Missing("1".into()))
    );
}

#[test]
fn mixed_batch_moves_both_ways_and_reuses_removed_keys() {
    let mut state = Collection::default();
    let old = state.reset(0, 1, items(PAGE + 1)).unwrap();
    let list = state
        .apply(1, 2, [
            Edit::Remove {
                key: PAGE.to_string(),
            },
            Edit::Insert {
                key: PAGE.to_string(),
                at: 0,
                value: Data::Integer(999),
            },
            Edit::Move {
                key: "0".into(),
                to: PAGE,
            },
            Edit::Move {
                key: "255".into(),
                to: 0,
            },
            Edit::Remove { key: "1".into() },
            Edit::Append {
                key: "1".into(),
                value: Data::Integer(1),
            },
            update(255, 777),
        ])
        .unwrap();
    assert_eq!(old.get(0), Some(Data::Integer(0)));
    assert_eq!(old.get(PAGE), Some(Data::Integer(PAGE as i64)));
    let expected: Vec<_> = [255, PAGE]
        .into_iter()
        .chain(2..255)
        .chain([0, 1])
        .collect();
    assert_eq!(list.len(), expected.len());
    assert_eq!(list.get(list.len()), None);
    assert_eq!(state.positions.len(), list.len());
    for (i, key) in expected.into_iter().enumerate() {
        assert_eq!(state.positions[key.to_string().as_str()], i);
        let value = match key {
            255 => 777,
            PAGE => 999,
            _ => key as i64,
        };
        assert_eq!(list.get(i), Some(Data::Integer(value)));
    }
}

#[test]
fn sparse_update_shares_other_pages_and_neighbors() {
    let mut state = Collection::default();
    state.reset(0, 1, items(PAGE * 2)).unwrap();
    let old = state.rows.clone();
    let list = state
        .apply(1, 2, [Edit::Update {
            key: "0".into(),
            value: Data::map([("n", Data::Integer(3))]),
        }])
        .unwrap();
    assert!(Arc::ptr_eq(&old.pages[1], &state.rows.pages[1]));
    assert!(Arc::ptr_eq(old.row(1), state.rows.row(1)));
    assert_eq!(list.field(0, "n"), Some(Data::Integer(3)));
    assert_eq!(list.field(usize::MAX, "n"), None);
}

fn provider(policy: Publish) -> (Handle, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    (
        Handle::with_publish(
            "synthetic",
            Path::new("."),
            Data::Nil,
            Arc::new(move |event| tx.send(event).unwrap()),
            policy,
        ),
        rx,
    )
}

fn drain(rx: &mpsc::Receiver<Event>) -> SharedList {
    let Event::Newest { newest, .. } = rx.try_recv().unwrap() else {
        panic!("expected latest delivery")
    };
    let Some((Data::VirtualList(rows), None)) = newest.take_with_revision() else {
        panic!("expected snapshot")
    };
    assert!(newest.take().is_none());
    assert!(rx.try_recv().is_err());
    rows
}

#[test]
fn native_publication_survives_skipped_revisions_and_rearms() {
    let (host, rx) = provider(Publish::Latest);
    let mut state = Collection::default();
    host.publish(state.reset(0, 1, items(2)).unwrap().into());
    host.publish(state.apply(1, 2, [update(1, 20)]).unwrap().into());
    host.publish(
        state
            .apply(2, 3, [Edit::Append {
                key: "2".into(),
                value: Data::Integer(30),
            }])
            .unwrap()
            .into(),
    );
    let rows = drain(&rx);
    assert_eq!(rows.revision(), 3);
    assert_eq!(rows.get(1), Some(Data::Integer(20)));
    assert_eq!(rows.get(2), Some(Data::Integer(30)));
    host.publish(state.apply(3, 4, [update(1, 40)]).unwrap().into());
    assert_eq!(drain(&rx).get(1), Some(Data::Integer(40)));
    assert_eq!(rows.get(1), Some(Data::Integer(20)));
}

#[test]
#[ignore = "synthetic throughput replay"]
fn replay_sparse_vs_reset() {
    const N: usize = 100_000;
    for full in [true, false] {
        let (host, rx) = provider(Publish::Latest);
        let mut state = Collection::default();
        let mut prior = state.reset(0, 1, items(N)).unwrap();
        let mut samples = Vec::new();
        let mut values: Vec<_> = (0..N as i64).collect();
        for base in 1..=22 {
            let i = (base as usize * 7919) % N;
            let value = -(base as i64);
            values[i] = value;
            let start = Instant::now();
            let next = if full {
                state.reset(
                    base,
                    base + 1,
                    values
                        .iter()
                        .enumerate()
                        .map(|(k, &v)| (k.to_string(), Data::Integer(v))),
                )
            } else {
                state.apply(base, base + 1, [update(i, value)])
            }
            .unwrap();
            host.publish(next.into());
            let current = drain(&rx);
            assert_eq!(black_box(current.get(i)), Some(Data::Integer(value)));
            prior = current;
            if base > 2 {
                samples.push(start.elapsed());
            }
        }
        for (i, value) in values.into_iter().enumerate() {
            assert_eq!(prior.get(i), Some(Data::Integer(value)));
        }
        samples.sort();
        println!(
            "full={full} rows={N} median={:?} p95={:?}",
            samples[10], samples[18]
        );
    }
}
