//! Times what a briefing costs the notes provider. The `note` view of a
//! briefing's companion reads its HTML and makes its `[[links]]` `note:`
//! links, or turns it to plain text when it would not fit: a typical
//! briefing, one near the 900 KB room the view has, a hostile one of
//! `<script>` pairs, and the plain-text fallback for a 1.5 MB one. Then a scan
//! of a vault whose notes are briefing pairs, against the same notes alone,
//! for what reading and indexing the HTML adds.
//!
//!   cargo bench --locked -p moonframe-notes --bench briefing_bench

use {
    moonframe_notes::{Vault, briefing},
    std::{
        fs,
        hint::black_box,
        path::Path,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ROUNDS: usize = 20;
const PAIRS: usize = 500;

/// A briefing of `sections` sections, each citing two notes.
fn report(sections: usize) -> String {
    let mut html = String::from(
        "<!doctype html><html><head><style>body{font:15px system-ui}h2{margin-top:2em}</style></head><body><h1>Briefing</h1>",
    );
    for n in 0..sections {
        html.push_str(&format!(
            "<h2>Section {n}</h2><p>What the notes say about point {n}, as \
             [[Note {n}]] puts it, and where [[Note {}|another note]] differs. \
             A longer paragraph follows, with the detail a briefing gives, \
             <em>emphasis</em> and a <a href=\"https://example.com/{n}\">source</a>.</p>",
            n + 1
        ));
    }
    html.push_str("</body></html>");
    html
}

fn time(label: &str, bytes: usize, mut work: impl FnMut()) {
    work();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        work();
    }
    let each = start.elapsed() / ROUNDS as u32;
    println!("{label:<44} {:>8} KB {:>10.3} ms", bytes / 1024, ms(each));
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn vault(root: &Path, pairs: bool) -> BenchResult {
    fs::create_dir_all(root.join("briefings"))?;
    let html = report(40);
    for n in 0..PAIRS {
        fs::write(
            root.join(format!("briefings/b{n}.md")),
            format!("---\ntype: briefing\nsources: [\"[[Note {n}]]\"]\n---\nSummary {n}.\n"),
        )?;
        if pairs {
            fs::write(root.join(format!("briefings/b{n}.html")), &html)?;
        }
    }
    Ok(())
}

fn main() -> BenchResult {
    let typical = report(40);
    let near = report(3_300);
    let hostile = format!("[[Note]]{}", "<script></script>".repeat(55_000));
    let huge = report(6_000);
    println!("note view of a briefing ({ROUNDS} rounds each)");
    for (label, html) in [
        ("typical: link its [[links]]", &typical),
        ("near the view's room: link its [[links]]", &near),
        ("hostile <script> pairs: link", &hostile),
    ] {
        time(label, html.len(), || {
            black_box(briefing::link_wikilinks(black_box(html)));
        });
    }
    time("1.5 MB: plain text instead", huge.len(), || {
        black_box(moonframe_html::plain_text_document(black_box(&huge)));
    });
    time("index text of a typical one", typical.len(), || {
        black_box(briefing::plain_text(black_box(&typical)));
    });

    println!("\nscan of {PAIRS} briefing companions");
    for (label, pairs) in [
        ("companions alone", false),
        ("companions with their HTML", true),
    ] {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("vault");
        vault(&root, pairs)?;
        let index = temp.path().join("index.sqlite");
        let start = Instant::now();
        let mut vault = Vault::open_with_index(&root, &index)?;
        vault.scan()?;
        println!("{label:<44} {:>21.3} ms", ms(start.elapsed()));
        black_box(vault);
    }
    Ok(())
}
