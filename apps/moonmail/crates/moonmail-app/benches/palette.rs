//! Micro-benchmark for Moonmail's shared Command Palette Luau view
//! (`app/components/mail-command-palette.luau`).
//!
//! Run with: `cargo bench --locked -p moonmail-app --bench palette`

use {
    moonframe::moonframe_core::{AppLayer, Data, Roots, Workspace},
    std::{
        hint::black_box,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

const WARMUP: usize = 30;
const SAMPLES: usize = 400;

fn open_workspace() -> Workspace {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let toolbox = manifest_dir.join("../../../../app");
    let mut workspace = Workspace::open(
        Roots::bundled(
            toolbox,
            Vec::new(),
            AppLayer {
                path: manifest_dir.join("app"),
                keep: vec!["feedback".into()],
            },
        ),
        false,
    );
    workspace.set_host(
        "mail",
        Data::map([
            ("layout", Data::String("mail".into())),
            (
                "keymap",
                Data::map([("platform", Data::String("macOS".into()))]),
            ),
        ]),
    );
    workspace
}

fn query_msg(value: &str) -> Data {
    Data::map([
        ("msg", Data::String("query".into())),
        ("value", Data::String(value.into())),
    ])
}

fn measure(label: &str, mut f: impl FnMut()) {
    for _ in 0..WARMUP {
        f();
    }
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        f();
        times.push(start.elapsed());
    }
    times.sort_unstable();
    let p50 = times[SAMPLES / 2];
    let p95 = times[(SAMPLES * 95) / 100];
    let mean = times.iter().copied().sum::<Duration>() / (SAMPLES as u32);
    println!(
        "{label:<28} p50={:7.1} us  p95={:7.1} us  mean={:7.1} us  (n={SAMPLES})",
        p50.as_secs_f64() * 1e6,
        p95.as_secs_f64() * 1e6,
        mean.as_secs_f64() * 1e6,
    );
}

fn main() {
    if std::env::args().any(|arg| arg == "--test") {
        let mut ws = open_workspace();
        ws.send("shell", "shell", "zen-palette".into());
        ws.send("shell", "shell", query_msg("layout"));
        assert!(ws.problems().is_empty(), "problems: {:?}", ws.problems());
        assert!(ws.shell().view().is_some());
        println!("palette bench smoke test ok");
        return;
    }

    let mut ws = open_workspace();
    ws.send("shell", "shell", "zen-palette".into());
    assert!(ws.problems().is_empty(), "problems: {:?}", ws.problems());

    measure("palette_unfiltered_view", || {
        ws.send("shell", "shell", query_msg(""));
        black_box(ws.shell().view());
    });

    measure("palette_filter_layout", || {
        ws.send("shell", "shell", query_msg("layout"));
        black_box(ws.shell().view());
    });

    measure("palette_filter_single_row", || {
        ws.send("shell", "shell", query_msg("quarterly"));
        black_box(ws.shell().view());
    });

    ws.send("shell", "shell", "zen-close-overlays".into());
    measure("shortcuts_sheet_view", || {
        ws.send("shell", "shell", "help-shortcuts".into());
        black_box(ws.shell().view());
        ws.send("shell", "shell", "shortcuts-close".into());
    });
}
