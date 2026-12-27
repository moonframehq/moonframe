#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{Config, Engine, bucket_for, default_workers, is_supported_extension},
    image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
    tempfile::TempDir,
};

fn write_test_png(path: &Path, width: u32, height: u32, color: [u8; 4]) {
    let img = RgbaImage::from_fn(width, height, |x, y| {
        let mut px = color;
        px[0] = px[0].wrapping_add((x & 0x1f) as u8);
        px[1] = px[1].wrapping_add((y & 0x1f) as u8);
        Rgba(px)
    });
    img.save_with_format(path, ImageFormat::Png).unwrap();
}

fn write_test_jpeg(path: &Path, width: u32, height: u32, seed: u8) {
    let img = RgbImage::from_fn(width, height, |x, y| {
        Rgb([
            ((x * 3 + seed as u32 * 17) % 256) as u8,
            ((y * 5 + seed as u32 * 31) % 256) as u8,
            (((x ^ y) + seed as u32 * 13) % 256) as u8,
        ])
    });
    img.save_with_format(path, ImageFormat::Jpeg).unwrap();
}

fn wait_for_ready(
    engine: &Engine,
    expected: usize,
    timeout: Duration,
) -> Vec<(PathBuf, u32, PathBuf)> {
    let deadline = Instant::now() + timeout;
    loop {
        let ready = engine.ready();
        if ready.len() >= expected {
            return ready;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected} ready thumbnails (got {}, stats={:?})",
            ready.len(),
            engine.stats()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_until_idle(engine: &Engine, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let st = engine.stats();
        if st.queued == 0 && st.in_flight == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for idle (stats={st:?})"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn bucket_snapping_and_supported_extensions() {
    assert_eq!(bucket_for(1), 64);
    assert_eq!(bucket_for(64), 64);
    assert_eq!(bucket_for(96), 128);
    assert_eq!(bucket_for(256), 256);
    assert_eq!(bucket_for(400), 512);
    assert_eq!(bucket_for(2048), 1024);
    assert!(default_workers() >= 1 && default_workers() <= 6);

    assert!(is_supported_extension(Path::new("photo.JPG")));
    assert!(is_supported_extension(Path::new("shot.png")));
    assert!(is_supported_extension(Path::new("anim.webp")));
    assert!(!is_supported_extension(Path::new("notes.md")));
    assert!(!is_supported_extension(Path::new("README")));
}

#[test]
fn real_downsampling_preserves_aspect_ratio_and_alpha() {
    let tmp = TempDir::new().unwrap();
    let src_png = tmp.path().join("wide-alpha.png");
    let src_jpg = tmp.path().join("tall.jpg");
    write_test_png(&src_png, 800, 400, [40, 120, 220, 128]);
    write_test_jpeg(&src_jpg, 300, 600, 7);

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let engine = Engine::new(2, tmp.path().join("cache"), move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    });

    engine.replace(vec![(src_png.clone(), 200), (src_jpg.clone(), 200)]);
    let ready = wait_for_ready(&engine, 2, Duration::from_secs(5));
    assert_eq!(ready.len(), 2);
    // A worker wakes the window after what it made is ready, not with it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while wakes.load(Ordering::Relaxed) == 0 {
        assert!(Instant::now() < deadline, "no wake for what is ready");
        thread::sleep(Duration::from_millis(5));
    }

    // 200 snaps to 256 bucket: 800x400 -> 256x128 (with alpha), 300x600 -> 128x256.
    assert_eq!(ready[0].0, src_png);
    assert_eq!(ready[0].1, 200);
    let decoded_png = image::open(&ready[0].2).unwrap();
    assert_eq!((decoded_png.width(), decoded_png.height()), (256, 128));
    assert!(decoded_png.color().has_alpha());

    assert_eq!(ready[1].0, src_jpg);
    assert_eq!(ready[1].1, 200);
    let decoded_jpg = image::open(&ready[1].2).unwrap();
    assert_eq!((decoded_jpg.width(), decoded_jpg.height()), (128, 256));
}

