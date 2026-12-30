//! How long one owner edit takes through the sync thread: applied, exported,
//! saved and reported. It uses only `Syncer`'s public API, so it also runs on
//! an older checkout to compare.
//!
//! `cargo bench -p moonframe-sync --bench syncer_bench`

use {
    moonframe_sync::{DocId, Document, Error, Events, Limits, Syncer},
    std::{
        sync::mpsc::{self, Sender},
        time::{Duration, Instant},
    },
};

struct Saved(Sender<()>);

impl Events for Saved {
    fn changed(&mut self, _docs: &[(&DocId, &Document)], _removed: &[DocId]) {
        let _ = self.0.send(());
    }

    fn outgoing(&mut self, _doc: &DocId, _update: Vec<u8>) {}

    fn refused(&mut self, _doc: &DocId, _error: &Error) {}

    fn failed(&mut self, _doc: &DocId, _error: &Error) {}
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const EDITS: usize = 2_000;
    let dir = tempfile::tempdir()?;
    let (saved, waiting) = mpsc::channel();
    let syncer = Syncer::start(dir.path().to_path_buf(), Limits::default(), Saved(saved))?;
    let id = DocId::new("bench".to_owned())?;
    let mut times = Vec::with_capacity(EDITS);
    for n in 0..EDITS {
        let start = Instant::now();
        syncer.edit(id.clone(), move |document| {
            if let Ok(document) = document {
                let _ = document.loro().get_map("root").insert("n", n as i64);
            }
        })?;
        waiting.recv_timeout(Duration::from_secs(5))?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!(
        "owner edit, {EDITS} runs: median {:?}, p99 {:?}",
        times[EDITS / 2],
        times[EDITS * 99 / 100]
    );
    Ok(())
}
