#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::*,
    crate::listing::{Cache, Options},
    std::{cell::RefCell, fs},
    tempfile::tempdir,
};

fn populate(n: usize) -> tempfile::TempDir {
    let d = tempdir().unwrap();
    for i in 0..n {
        fs::write(d.path().join(format!("f{i}.txt")), "x").unwrap();
    }
    d
}

#[test]
fn small_folders_emit_nothing_and_are_complete() {
    let d = populate(10);
    let seen = RefCell::new(0);
    let (rows, stats) = discover(d.path(), || false, |_, _| *seen.borrow_mut() += 1).unwrap();
    assert_eq!((*seen.borrow(), rows.len(), stats.entries), (0, 10, 10));
    assert!(rows.iter().all(|e| !e.provisional && e.size == Some(1)));
}

#[test]
fn large_folders_emit_provisional_then_progress_with_stable_ids() {
    let d = populate(FIRST_BATCH * 2 + 5);
    let snaps = RefCell::new(Vec::new());
    let (rows, _) = discover(d.path(), || false, |r, _| snaps.borrow_mut().push(r)).unwrap();
    let snaps = snaps.into_inner();
    assert!(snaps.len() >= 2);
    assert!(snaps[0].iter().all(|e| e.provisional && e.size.is_none()));
    assert!(snaps[1].iter().any(|e| !e.provisional));
    assert!(rows.iter().all(|e| !e.provisional));
    // On Windows volumes without `FileIdBothDirectoryInfo`, phase one falls
    // back to `fs::read_dir` with ID 0 while phase two still fills identities.
    let windows_fallback = cfg!(windows) && snaps[0].iter().all(|e| e.id == 0);
    for snapshot in snaps {
        assert_eq!(snapshot.len(), rows.len());
        for (partial, complete) in snapshot.iter().zip(&rows) {
            assert_eq!(partial.path, complete.path);
            if windows_fallback && partial.provisional {
                assert_eq!(partial.id, 0);
            } else {
                assert_eq!(partial.id, complete.id);
            }
        }
    }
    #[cfg(unix)]
    assert!(rows.iter().all(|e| e.id != 0));
    #[cfg(windows)]
    if !windows_fallback {
        assert!(rows.iter().all(|e| e.id != 0));
    }
}

#[test]
fn read_dir_fallback_populates_provisional_rows_and_completes() {
    let d = populate(3);
    let mut rows = read_dir_fallback(d.path(), || false).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|e| e.provisional && e.size.is_none()));
    #[cfg(windows)]
    assert!(rows.iter().all(|e| e.id == 0));
    for row in &mut rows {
        complete(row, None);
    }
    assert!(rows.iter().all(|e| !e.provisional && e.size == Some(1)));
    assert!(discover(&d.path().join("f0.txt"), || false, |_, _| {}).is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn identity_survives_rename_and_rewrite() {
    let d = populate(1);
    let before = discover(d.path(), || false, |_, _| {}).unwrap().0[0].id;
    fs::rename(d.path().join("f0.txt"), d.path().join("renamed.txt")).unwrap();
    fs::write(d.path().join("renamed.txt"), "longer").unwrap();
    let after = discover(d.path(), || false, |_, _| {}).unwrap().0;
    assert_eq!(after[0].name, "renamed.txt");
    assert_eq!(after[0].id, before);
    assert_ne!(before, 0);
}

#[test]
fn partial_never_clobbers_complete_and_final_clears_partial() {
    let d = populate(3);
    let path = d.path().to_path_buf();
    let rows = discover(&path, || false, |_, _| {}).unwrap().0;
    let mut cache = Cache::default();
    assert!(cache.store_partial(path.clone(), rows.clone()));
    let options = Options::default();
    assert_eq!(
        cache.view(&path, &options).unwrap().get("partial"),
        Some(&true.into())
    );
    assert!(
        cache.store(path.clone(), Ok(rows.clone())),
        "final replaces partial"
    );
    assert_eq!(
        cache.view(&path, &options).unwrap().get("partial"),
        Some(&false.into())
    );
    assert!(!cache.store_partial(path, Vec::new()));
}

#[test]
fn cancellation_interrupts() {
    let d = populate(3);
    let e = discover(d.path(), || true, |_, _| {}).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::Interrupted);
}

#[cfg(any(unix, windows))]
#[test]
fn hard_links_have_distinct_selection_tokens() {
    let d = populate(1);
    fs::hard_link(d.path().join("f0.txt"), d.path().join("alias")).unwrap();
    let rows = discover(d.path(), || false, |_, _| {}).unwrap().0;
    assert_ne!(rows[0].id, 0);
    assert_eq!(rows[0].id, rows[1].id);
    if rows[0].born != 0 {
        assert_ne!(rows[0].born, rows[1].born);
    }
}
