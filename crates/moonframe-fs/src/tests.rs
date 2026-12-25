#![allow(clippy::unwrap_used, clippy::expect_used)]

#[cfg(unix)]
use crate::ops::{copy_into, unique_path};
use {
    crate::{
        Provider,
        dir::{SortBy, expand_path, format_size, kind_label, scan},
        listing::{Cache, Options},
        ops::trash_items,
        preview::read_preview,
        workers::{Event, Workers},
    },
    moonframe_core::{Data, SharedList},
    moonframe_providers::{Handle, to_json},
    serde_json::{Value, json},
    std::{fs, path::Path, time::Instant},
    tempfile::tempdir,
};

fn read_directory(path: &Path, show_hidden: bool, sort: SortBy, descending: bool) -> Value {
    let mut cache = Cache::default();
    cache.store(path.into(), Ok(scan(path, || false).unwrap()));
    to_json(
        &cache
            .view(path, &Options {
                show_hidden,
                sort,
                descending,
                ..Options::default()
            })
            .unwrap(),
    )
}

fn rows(snapshot: &Data, path: &Path) -> SharedList {
    let dir = snapshot
        .get("directories")
        .unwrap()
        .get(path.to_str().unwrap())
        .unwrap();
    let Some(Data::VirtualList(list)) = dir.get("entries") else {
        panic!("not virtual")
    };
    list.clone()
}

#[test]
fn lists_folders_first_and_filters_hidden_entries() {
    let dir = tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("Beta")).unwrap();
    fs::create_dir(dir.path().join("Alpha")).unwrap();
    fs::write(dir.path().join("zeta.txt"), "hello").unwrap();
    fs::write(dir.path().join(".secret"), "shh").unwrap();

    let visible = read_directory(dir.path(), false, SortBy::Name, false);
    let names: Vec<&str> = visible["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Alpha", "Beta", "zeta.txt"]);

    let with_hidden = read_directory(dir.path(), true, SortBy::Name, false);
    let hidden_names: Vec<&str> = with_hidden["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(hidden_names, vec!["Alpha", "Beta", ".secret", "zeta.txt"]);
}

#[test]
fn finder_numeric_sort_breaks_equal_values_by_padding() {
    let root = tempdir().unwrap();
    for name in ["file02", "file000", "file2", "file10", "file0", "file002"] {
        fs::write(root.path().join(name), b"").unwrap();
    }
    let rows = read_directory(root.path(), false, SortBy::Name, false);
    let names: Vec<_> = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, [
        "file0", "file000", "file2", "file02", "file002", "file10"
    ]);
}

