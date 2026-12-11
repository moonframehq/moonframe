//! Times the queries the notes provider runs to publish its summary on every
//! change: the folder counts and tags it always ran, and the kept-file count
//! and type list this crate's knowledge features added, on a vault of a few
//! thousand notes with attachments and `type:` properties.
//!
//!   cargo bench --locked -p moonframe-notes --bench summary_bench

use {
    moonframe_notes::{Index, Vault},
    std::{
        fs,
        hint::black_box,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const NOTES: usize = 3000;
const ROUNDS: usize = 300;
const KINDS: [&str; 6] = ["person", "project", "paper", "topic", "meeting", "book"];

fn main() -> BenchResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("vault");
    for folder in ["notes", "wiki", "raw", "journal"] {
        fs::create_dir_all(root.join(folder))?;
    }
    for n in 0..NOTES {
        let folder = ["notes", "wiki", "raw", "journal"][n % 4];
        let kind = KINDS[n % KINDS.len()];
        let body = format!(
            "---\ntype: {kind}\ntags: [t{}, shared]\n---\n\n# Note {n}\n\nSee [scan {n}.pdf](../attachments/2026/12/{n:08x}.pdf) and [[Note {}]].\n",
            n % 40,
            (n + 1) % NOTES,
        );
        fs::write(root.join(folder).join(format!("Note {n}.md")), body)?;
    }
    let index_file = temp.path().join("index.sqlite");
    let mut vault = Vault::open_with_index(&root, &index_file)?;
    vault.scan()?;
    let index = vault.index();

    let base = time(|| baseline(index));
    let added = time(|| added(index));
    let listed = time(|| {
        black_box(index.files(0, 1000).map(|f| f.len()).unwrap_or(0));
    });
    let counted = time(|| {
        black_box(index.file_count().unwrap_or(0));
    });
    println!("summary queries, {NOTES} notes, {ROUNDS} rounds (p50 / max):");
    report("folder counts + tags (before)", &base);
    report("+ file count + types (added)", &added);
    report("file count by listing rows", &listed);
    report("file count by SQL count", &counted);
    Ok(())
}

fn baseline(index: &Index) {
    for folder in ["", "notes", "wiki", "raw", "journal"] {
        black_box(index.count(folder).unwrap_or(0));
    }
    black_box(index.tags().unwrap_or_default());
}

fn added(index: &Index) {
    baseline(index);
    black_box(index.file_count().unwrap_or(0));
    black_box(index.types(false).unwrap_or_default());
}

fn time(mut run: impl FnMut()) -> Vec<Duration> {
    run();
    let mut samples: Vec<Duration> = (0..ROUNDS)
        .map(|_| {
            let started = Instant::now();
            run();
            started.elapsed()
        })
        .collect();
    samples.sort_unstable();
    samples
}

fn report(label: &str, samples: &[Duration]) {
    let p50 = samples[samples.len() / 2];
    let max = samples[samples.len() - 1];
    println!("  {label:<32} {p50:>10.1?} / {max:>10.1?}");
}
