//! Two copies of one shared list, each on its own sync thread, edited at once
//! and connected by a channel: they end the same, wake their owner once per
//! burst, and read back the same from disk.

use {
    moonframe_sync::{
        DocId, Document, Error, Events, Limits, Syncer,
        loro::{LoroMap, LoroValue, ToJson},
    },
    std::{
        sync::{
            Arc, Mutex,
            mpsc::{self, Receiver, Sender},
        },
        time::Duration,
    },
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const WAIT: Duration = Duration::from_secs(10);

/// Sends each outgoing update down a channel, and counts wakes.
struct Link {
    out: Sender<(DocId, Vec<u8>)>,
    wakes: Arc<Mutex<Vec<Vec<DocId>>>>,
    refused: Arc<Mutex<usize>>,
}

impl Events for Link {
    fn changed(&mut self, docs: &[(&DocId, &Document)], _removed: &[DocId]) {
        if let Ok(mut wakes) = self.wakes.lock() {
            wakes.push(docs.iter().map(|(id, _)| (*id).clone()).collect());
        }
    }

    fn outgoing(&mut self, doc: &DocId, update: Vec<u8>) {
        let _ = self.out.send((doc.clone(), update));
    }

    fn refused(&mut self, _doc: &DocId, _error: &Error) {
        if let Ok(mut refused) = self.refused.lock() {
            *refused += 1;
        }
    }

    fn failed(&mut self, doc: &DocId, error: &Error) {
        panic!("{doc}: {error}");
    }
}

struct Peer {
    syncer: Syncer,
    sent: Receiver<(DocId, Vec<u8>)>,
    wakes: Arc<Mutex<Vec<Vec<DocId>>>>,
    refused: Arc<Mutex<usize>>,
}

fn peer(dir: &std::path::Path) -> Result<Peer, Error> {
    let (out, sent) = mpsc::channel();
    let wakes = Arc::new(Mutex::new(Vec::new()));
    let refused = Arc::new(Mutex::new(0));
    let link = Link {
        out,
        wakes: Arc::clone(&wakes),
        refused: Arc::clone(&refused),
    };
    Ok(Peer {
        syncer: Syncer::start(dir.to_path_buf(), Limits::default(), link)?,
        sent,
        wakes,
        refused,
    })
}

/// Hands every update `from` sent so far to `to`.
fn deliver(from: &Peer, to: &Peer) -> Result<usize, Error> {
    let mut count = 0;
    while let Ok((doc, update)) = from.sent.try_recv() {
        to.syncer.apply(doc, update)?;
        count += 1;
    }
    Ok(count)
}

fn value(peer: &Peer, doc: &DocId) -> Result<LoroValue, Box<dyn std::error::Error>> {
    let answer = peer
        .syncer
        .read(doc.clone(), |d: Result<&Document, &Error>| {
            d.map(|d| d.loro().get_deep_value())
                .map_err(ToString::to_string)
        })?;
    Ok(answer.recv_timeout(WAIT)??)
}

fn titles(value: &LoroValue) -> Vec<String> {
    let json = value.to_json_value();
    json["stops"]
        .as_array()
        .map(|stops| {
            stops
                .iter()
                .filter_map(|s| s["title"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn add(document: &Document, title: &'static str) {
    let list = document.loro().get_movable_list("stops");
    if let Ok(stop) = list.insert_container(list.len(), LoroMap::new()) {
        let _ = stop.insert("title", title);
        let _ = stop.insert("done", false);
    }
}

#[test]
fn two_copies_edited_at_once_end_the_same() -> TestResult {
    let (dir_a, dir_b) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let trip = DocId::new("trip")?;
    let (a, b) = (peer(dir_a.path())?, peer(dir_b.path())?);

    a.syncer.edit(trip.clone(), |d| {
        let Ok(d) = d else {
            return;
        };
        for title in ["Lisbon", "Seville", "Granada"] {
            add(d, title);
        }
    })?;
    // Let a's first edit arrive, so both start from the same list.
    let _ = value(&a, &trip)?;
    deliver(&a, &b)?;
    let _ = value(&b, &trip)?;

    // Now both edit without seeing each other: a moves Granada first and
    // ticks Lisbon, b moves Granada second and adds Cordoba.
    a.syncer.edit(trip.clone(), |d| {
        let Ok(d) = d else {
            return;
        };
        let list = d.loro().get_movable_list("stops");
        let _ = list.mov(2, 0);
    })?;
    b.syncer.edit(trip.clone(), |d| {
        let Ok(d) = d else {
            return;
        };
        let list = d.loro().get_movable_list("stops");
        let _ = list.mov(2, 1);
        add(d, "Cordoba");
    })?;
    let _ = (value(&a, &trip)?, value(&b, &trip)?);
    deliver(&a, &b)?;
    deliver(&b, &a)?;

    let (va, vb) = (value(&a, &trip)?, value(&b, &trip)?);
    assert_eq!(va, vb);
    let mut sorted = titles(&va);
    assert_eq!(sorted.len(), 4, "a concurrent move duplicated an item");
    sorted.sort();
    assert_eq!(sorted, ["Cordoba", "Granada", "Lisbon", "Seville"]);

    // Each burst woke the owner at most once per document.
    for burst in a.wakes.lock().map_err(|_| "poisoned")?.iter() {
        assert_eq!(burst, std::slice::from_ref(&trip));
    }
    assert_eq!(*a.refused.lock().map_err(|_| "poisoned")?, 0);

    // Read back from disk, a fresh copy holds the same.
    drop(a);
    assert_eq!(Syncer::saved(dir_a.path())?, std::slice::from_ref(&trip));
    let again = peer(dir_a.path())?;
    assert_eq!(value(&again, &trip)?, vb);
    Ok(())
}

#[test]
fn a_hostile_update_is_refused_and_changes_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let trip = DocId::new("trip")?;
    let a = peer(dir.path())?;
    a.syncer.edit(trip.clone(), |d| {
        if let Ok(d) = d {
            add(d, "Lisbon");
        }
    })?;
    let before = value(&a, &trip)?;

    a.syncer
        .apply(trip.clone(), b"\x00not a loro update".to_vec())?;
    assert_eq!(value(&a, &trip)?, before);
    assert_eq!(*a.refused.lock().map_err(|_| "poisoned")?, 1);
    Ok(())
}
