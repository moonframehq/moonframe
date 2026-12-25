use {
    super::common::*,
    loro::{ExportMode, LoroDoc, LoroMap, LoroMovableList, LoroValue},
    std::{hint::black_box, time::Instant},
};

fn doc(peer: u64) -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_peer_id(peer).expect("a valid peer id");
    doc
}

fn add(list: &LoroMovableList, at: usize, title: &str) {
    let item = list.insert_container(at, LoroMap::new()).expect("insert");
    item.insert("title", title).expect("title");
    item.insert("done", false).expect("done");
}

fn item(list: &LoroMovableList, at: usize) -> LoroMap {
    list.get(at)
        .and_then(|value| value.into_container().ok())
        .and_then(|container| container.into_map().ok())
        .expect("a map item")
}

/// 1,000 edits made one at a time by another copy, each its own update.
fn remote_updates() -> Vec<Vec<u8>> {
    let a = doc(1);
    let list = a.get_movable_list("items");
    (0..REMOTE_OPS)
        .map(|i| {
            let before = a.oplog_vv();
            add(&list, list.len(), &format!("stop {i}"));
            a.commit();
            a.export(ExportMode::updates(&before)).expect("export")
        })
        .collect()
}

fn large_snapshot() -> Vec<u8> {
    let a = doc(1);
    let list = a.get_movable_list("items");
    for i in 0..LARGE_ITEMS {
        add(&list, i, &format!("stop {i}"));
    }
    a.commit();
    a.export(ExportMode::Snapshot).expect("snapshot")
}

pub fn measure() -> Vec<Row> {
    let mut rows = Vec::new();
    let updates = remote_updates();

    let mut worst = 0.0f64;
    let one_by_one = median(|| {
        let b = doc(2);
        let start = Instant::now();
        for update in &updates {
            let one = Instant::now();
            b.import(update).expect("import");
            worst = worst.max(since(one));
        }
        since(start)
    });
    rows.push(ms("1,000 remote edits, applied one by one", one_by_one));
    rows.push(ms("  the slowest single edit", worst));
    rows.push(ms(
        "1,000 remote edits, applied as one batch",
        median(|| {
            let b = doc(2);
            let start = Instant::now();
            b.import_batch(&updates).expect("import");
            since(start)
        }),
    ));

    let snapshot = large_snapshot();
    rows.push(bytes("10,000-item snapshot", snapshot.len()));
    rows.push(ms(
        "10,000-item snapshot, loaded",
        median(|| {
            let start = Instant::now();
            black_box(LoroDoc::from_snapshot(&snapshot).expect("load"));
            since(start)
        }),
    ));
    rows.push(ms(
        "10,000-item snapshot, loaded and read whole",
        median(|| {
            let start = Instant::now();
            let b = LoroDoc::from_snapshot(&snapshot).expect("load");
            black_box(b.get_deep_value());
            since(start)
        }),
    ));

    rows.extend(day());
    rows
}

/// Three copies editing one list for a day, each edit sent to the others.
fn day() -> Vec<Row> {
    let peers: Vec<LoroDoc> = (1..=PEERS as u64).map(doc).collect();
    let list = peers[0].get_movable_list("items");
    for i in 0..DAY_START_ITEMS {
        add(&list, i, &format!("stop {i}"));
    }
    peers[0].commit();
    let start = peers[0].export(ExportMode::Snapshot).expect("snapshot");
    for other in &peers[1..] {
        other.import(&start).expect("import");
    }

    let mut edits = Edits::new();
    let mut sent = 0usize;
    let started = Instant::now();
    for _ in 0..DAY_OPS {
        let len = peers[0].get_movable_list("items").len();
        let (by, edit) = edits.edit(len);
        let doc = &peers[by];
        let list = doc.get_movable_list("items");
        let before = doc.oplog_vv();
        match edit {
            Edit::Toggle(at) => {
                let item = item(&list, at);
                let done = matches!(
                    item.get("done").and_then(|v| v.into_value().ok()),
                    Some(LoroValue::Bool(true))
                );
                item.insert("done", !done).expect("toggle");
            },
            Edit::Rename(at, title) => item(&list, at).insert("title", title).expect("rename"),
            Edit::Insert(at, title) => add(&list, at, &title),
            Edit::Delete(at) => list.delete(at, 1).expect("delete"),
            Edit::Move(from, to) => list.mov(from, to).expect("move"),
        }
        doc.commit();
        let update = doc.export(ExportMode::updates(&before)).expect("export");
        sent += update.len();
        for (index, other) in peers.iter().enumerate() {
            if index != by {
                other.import(&update).expect("import");
            }
        }
    }
    let elapsed = since(started);
    let final_doc = &peers[0];
    for other in &peers[1..] {
        assert_eq!(
            other.get_deep_value(),
            final_doc.get_deep_value(),
            "copies diverged"
        );
    }
    let snapshot = final_doc.export(ExportMode::Snapshot).expect("snapshot");
    let state_only = final_doc
        .export(ExportMode::StateOnly(None))
        .expect("state");
    vec![
        count(
            "day: items at the end",
            final_doc.get_movable_list("items").len(),
        ),
        ms("day: 20,000 edits made and synced, 3 copies", elapsed),
        bytes("day: updates sent", sent),
        bytes("day: snapshot with history", snapshot.len()),
        bytes("day: snapshot without history", state_only.len()),
    ]
}