#[test]
fn serial_and_parallel_produce_identical_outputs() {
    let tmp = TempDir::new().unwrap();
    let mut demand = Vec::new();
    for i in 0..8u8 {
        let p = tmp.path().join(format!("img-{i}.jpg"));
        write_test_jpeg(&p, 512, 384, i);
        demand.push((p, 128));
    }

    let serial = Engine::new(1, tmp.path().join("cache-serial"), || {});
    serial.replace(demand.clone());
    let serial_ready = wait_for_ready(&serial, demand.len(), Duration::from_secs(5));

    let parallel = Engine::new(4, tmp.path().join("cache-parallel"), || {});
    parallel.replace(demand.clone());
    let parallel_ready = wait_for_ready(&parallel, demand.len(), Duration::from_secs(5));

    assert_eq!(serial_ready.len(), parallel_ready.len());
    for (s, p) in serial_ready.iter().zip(parallel_ready.iter()) {
        assert_eq!(s.0, p.0);
        assert_eq!(s.1, p.1);
        let s_bytes = fs::read(&s.2).unwrap();
        let p_bytes = fs::read(&p.2).unwrap();
        assert_eq!(
            s_bytes, p_bytes,
            "serial vs parallel PNG mismatch for {:?}",
            s.0
        );
    }
}

#[test]
fn deduplication_and_visible_first_priority() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("a.png");
    let b = tmp.path().join("b.png");
    write_test_png(&a, 256, 256, [255, 0, 0, 255]);
    write_test_png(&b, 256, 256, [0, 255, 0, 255]);

    let engine = Engine::new(2, tmp.path().join("cache"), || {});
    // Duplicate entries in the same demand list must decode once and keep first order.
    engine.replace(vec![
        (a.clone(), 128),
        (b.clone(), 128),
        (a.clone(), 128),
        (b.clone(), 128),
    ]);
    let ready = wait_for_ready(&engine, 2, Duration::from_secs(5));
    wait_until_idle(&engine, Duration::from_secs(5));

    assert_eq!(ready.len(), 2);
    assert_eq!(ready[0].0, a);
    assert_eq!(ready[1].0, b);
    assert_eq!(engine.stats().decoded, 2);
}

#[test]
fn rapid_replace_cancels_dropped_demand() {
    let tmp = TempDir::new().unwrap();
    let mut batch1 = Vec::new();
    let mut batch2 = Vec::new();
    for i in 0..12u8 {
        let p1 = tmp.path().join(format!("old-{i}.jpg"));
        write_test_jpeg(&p1, 640, 480, i);
        batch1.push((p1, 256));
    }
    for i in 0..4u8 {
        let p2 = tmp.path().join(format!("new-{i}.jpg"));
        write_test_jpeg(&p2, 320, 240, i + 50);
        batch2.push((p2, 128));
    }

    let engine = Engine::new(2, tmp.path().join("cache"), || {});
    engine.replace(batch1);
    // Immediately replace before batch1 finishes.
    engine.replace(batch2.clone());

    let ready = wait_for_ready(&engine, batch2.len(), Duration::from_secs(5));
    wait_until_idle(&engine, Duration::from_secs(5));

    assert_eq!(ready.len(), batch2.len());
    for (got, (exp_path, exp_size)) in ready.iter().zip(batch2.iter()) {
        assert_eq!(&got.0, exp_path);
        assert_eq!(got.1, *exp_size);
    }
}

