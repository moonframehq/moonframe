//! Times what the wiki panel's live views cost the notes provider: the
//! `lint` view's queries, published again on each change of the vault, and
//! the `wiki-run` diffs a review opens with, cut at 400 lines and whole, on a
//! vault of a few thousand notes and the largest proposal a run may make.
//!
//!   cargo bench --locked -p moonframe-notes --bench wiki_bench

use {
    moonframe_notes::{Index, Vault, wiki},
    std::{
        fs,
        hint::black_box,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const NOTES: usize = 3000;
const ROUNDS: usize = 100;
/// The rows the lint view lists per finding, and the pages it reads.
const LINT_ROWS: usize = 50;
const PROVENANCE: usize = 2_000;

fn main() -> BenchResult {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("vault");
    for folder in ["notes", "wiki", "raw", "journal"] {
        fs::create_dir_all(root.join(folder))?;
    }
    for n in 0..NOTES {
        let folder = ["notes", "wiki", "raw", "journal"][n % 4];
        // Every other wiki page has a source and a fresh check; some links
        // lead nowhere.
        let body = if n % 8 == 1 {
            format!(
                "---\nchecked: 2026-12-01\nsources: [\"[[raw/Note {}]]\"]\n---\n# Note {n}\n\nA claim ([[raw/Note {}]]), see [[Note {}]] and [[Missing {}]].\n",
                n + 1,
                n + 1,
                (n + 4) % NOTES,
                n % 30,
            )
        } else {
            format!("# Note {n}\n\nSee [[Note {}]].\n", (n + 4) % NOTES)
        };
        fs::write(root.join(folder).join(format!("Note {n}.md")), body)?;
    }
    let index_file = temp.path().join("index.sqlite");
    let mut vault = Vault::open_with_index(&root, &index_file)?;
    vault.scan()?;
    let index = vault.index();

    // The largest proposal (512 KiB) against a page it rewrites every
    // other line of.
    let before: String = (0..12_000)
        .map(|n| format!("Line {n} as it was.\n"))
        .collect();
    let after: String = (0..12_000)
        .map(|n| {
            if n % 2 == 0 {
                format!("Line {n} as it was.\n")
            } else {
                format!("Line {n} as the agent wrote it.\n")
            }
        })
        .collect();

    println!("wiki views, {NOTES} notes, {ROUNDS} rounds (p50 / max):");
    report("lint view queries", &time(|| lint(index)));
    report(
        "diff, cut at 400 lines",
        &time(|| {
            black_box(wiki::diff(&before, &after).len());
        }),
    );
    report(
        "diff, whole",
        &time(|| {
            black_box(wiki::diff_upto(&before, &after, usize::MAX).len());
        }),
    );
    Ok(())
}

/// What the `lint` view asks the index.
fn lint(index: &Index) {
    let pages = index.provenance("wiki", PROVENANCE).unwrap_or_default();
    black_box(pages.iter().filter(|page| !page.sourced).count());
    black_box(index.orphans("wiki", LINT_ROWS).unwrap_or_default());
    black_box(index.unresolved(LINT_ROWS).unwrap_or_default());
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
