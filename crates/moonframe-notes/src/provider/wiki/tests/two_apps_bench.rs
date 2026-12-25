//! What watching for another app's wiki run costs the provider's thread, on a
//! vault of a thousand notes: `just notes-lockbench`.

use {
    super::*,
    std::time::{Duration, Instant},
};

const NOTES: usize = 1000;

/// The median and the slowest of `rounds` runs of `f`.
fn time(what: &str, rounds: usize, mut f: impl FnMut(usize)) {
    let mut took: Vec<Duration> = (0..rounds)
        .map(|round| {
            let started = Instant::now();
            f(round);
            started.elapsed()
        })
        .collect();
    took.sort();
    let ms = |at: usize| took[at].as_secs_f64() * 1000.0;
    println!(
        "{what:<42} p50 {:>9.4} ms   p95 {:>9.4} ms",
        ms(rounds / 2),
        ms(rounds * 95 / 100)
    );
}

#[test]
#[ignore = "a benchmark"]
fn bench() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    for n in 0..NOTES {
        let folder = ["notes", "wiki"][n % 2];
        write(
            &root,
            &format!("{folder}/N{n}.md"),
            &format!("# N{n}\n\nSee [[N{}]].\n", (n + 1) % NOTES),
        );
    }
    let mut first = start(&root);
    let settle = |app: &mut (Provider, Handle, Seen)| {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            app.0.tick(&app.1);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settle(&mut first);
    time("idle tick", 5000, |_| first.0.tick(&first.1));
    let sweep = |app: &(Provider, Handle, Seen)| {
        app.0.vault.as_ref().unwrap().absorb_external().unwrap();
    };
    time("sweep, nothing changed", 200, |_| sweep(&first));
    for path in ["notes/N0.md", "wiki/N1.md"] {
        time(&format!("save {path}"), 100, |round| {
            let vault = first.0.vault.as_mut().unwrap();
            let text = format!("# Saved {round}\n");
            vault.write(path, &text, None, "2026-12-25 0000").unwrap();
        });
    }
    let mut second = start(&root);
    settle(&mut second);
    let begun = wiki(
        &mut first.0,
        &first.1,
        &first.2,
        json!({ "begin": { "op": "ingest", "title": "Bench" } }),
    );
    assert_eq!(begun["ok"], true, "{begun}");
    sweep(&second);
    time("tick while another app's run goes", 5000, |_| {
        second.0.tick(&second.1);
    });
    time("sweep while another app's run goes", 200, |_| {
        sweep(&second);
    });
}