#[test]
fn freshness_invalidates_when_source_file_changes() {
    let tmp = TempDir::new().unwrap();
    let img = tmp.path().join("mutable.png");
    write_test_png(&img, 200, 200, [220, 10, 10, 255]);

    let engine = Engine::new(1, tmp.path().join("cache"), || {});
    engine.replace(vec![(img.clone(), 64)]);
    let first = wait_for_ready(&engine, 1, Duration::from_secs(5));
    wait_until_idle(&engine, Duration::from_secs(5));
    let first_cache = first[0].2.clone();
    let first_px = image::open(&first_cache)
        .unwrap()
        .to_rgba8()
        .get_pixel(0, 0)
        .0;
    assert!(first_px[0] > 180 && first_px[2] < 50);

    // Replace source file with a different size & color so FileStamp changes even on coarse mtime FS.
    write_test_png(&img, 240, 200, [10, 20, 230, 255]);
    engine.replace(vec![(img.clone(), 64)]);
    wait_until_idle(&engine, Duration::from_secs(5));

    let second = engine.ready();
    assert_eq!(second.len(), 1);
    assert_ne!(
        second[0].2, first_cache,
        "stale cache path must be invalidated"
    );
    let second_px = image::open(&second[0].2)
        .unwrap()
        .to_rgba8()
        .get_pixel(0, 0)
        .0;
    assert!(second_px[2] > 180 && second_px[0] < 50);
}

#[test]
fn safe_open_rejects_symlinks_directories_corrupt_and_fifos() {
    let tmp = TempDir::new().unwrap();
    let real_img = tmp.path().join("real.png");
    write_test_png(&real_img, 128, 128, [100, 150, 200, 255]);

    let sub_dir = tmp.path().join("folder.png");
    fs::create_dir(&sub_dir).unwrap();

    let corrupt = tmp.path().join("corrupt.png");
    fs::write(&corrupt, b"not a valid png file").unwrap();

    let mut demand = vec![
        (sub_dir.clone(), 64),
        (corrupt.clone(), 64),
        (tmp.path().join("missing.png"), 64),
    ];

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let link = tmp.path().join("link.png");
        symlink(&real_img, &link).unwrap();
        demand.push((link, 64));

        // Create a real FIFO to verify O_NONBLOCK prevents hanging.
        let fifo = tmp.path().join("pipe.png");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        if status.success() {
            demand.push((fifo, 64));
        }
    }

    // Add one valid image at the end to verify workers stay healthy.
    demand.push((real_img.clone(), 64));

    let engine = Engine::new(2, tmp.path().join("cache"), || {});
    engine.replace(demand);
    let ready = wait_for_ready(&engine, 1, Duration::from_secs(5));
    wait_until_idle(&engine, Duration::from_secs(5));

    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].0, real_img);
    let st = engine.stats();
    assert!(st.unsupported + st.failed >= 3);
}