#[test]
fn sorts_by_size_and_descending() {
    let dir = tempdir().expect("tempdir");
    fs::write(dir.path().join("small.txt"), "a").unwrap();
    fs::write(dir.path().join("large.txt"), "a".repeat(2048)).unwrap();
    fs::write(dir.path().join("medium.txt"), "a".repeat(128)).unwrap();

    let asc = read_directory(dir.path(), false, SortBy::Size, false);
    let asc_names: Vec<&str> = asc["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(asc_names, vec!["small.txt", "medium.txt", "large.txt"]);

    let desc = read_directory(dir.path(), false, SortBy::Size, true);
    let desc_names: Vec<&str> = desc["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(desc_names, vec!["large.txt", "medium.txt", "small.txt"]);
}

#[test]
fn formats_sizes_and_kinds() {
    assert_eq!(format_size(512), "512 B");
    assert_eq!(format_size(2400), "2.4 KB");
    assert_eq!(format_size(1_500_000), "1.5 MB");
    assert_eq!(kind_label(true, false, None), "Folder");
    assert_eq!(kind_label(false, true, Some("txt")), "Alias");
    assert_eq!(kind_label(false, false, Some("luau")), "Luau Script");
}

#[test]
fn reads_text_and_binary_previews() {
    let dir = tempdir().expect("tempdir");
    let text_file = dir.path().join("note.md");
    fs::write(&text_file, "# Hello\nworld").unwrap();
    let preview = read_preview(&text_file).0;
    assert_eq!(preview["preview_kind"], "text");
    assert_eq!(preview["text"], "# Hello\nworld");

    let bin_file = dir.path().join("blob.bin");
    fs::write(&bin_file, [0u8, 1, 2, 3]).unwrap();
    let bin_preview = read_preview(&bin_file).0;
    assert_eq!(bin_preview["preview_kind"], "binary");
    assert!(bin_preview["text"].is_null());
}

#[test]
fn expands_tilde_paths() {
    let home = Path::new("/Users/tester");
    assert_eq!(expand_path("~", home), home);
    assert_eq!(
        expand_path("~/Documents", home),
        Path::new("/Users/tester/Documents")
    );
    assert_eq!(expand_path("/tmp", home), Path::new("/tmp"));
}

#[test]
fn untrusted_mod_cannot_access_paths_or_launch_apps() {
    let dir = tempdir().expect("tempdir");
    let file = dir.path().join("secret.txt");
    fs::write(&file, "top secret").unwrap();

    let mut provider = Provider {
        home: dir.path().to_path_buf(),
        active: dir.path().to_path_buf(),
        ..Provider::default()
    };

    for payload in [
        json!({ "open_dir": dir.path().to_string_lossy() }),
        json!({ "watch": [dir.path().to_string_lossy()] }),
        json!({ "preview": file.to_string_lossy() }),
        json!({ "open": file.to_string_lossy() }),
        json!({ "mkdir": { "name": "Nope" } }),
    ] {
        let err = provider.apply_message("untrusted", &payload).unwrap_err();
        assert!(
            err.contains("not permitted"),
            "expected refusal for {payload}"
        );
    }
}

#[test]
fn provider_message_updates_state() {
    let dir = tempdir().expect("tempdir");
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("a.txt"), "hi").unwrap();

    let mut provider = Provider {
        home: dir.path().to_path_buf(),
        active: dir.path().to_path_buf(),
        ..Provider::default()
    };
    provider.writers.insert("browser".to_owned());

    assert!(
        provider
            .apply_message(
                "browser",
                &json!({
                    "open_dir": sub.to_string_lossy(),
                    "show_hidden": true,
                    "sort": "size",
                    "descending": true,
                }),
            )
            .unwrap()
    );
    assert_eq!(provider.active, sub);
    assert!(provider.show_hidden);
    assert_eq!(provider.sort, SortBy::Size);
    assert!(provider.descending);

    let err = provider
        .apply_message(
            "browser",
            &json!({ "open_dir": sub.join("missing").to_string_lossy() }),
        )
        .unwrap_err();
    assert!(err.contains("not a folder"));
}

#[test]
fn write_operations_and_trash_mutate_safely() {
    let dir = tempdir().expect("tempdir");
    let mut provider = Provider {
        home: dir.path().to_path_buf(),
        active: dir.path().to_path_buf(),
        ..Provider::default()
    };
    provider.writers.insert("browser".to_owned());

    let (tx, rx) = std::sync::mpsc::channel();
    provider.workers = Some(Workers::new(&tx));
    let wait = || {
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
                Event::Transferred(done) => {
                    done.result.unwrap();
                    break;
                },
                Event::Progress(_) => {},
                _ => panic!("unexpected worker event"),
            }
        }
    };
    provider
        .apply_message("browser", &json!({ "mkdir": { "name": "Docs" } }))
        .unwrap();
    wait();
    provider
        .apply_message("browser", &json!({ "mkdir": { "name": "Docs" } }))
        .unwrap();
    wait();
    assert!(dir.path().join("Docs").is_dir());
    assert!(dir.path().join("Docs 2").is_dir());

    provider
        .apply_message(
            "browser",
            &json!({
                "rename": {
                    "path": dir.path().join("Docs 2").to_string_lossy(),
                    "name": "Notes",
                }
            }),
        )
        .unwrap();
    wait();
    assert!(dir.path().join("Notes").is_dir());
    for redo in [false, true] {
        provider
            .apply_message("browser", &json!({"replay":redo}))
            .unwrap();
        wait();
        assert_eq!(dir.path().join("Notes").is_dir(), redo);
        assert_eq!(dir.path().join("Docs 2").is_dir(), !redo);
    }

    let file = dir.path().join("hello.txt");
    fs::write(&file, "hello").unwrap();
    provider
        .apply_message("browser", &json!({ "duplicate": file.to_string_lossy() }))
        .unwrap();
    wait();
    let copy_file = dir.path().join("hello copy.txt");
    assert!(copy_file.is_file());

    provider
        .apply_message(
            "browser",
            &json!({
                "move": {
                    "sources": [copy_file.to_string_lossy()],
                    "dest_dir": dir.path().join("Docs").to_string_lossy(),
                }
            }),
        )
        .unwrap();
    wait();
    assert!(dir.path().join("Docs/hello copy.txt").is_file());
    assert!(!copy_file.exists());

    // Test trash_items against an isolated temp Trash folder so tests never
    // depend on the host's OS or XDG_DATA_HOME.
    let trash_root = dir.path().join("Trash");
    let trash_files = trash_root.join("files");
    trash_items(std::slice::from_ref(&file), &trash_files).unwrap();
    assert!(!file.exists());
    assert!(trash_files.join("hello.txt").is_file());
    #[cfg(target_os = "linux")]
    assert!(trash_root.join("info/hello.txt.trashinfo").is_file());

    // Trashing an ancestor folder of Trash must be refused instead of copying
    // the folder into itself.
    let err = trash_items(std::slice::from_ref(&trash_root), &trash_files).unwrap_err();
    assert!(err.contains("contains Trash"));
}

