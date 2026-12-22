//! How long the native engine's sync takes on a large library, past
//! libtorrent: each torrent's options looked up and its row compared with
//! the last one sent, one in ten moving each tick. Ignored: it only
//! measures; it prints the median and the slowest, in milliseconds.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent --features native native_sync_bench -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use {
    super::{delta::Cursor, options::Options, store::Store},
    moonframe_libtorrent::Status,
    std::{env, path::Path, time::Instant},
};

fn status(index: usize, tick: usize) -> Status {
    let moving = index % 10 == tick % 10;
    Status {
        hash: format!("{index:040x}"),
        name: format!(
            "Some.Show.S{:02}E{:02}.1080p.WEB-DL.mkv",
            index % 30,
            index % 24
        ),
        save_path: "/data/tv".to_owned(),
        total_size: 1_000_000_000,
        total_wanted: 1_000_000_000,
        total_done: 1_000_000_000,
        progress: 1.0,
        state: 5,
        upload_rate: if moving {
            i32::try_from(tick).unwrap() + 1
        } else {
            0
        },
        all_time_upload: 2_000_000_000,
        all_time_download: 1_000_000_000,
        is_private: index.is_multiple_of(2),
        has_metadata: true,
        seeding_seconds: 86_400,
        ..Status::default()
    }
}

#[test]
#[ignore = "measures the native sync; run it with --release --nocapture"]
fn native_sync_bench() {
    let folder = env::temp_dir().join(format!("riptide-sync-bench-{}", std::process::id()));
    let store = Store::new(Path::new("/data"));
    let mut options = Options::load(&folder);
    for count in [1_000, 10_000] {
        let mut cursor = Cursor::default();
        let mut times = Vec::new();
        for tick in 0..31 {
            let started = Instant::now();
            let mut changed = 0;
            for index in 0..count {
                let status = status(index, tick);
                let moving = status.upload_rate > 0;
                let shown = options.shown(&status.hash, moving, 1_700_000_000);
                if cursor
                    .torrent(status, &store, false, false, shown)
                    .is_some()
                {
                    changed += 1;
                }
            }
            times.push(started.elapsed());
            assert!(tick == 0 || changed <= count / 5, "{changed}");
        }
        times.remove(0);
        times.sort();
        println!(
            "native sync, {count} torrents: median {:.2} ms, max {:.2} ms",
            times[times.len() / 2].as_secs_f64() * 1000.0,
            times[times.len() - 1].as_secs_f64() * 1000.0
        );
    }
}
