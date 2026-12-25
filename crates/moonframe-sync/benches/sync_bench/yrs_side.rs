use {
    super::common::*,
    std::{hint::black_box, time::Instant},
    yrs::{
        Any, Array, ArrayRef, Doc, In, Map, MapPrelim, MapRef, Out, ReadTxn, StateVector, Transact,
        TransactionMut, Update, types::ToJson, updates::decoder::Decode,
    },
};

fn item_prelim(title: &str) -> MapPrelim {
    MapPrelim::from([("title", In::from(title)), ("done", In::from(false))])
}

fn item(list: &ArrayRef, txn: &TransactionMut, at: usize) -> MapRef {
    match list.get(txn, at as u32) {
        Some(Out::YMap(map)) => map,
        _ => panic!("a map item"),
    }
}

fn apply(doc: &Doc, update: &[u8]) {
    let update = Update::decode_v1(update).expect("decode");
    doc.transact_mut().apply_update(update).expect("apply");
}

fn remote_updates() -> Vec<Vec<u8>> {
    let a = Doc::with_client_id(1);
    let list = a.get_or_insert_array("items");
    (0..REMOTE_OPS)
        .map(|i| {
            let mut txn = a.transact_mut();
            list.push_back(&mut txn, item_prelim(&format!("stop {i}")));
            txn.encode_update_v1()
        })
        .collect()
}

fn large_snapshot() -> Vec<u8> {
    let a = Doc::with_client_id(1);
    let list = a.get_or_insert_array("items");
    let mut txn = a.transact_mut();
    for i in 0..LARGE_ITEMS {
        list.push_back(&mut txn, item_prelim(&format!("stop {i}")));
    }
    drop(txn);
    a.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

pub fn measure() -> Vec<Row> {
    let mut rows = Vec::new();
    let updates = remote_updates();

    let mut worst = 0.0f64;
    let one_by_one = median(|| {
        let b = Doc::with_client_id(2);
        let start = Instant::now();
        for update in &updates {
            let one = Instant::now();
            apply(&b, update);
            worst = worst.max(since(one));
        }
        since(start)
    });
    rows.push(ms("1,000 remote edits, applied one by one", one_by_one));
    rows.push(ms("  the slowest single edit", worst));
    rows.push(ms(
        "1,000 remote edits, applied as one batch",
        median(|| {
            let b = Doc::with_client_id(2);
            let start = Instant::now();
            let merged = yrs::merge_updates_v1(updates.iter().map(Vec::as_slice)).expect("merge");
            apply(&b, &merged);
            since(start)
        }),
    ));

    let snapshot = large_snapshot();
    rows.push(bytes("10,000-item snapshot", snapshot.len()));
    rows.push(ms(
        "10,000-item snapshot, loaded",
        median(|| {
            let start = Instant::now();
            let b = Doc::with_client_id(2);
            apply(&b, &snapshot);
            black_box(b);
            since(start)
        }),
    ));
    rows.push(ms(
        "10,000-item snapshot, loaded and read whole",
        median(|| {
            let start = Instant::now();
            let b = Doc::with_client_id(2);
            apply(&b, &snapshot);
            let list = b.get_or_insert_array("items");
            black_box(list.to_json(&b.transact()));
            since(start)
        }),
    ));

    rows.extend(day());
    rows
}

/// The same day as Loro's. yrs has no move, so a move is a delete and an
/// insert of a copy, which duplicates the item when two copies move it at once.
fn day() -> Vec<Row> {
    let peers: Vec<Doc> = (1..=PEERS as u64).map(Doc::with_client_id).collect();
    let lists: Vec<ArrayRef> = peers
        .iter()
        .map(|d| d.get_or_insert_array("items"))
        .collect();
    {
        let mut txn = peers[0].transact_mut();
        for i in 0..DAY_START_ITEMS {
            lists[0].push_back(&mut txn, item_prelim(&format!("stop {i}")));
        }
    }
    let start = peers[0]
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    for other in &peers[1..] {
        apply(other, &start);
    }

    let mut edits = Edits::new();
    let mut sent = 0usize;
    let started = Instant::now();
    for _ in 0..DAY_OPS {
        let len = lists[0].len(&peers[0].transact()) as usize;
        let (by, edit) = edits.edit(len);
        let list = &lists[by];
        let update = {
            let mut txn = peers[by].transact_mut();
            match edit {
                Edit::Toggle(at) => {
                    let map = item(list, &txn, at);
                    let done = matches!(map.get(&txn, "done"), Some(Out::Any(Any::Bool(true))));
                    map.insert(&mut txn, "done", !done);
                },
                Edit::Rename(at, title) => {
                    item(list, &txn, at).insert(&mut txn, "title", title);
                },
                Edit::Insert(at, title) => {
                    list.insert(&mut txn, at as u32, item_prelim(&title));
                },
                Edit::Delete(at) => list.remove_range(&mut txn, at as u32, 1),
                Edit::Move(from, to) => {
                    let map = item(list, &txn, from);
                    let title = match map.get(&txn, "title") {
                        Some(Out::Any(Any::String(s))) => s.to_string(),
                        _ => String::new(),
                    };
                    let done = matches!(map.get(&txn, "done"), Some(Out::Any(Any::Bool(true))));
                    list.remove_range(&mut txn, from as u32, 1);
                    let to = to.min(list.len(&txn) as usize);
                    // A copy of both fields, as Loro's move keeps them.
                    let copy =
                        MapPrelim::from([("title", In::from(title)), ("done", In::from(done))]);
                    list.insert(&mut txn, to as u32, copy);
                },
            }
            txn.encode_update_v1()
        };
        sent += update.len();
        for (index, other) in peers.iter().enumerate() {
            if index != by {
                apply(other, &update);
            }
        }
    }
    let elapsed = since(started);
    let snapshot = peers[0]
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    vec![
        count(
            "day: items at the end",
            lists[0].len(&peers[0].transact()) as usize,
        ),
        ms("day: 20,000 edits made and synced, 3 copies", elapsed),
        bytes("day: updates sent", sent),
        bytes("day: snapshot with history", snapshot.len()),
    ]
}