#[cfg(unix)]
#[test]
fn copy_preserves_private_directory_and_file_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempdir().expect("tempdir");
    let src_dir = dir.path().join("private");
    let dst_root = dir.path().join("dst");
    fs::create_dir(&src_dir).unwrap();
    fs::create_dir(&dst_root).unwrap();
    let secret = src_dir.join("key.txt");
    fs::write(&secret, "secret").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&src_dir, fs::Permissions::from_mode(0o700)).unwrap();

    copy_into(std::slice::from_ref(&src_dir), &dst_root).unwrap();
    let copied_dir = dst_root.join("private");
    let copied_file = copied_dir.join("key.txt");
    assert_eq!(
        fs::metadata(&copied_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&copied_file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn copy_avoids_dangling_symlinks_and_preserves_source_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().expect("tempdir");
    let src_dir = dir.path().join("src");
    let dst_dir = dir.path().join("dst");
    fs::create_dir(&src_dir).unwrap();
    fs::create_dir(&dst_dir).unwrap();

    // Plant a dangling symlink in destination; unique_path must NOT reuse its name.
    let escaped = dir.path().join("escaped.txt");
    let planted = dst_dir.join("report.txt");
    symlink(&escaped, &planted).unwrap();
    assert_eq!(
        unique_path(&dst_dir, "report.txt"),
        dst_dir.join("report 2.txt")
    );

    let src_file = src_dir.join("report.txt");
    fs::write(&src_file, "safe").unwrap();
    copy_into(std::slice::from_ref(&src_file), &dst_dir).unwrap();
    assert!(
        !escaped.exists(),
        "copy must never write through a planted symlink"
    );
    assert!(dst_dir.join("report 2.txt").is_file());

    // Copying a symlink must preserve it as a symlink rather than dereferencing.
    let src_link = src_dir.join("alias.txt");
    symlink(&src_file, &src_link).unwrap();
    copy_into(std::slice::from_ref(&src_link), &dst_dir).unwrap();
    let dst_link = dst_dir.join("alias.txt");
    assert!(
        fs::symlink_metadata(&dst_link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&dst_link).unwrap(), src_file);
}

#[test]
fn three_full_columns_are_virtual_and_filter_does_not_rescan() {
    let dir = tempdir().unwrap();
    let mut p = Provider {
        active: dir.path().into(),
        writers: ["browser".into()].into(),
        ..Provider::default()
    };
    for n in 0..2 {
        p.extra_paths.push(dir.path().join(format!(".child{n}")));
    }
    for path in p.watched_paths() {
        fs::create_dir_all(&path).unwrap();
        for i in 0..450 {
            fs::write(path.join(format!("file-{i}")), "x").unwrap();
        }
        p.cache
            .store(path.clone(), Ok(scan(&path, || false).unwrap()));
    }
    let before = p.snapshot();
    for path in p.watched_paths() {
        assert_eq!(rows(&before, &path).len(), 450);
    }
    let old = rows(&before, dir.path());
    assert_eq!(
        old.get(2).unwrap().get("name").unwrap().as_str(),
        Some("file-2")
    );
    fs::remove_file(dir.path().join("file-449")).unwrap();
    p.apply_message("browser", &json!({"filter":"FILE-449"}))
        .unwrap();
    let filtered = p.snapshot();
    assert_eq!(rows(&filtered, dir.path()).len(), 1);
    assert_eq!(
        rows(&before, &p.extra_paths[0]),
        rows(&filtered, &p.extra_paths[0])
    );
    assert_eq!(old.len(), 450);
}

#[test]
fn cache_reuses_unchanged_rows_and_evicts_inactive_folders() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("note"), "a").unwrap();
    let mut cache = Cache::default();
    let options = Options::default();
    assert!(cache.store(path.into(), Ok(scan(path, || false).unwrap())));
    let original = cache.view(path, &options).unwrap();
    assert!(!cache.store(path.into(), Ok(scan(path, || false).unwrap())));
    for i in 0..32 {
        cache.store(path.join(i.to_string()), Ok(vec![]));
    }
    cache.retain(&[path.into()]);
    assert!(cache.view(&path.join("0"), &options).is_none());
    assert_eq!(cache.view(path, &options).unwrap(), original);
    fs::write(path.join("note"), "longer").unwrap();
    assert!(cache.store(path.into(), Ok(scan(path, || false).unwrap())));
    assert_ne!(cache.view(path, &options).unwrap(), original);
    assert_eq!(
        scan(path, || true).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
}

