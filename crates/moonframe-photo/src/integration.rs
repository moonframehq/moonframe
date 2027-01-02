//! End-to-end checks on a local catalogue, without a window or photo library.
use {
    super::{
        catalogue::Catalogue,
        files,
        film::{Recipe, Space, Stock},
        library::{self, Library},
        process,
        project::{self, Development, Project},
    },
    image::{Rgb, Rgb32FImage, RgbImage},
    rusqlite::Connection,
    std::{fs, path::PathBuf, sync::atomic::AtomicBool, time::Instant},
};

fn scene() -> Rgb32FImage {
    Rgb32FImage::from_fn(1000, 600, |x, y| {
        Rgb([
            ((x + y) % 100) as f32 / 75.,
            x as f32 / 999.,
            y as f32 / 599.,
        ])
    })
}

#[test]
fn crop_and_loupe_pixels_match_across_tile_boundaries() {
    let cancel = AtomicBool::new(false);
    let image = scene();
    let recipe = Recipe {
        diffusion: 52,
        halo: 65,
        radius: 120,
        seed: 987,
        grain: 100,
        ..Default::default()
    };
    let whole = process::render(&image, recipe, &cancel).unwrap();
    let crop = Recipe {
        crop: [0.18, 0.75, 0.6, 0.2],
        ..recipe
    };
    let part = process::render(&image, crop, &cancel).unwrap();
    assert_eq!(part.dimensions(), (600, 120));
    for (x, y, pixel) in part.enumerate_pixels() {
        let expected = whole.get_pixel(180 + x, 450 + y);
        for c in 0..3 {
            assert!((pixel[c] - expected[c]).abs() < 1e-5);
        }
    }
    assert!(process::render(&image, recipe, &AtomicBool::new(true)).is_err());
}