#[test]
fn persistent_private_cache_warm_hit_and_corrupt_recovery() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().join("private-cache");
    let img = tmp.path().join("photo.jpg");
    write_test_jpeg(&img, 400, 300, 3);

    // Cold run populates persistent private cache.
    let cold = Engine::new(1, cache_dir.clone(), || {});
    cold.replace(vec![(img.clone(), 128)]);
    let cold_ready = wait_for_ready(&cold, 1, Duration::from_secs(5));
    wait_until_idle(&cold, Duration::from_secs(5));
    assert_eq!(cold.stats().decoded, 1);
    let cached_file = cold_ready[0].2.clone();
    drop(cold);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let dir_mode = fs::metadata(cache_dir.join("v1"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&cached_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    // Warm run with a fresh Engine hits disk cache with zero decodes.
    let warm = Engine::new(1, cache_dir.clone(), || {});
    warm.replace(vec![(img.clone(), 128)]);
    let warm_ready = wait_for_ready(&warm, 1, Duration::from_secs(5));
    wait_until_idle(&warm, Duration::from_secs(5));
    assert_eq!(warm_ready[0].2, cached_file);
    assert_eq!(warm.stats().cache_hits_disk, 1);
    assert_eq!(warm.stats().decoded, 0);
    drop(warm);

    // Corrupt cached file -> next Engine detects invalid PNG magic and re-decodes cleanly.
    fs::write(&cached_file, b"corrupt").unwrap();
    let healed = Engine::new(1, cache_dir, || {});
    healed.replace(vec![(img.clone(), 128)]);
    let healed_ready = wait_for_ready(&healed, 1, Duration::from_secs(5));
    wait_until_idle(&healed, Duration::from_secs(5));
    assert_eq!(healed.stats().decoded, 1);
    let decoded = image::open(&healed_ready[0].2).unwrap();
    assert_eq!(decoded.width(), 128);
}

#[test]
fn bounded_memory_and_disk_eviction_under_pressure() {
    let tmp = TempDir::new().unwrap();
    let mut demand = Vec::new();
    for i in 0..10u8 {
        let p = tmp.path().join(format!("p-{i}.jpg"));
        write_test_jpeg(&p, 400, 300, i + 10);
        demand.push((p, 128));
    }

    let mut cfg = Config::new(2, tmp.path().join("cache"));
    // Small enough to force memory LRU and disk eviction.
    cfg.max_memory_bytes = 256 * 1024;
    cfg.max_disk_bytes = 24 * 1024;
    let engine = Engine::with_config(cfg, || {});
    engine.replace(demand);
    wait_until_idle(&engine, Duration::from_secs(5));

    let st = engine.stats();
    assert!(
        st.mem_bytes <= 256 * 1024,
        "mem_bytes exceeded cap: {}",
        st.mem_bytes
    );
    assert!(
        st.disk_bytes <= 24 * 1024,
        "disk_bytes exceeded cap: {}",
        st.disk_bytes
    );

    engine.replace(Vec::new());
    engine.clear_cache();
    wait_until_idle(&engine, Duration::from_secs(5));
    assert_eq!(engine.stats().mem_bytes, 0);
    assert_eq!(engine.stats().disk_bytes, 0);
}

#[test]
fn drop_is_nonblocking_with_active_queue() {
    let tmp = TempDir::new().unwrap();
    let mut demand = Vec::new();
    for i in 0..24u8 {
        let p = tmp.path().join(format!("heavy-{i}.jpg"));
        write_test_jpeg(&p, 1024, 768, i);
        demand.push((p, 256));
    }

    let engine = Engine::new(2, tmp.path().join("cache"), || {});
    engine.replace(demand);
    let started = Instant::now();
    drop(engine);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(50),
        "Engine::drop blocked for {elapsed:?}"
    );
}

#[test]
fn serial_vs_parallel_benchmark() {
    let tmp = TempDir::new().unwrap();
    let mut demand = Vec::new();
    for i in 0..24u8 {
        let p = tmp.path().join(format!("bench-{i}.jpg"));
        write_test_jpeg(&p, 1024, 768, i);
        demand.push((p, 256));
    }

    // 1-worker cold run
    let serial_cache = tmp.path().join("bench-serial");
    let serial = Engine::new(1, serial_cache, || {});
    let t0 = Instant::now();
    serial.replace(demand.clone());
    let _ = wait_for_ready(&serial, demand.len(), Duration::from_secs(20));
    let serial_ms = t0.elapsed().as_secs_f64() * 1000.0;
    drop(serial);

    // 4-worker cold run
    let par_cache = tmp.path().join("bench-parallel");
    let parallel = Engine::new(4, par_cache.clone(), || {});
    let t1 = Instant::now();
    parallel.replace(demand.clone());
    let _ = wait_for_ready(&parallel, demand.len(), Duration::from_secs(20));
    let parallel_ms = t1.elapsed().as_secs_f64() * 1000.0;
    drop(parallel);

    // 4-worker warm disk-cache run
    let warm = Engine::new(4, par_cache, || {});
    let t2 = Instant::now();
    warm.replace(demand.clone());
    let _ = wait_for_ready(&warm, demand.len(), Duration::from_secs(10));
    let warm_ms = t2.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(warm.stats().decoded, 0);
    assert_eq!(warm.stats().cache_hits_disk, demand.len() as u64);

    eprintln!(
        "thumbbench (24x 1024x768 JPEG -> 256px): serial={serial_ms:.1}ms, parallel4={parallel_ms:.1}ms ({:.2}x), warm_disk={warm_ms:.1}ms",
        serial_ms / parallel_ms.max(0.01)
    );
}