#[test]
fn stale_results_cannot_replace_navigation_or_preview() {
    let host = Handle::new("fs", Path::new("."), Data::Nil, std::sync::Arc::new(|_| {}));
    let mut p = Provider {
        scanning: Some(2),
        preview_id: 2,
        ..Provider::default()
    };
    p.handle(
        &host,
        Event::Listing(1, "old".into(), Ok(vec![]), "old".into()),
    );
    p.handle(&host, Event::Preview(1, json!({"path":"old"}), None));
    p.handle(&host, Event::Scanned(1));
    assert!(p.last.is_none());
    assert_eq!(p.scanning, Some(2));
    assert!(p.preview.is_none());
}

#[test]
#[ignore = "release benchmark: creates up to 100k local files"]
fn finderbench() {
    let dir = tempdir().unwrap();
    let path = dir.path();
    let (tx, rx) = std::sync::mpsc::channel();
    let host = Handle::new("fs", path, Data::Nil, std::sync::Arc::new(|_| {}));
    let mut p = Provider {
        active: path.into(),
        home: path.into(),
        workers: Some(Workers::new(&tx)),
        writers: ["browser".into()].into(),
        ..Provider::default()
    };
    let mut previous = 0;
    for count in [100, 1000, 10_000, 100_000] {
        for i in previous..count {
            fs::write(path.join(format!("item-{i}.txt")), "hello").unwrap();
        }
        previous = count;
        let start = Instant::now();
        p.cache
            .store(path.into(), Ok(scan(path, || false).unwrap()));
        let list = rows(&p.snapshot(), path);
        let cold = start.elapsed();
        assert_eq!(list.len(), count);
        for mode in ["list", "columns"] {
            let (p50, p95) = crate::ui_tests::selection_times(p.snapshot(), mode);
            eprintln!("{count} files: Luau selection + view, {mode} p50 {p50:?} p95 {p95:?}");
        }
        let start = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(p.snapshot());
        }
        let cached = start.elapsed() / 100;
        let mut samples = vec![];
        for i in 0..32 {
            let msg = json!({"preview":path.join(format!("item-{i}.txt"))});
            let start = Instant::now();
            p.handle(&host, Event::Message("browser".into(), msg));
            p.handle(
                &host,
                rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
            );
            if i >= 2 {
                samples.push(start.elapsed());
            }
            assert_eq!(list, rows(&p.snapshot(), path));
        }
        samples.sort();
        let start = Instant::now();
        p.query = format!("item-{}.txt", count - 1);
        assert_eq!(rows(&p.snapshot(), path).len(), 1);
        let filter = start.elapsed();
        p.query.clear();
        eprintln!(
            "{count} files: scan + sort {cold:?}, cached snapshot {cached:?}, filter {filter:?}, preview p50 {:?} p95 {:?}",
            samples[15], samples[28]
        );
    }
}