#[test]
fn metadata_is_opt_in_and_cancellation_does_not_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let src = project::fit(&scene(), 80);
    for space in [Space::Srgb, Space::P3] {
        let recipe = Recipe {
            space,
            ..Default::default()
        };
        let image = process::encode(&src, space);
        let path = tmp.path().join("export.png");
        assert!(files::export(&path, &image, recipe, false, &AtomicBool::new(true)).is_err());
        assert!(!path.exists());
        files::export(
            &path,
            &image,
            recipe,
            space == Space::P3,
            &AtomicBool::new(false),
        )
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        let contains = |key: &[u8]| bytes.windows(key.len()).any(|w| w == key);
        assert_eq!(contains(b"Moonframe Recipe"), space == Space::P3);
        assert_eq!(contains(b"iCCP"), space == Space::P3);
        assert_eq!(contains(b"sRGB"), space == Space::Srgb);
        assert!(!contains(b"eXIf"));
        assert!(files::decode(&bytes, &path).is_ok());
        assert!(files::export(&path, &image, recipe, false, &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn import_relink_backup_and_version_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().canonicalize().unwrap();
    let mut db = Catalogue::open(&state).unwrap();
    let src = state.join("a.jpg");
    RgbImage::from_pixel(20, 18, Rgb([110, 170, 90]))
        .save(&src)
        .unwrap();
    let second = state.join("b.jpg");
    fs::copy(&src, &second).unwrap();
    let files = library::ingest(
        vec![src.clone(), second.clone()],
        &state,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files[0]).unwrap(), fs::read(&src).unwrap());
    let cache = state.join("images");
    let mut p = Project::open(&src, &cache, &db).unwrap();
    let id = p.id.clone();
    db.organize(&id, 4, "alpine, spring", "Trips").unwrap();
    let initial = p.recipe;
    let edit = Recipe {
        stock: Stock::TriX,
        exposure: 0.5,
        ..initial
    };
    for grain in [12, 18, 21] {
        p.develop(
            &cache,
            &mut db,
            Recipe { grain, ..edit },
            Development::Preview { zoomed: false },
        )
        .unwrap();
    }
    assert!(db.recipe(&id).unwrap().is_none());
    p.develop(&cache, &mut db, edit, Development::Commit)
        .unwrap();
    p.history(&cache, &mut db, false).unwrap();
    assert!(p.recipe == initial);
    p.history(&cache, &mut db, true).unwrap();
    assert!(p.recipe == edit);
    p.variant(&cache, &mut db, true).unwrap();
    p.develop(&cache, &mut db, initial, Development::Commit)
        .unwrap();
    p.variant(&cache, &mut db, false).unwrap();
    assert!(p.recipe == edit);
    p.inspect(&cache, [0.5, 0.5]).unwrap();
    assert!(p.snapshot()["loupe"].is_string());
    fs::remove_file(&src).unwrap();
    assert!(files::read(&src).is_err());
    let relinked = Project::open(&second, &cache, &db).unwrap();
    assert_eq!(relinked.notes.rating, 4);
    assert_eq!(relinked.notes.album, "Trips");
    assert!(relinked.recipe == edit);
    db.backup(&state).unwrap();
    let restore = state.join("recovered");
    fs::create_dir(&restore).unwrap();
    fs::copy(state.join("backup.sqlite"), restore.join("photos.sqlite")).unwrap();
    let recovered = Catalogue::open(&restore).unwrap();
    assert!(recovered.recipe(&id).unwrap() == Some(edit));
    assert_eq!(recovered.notes(&id).unwrap().tags, "alpine, spring");
    let external = Connection::open(restore.join("photos.sqlite")).unwrap();
    external
        .execute("UPDATE variants SET recipe=?1", [r#"{"version":99}"#])
        .unwrap();
    let mut readonly = Project::open(&second, &cache, &recovered).unwrap();
    assert_eq!(readonly.snapshot()["readonly"], true);
    assert!(
        readonly
            .develop(&cache, &mut db, initial, Development::Commit)
            .is_err()
    );
    assert!(recovered.recipe(&id).is_err());
    external.pragma_update(None, "user_version", 2).unwrap();
    assert!(Catalogue::open(&restore).is_err());
}

#[test]
fn malformed_recipes_and_symlinks_are_rejected() {
    assert!(serde_json::from_str::<Recipe>(r#"{"path":"/etc/example"}"#).is_err());
    for crop in [[0., 0., 1.1, 1.], [0.6, 0.6, 0.8, 0.8], [0., 0., 0., 0.]] {
        assert!(
            Recipe {
                crop,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let folder = root.join("photos");
        fs::create_dir(&folder).unwrap();
        let target = root.join("private.jpg");
        fs::write(&target, b"private").unwrap();
        std::os::unix::fs::symlink(&target, folder.join("link.jpg")).unwrap();
        assert!(
            library::folder(&folder, &AtomicBool::default())
                .unwrap()
                .is_empty()
        );
        assert!(files::read(&folder.join("link.jpg")).is_err());
    }
}

#[test]
#[ignore = "large folder exercise, creates 20,000 directory entries"]
fn large_library() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let db = Catalogue::open(&root).unwrap();
    let directory = root.join("photos");
    fs::create_dir(&directory).unwrap();
    let original = root.join("sample.png");
    RgbImage::from_pixel(16, 10, Rgb([103, 114, 140]))
        .save(&original)
        .unwrap();
    for i in 0..20_000 {
        let path = directory.join(format!("{i:05}.png"));
        if i % 499 == 0 {
            fs::write(path, b"invalid").unwrap();
        } else {
            fs::hard_link(&original, path).unwrap();
        }
    }
    let start = Instant::now();
    let paths = library::folder(&directory, &AtomicBool::default()).unwrap();
    let mut lib = Library::new(paths, &db, &AtomicBool::default()).unwrap();
    let index = start.elapsed();
    assert_eq!(lib.filter.len(), 20_000);
    let mut last: Option<PathBuf> = None;
    for page in [0, 1, 2, 1000, 1249, 1248, 1249, 0, 1249] {
        lib.page(page);
        assert!(lib.visible().len() <= library::PAGE);
        if let Some(p) = last.take() {
            assert!(!p.exists());
        }
        for i in lib.visible() {
            let item = &mut lib.entries[i];
            match library::thumbnail(&item.path, &root, false) {
                Ok(thumb) => {
                    assert!(thumb.gps.is_none());
                    last = Some(thumb.file.path().to_owned());
                    item.thumb = Some(thumb.file);
                },
                Err(_) => assert_eq!(i % 499, 0),
            }
        }
        assert!(lib.entries.iter().filter(|e| e.thumb.is_some()).count() <= library::PAGE);
    }
    lib.search("00001".into(), 0);
    assert_eq!(lib.visible(), vec![1]);
    eprintln!(
        "20k folder index {index:?}, with reversals and search {:?}",
        start.elapsed()
    );
}

#[test]
fn proposals_are_private_and_require_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut db = Catalogue::open(&root).unwrap();
    let path = root.join("private.png");
    RgbImage::from_pixel(30, 40, Rgb([124, 110, 150]))
        .save(&path)
        .unwrap();
    let mut project = Project::open(&path, &root, &db).unwrap();
    let patch = r#"{"stock":"velvia","push":0.5}"#;
    assert!(project.review(&root, r#"{"source":"secrets"}"#).is_err());
    project.review(&root, patch).unwrap();
    assert!(project.snapshot()["proposal"]["preview"].is_string());
    assert!(db.recipe(&project.id).unwrap().is_none());
    project.decide(&root, &mut db, false).unwrap();
    assert!(db.recipe(&project.id).unwrap().is_none());
    project.review(&root, patch).unwrap();
    project.decide(&root, &mut db, true).unwrap();
    let stored = db.recipe(&project.id).unwrap().unwrap();
    assert!(stored.stock == Stock::Velvia);
    assert_eq!(stored.push, 0.5);
    assert!(project.decide(&root, &mut db, true).is_err());
    let other = "unknown";
    db.record(other, &root.join("other.png"), "0").unwrap();
    let external = Connection::open(root.join("photos.sqlite")).unwrap();
    external
        .execute("INSERT INTO variants VALUES(?1,0,?2)", [
            other,
            r#"{"version":2}"#,
        ])
        .unwrap();
    assert!(
        db.apply([project.id.as_str(), other], Recipe::default())
            .is_err()
    );
    assert!(db.recipe(&project.id).unwrap() == Some(stored));
}

#[test]
#[ignore = "time cold projects, changes, loupe and export on a 1920 by 1080 chart"]
fn benchmark_workflow() {
    use std::time::Duration;

    fn report(label: &str, mut times: Vec<Duration>) {
        times.sort();
        eprintln!(
            "{label}: p50 {:?}, p95 {:?}",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut db = Catalogue::open(&root).unwrap();
    let path = root.join("chart.jpg");
    let image = RgbImage::from_fn(1920, 1080, |x, y| {
        Rgb([
            (x * 255 / 1920) as u8,
            (y * 255 / 1080) as u8,
            ((x + y) % 256) as u8,
        ])
    });
    image.save(&path).unwrap();
    let mut opens = Vec::new();
    let mut changes = Vec::new();
    let mut pans = Vec::new();
    let mut saves = Vec::new();
    for i in 0..20 {
        let start = Instant::now();
        let mut p = Project::open(&path, &root, &db).unwrap();
        opens.push(start.elapsed());
        let recipe = Recipe {
            stock: if i % 2 == 0 {
                Stock::Velvia
            } else {
                Stock::Portra
            },
            ..Default::default()
        };
        let start = Instant::now();
        p.develop(&root, &mut db, recipe, Development::Commit)
            .unwrap();
        changes.push(start.elapsed());
        let start = Instant::now();
        p.inspect(&root, [i as f32 / 20., 0.5]).unwrap();
        pans.push(start.elapsed());
        let start = Instant::now();
        let cancel = AtomicBool::new(false);
        let linear = process::render(&p.source, recipe, &cancel).unwrap();
        let image = process::encode(&linear, recipe.space);
        files::export(
            &root.join(format!("{i}.png")),
            &image,
            recipe,
            false,
            &cancel,
        )
        .unwrap();
        saves.push(start.elapsed());
    }
    report("open incl. decode and swatches", opens);
    report("warm stock switch", changes);
    report("420x320 loupe", pans);
    report("1920x1080 PNG export", saves);
}

#[test]
fn comparison_tracks_the_developed_crop_across_preview_sizes_and_history() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("split.png");
    RgbImage::from_fn(1000, 400, |x, _| {
        if x < 500 {
            Rgb([255, 0, 0])
        } else {
            Rgb([0, 0, 255])
        }
    })
    .save(&path)
    .unwrap();
    let mut db = Catalogue::open(&root).unwrap();
    let mut p = Project::open(&path, &root, &db).unwrap();
    let verify = |p: &Project, size: (u32, u32), channel: usize| {
        let snapshot = p.snapshot();
        let original = PathBuf::from(snapshot["original"].as_str().unwrap());
        let before = image::open(&original).unwrap().into_rgb8();
        assert_eq!(before.dimensions(), size);
        assert_eq!(
            image::image_dimensions(snapshot["preview"].as_str().unwrap()).unwrap(),
            size
        );
        assert!(before.get_pixel(4, 4)[channel] > 245);
        original
    };
    verify(&p, (1000, 400), 0);
    let right = Recipe {
        crop: [0.5, 0., 0.5, 1.],
        ..p.recipe
    };
    p.develop(&root, &mut db, right, Development::Preview {
        zoomed: false,
    })
    .unwrap();
    verify(&p, (240, 192), 2);
    p.develop(&root, &mut db, right, Development::Commit)
        .unwrap();
    let cropped = verify(&p, (500, 400), 2);
    p.develop(
        &root,
        &mut db,
        Recipe {
            exposure: 1.,
            ..right
        },
        Development::Commit,
    )
    .unwrap();
    assert_eq!(cropped, verify(&p, (500, 400), 2));
    p.history(&root, &mut db, false).unwrap();
    p.history(&root, &mut db, false).unwrap();
    verify(&p, (1000, 400), 0);
    p.history(&root, &mut db, true).unwrap();
    verify(&p, (500, 400), 2);
    drop(p);
    let reopened = Project::open(&path, &root, &db).unwrap();
    verify(&reopened, (500, 400), 2);
}
