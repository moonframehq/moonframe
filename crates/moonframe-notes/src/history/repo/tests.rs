#![allow(clippy::unwrap_used)]

use super::*;

/// Trees that each name the one below twice: `levels` small objects that
/// would unfold into 2^levels folders, ending in an empty tree.
fn doubling_trees(repo: &Repository, levels: usize) -> ObjectId {
    let mut below = repo
        .write_object(&Tree {
            entries: Vec::new(),
        })
        .unwrap()
        .detach();
    for _ in 0..levels {
        let mut entries: Vec<tree::Entry> = ["a", "b"]
            .into_iter()
            .map(|name| tree::Entry {
                mode: tree::EntryKind::Tree.into(),
                filename: BString::from(name),
                oid: below,
            })
            .collect();
        entries.sort();
        below = repo.write_object(&Tree { entries }).unwrap().detach();
    }
    below
}

#[test]
fn trees_naming_one_subtree_twice_cannot_stall_a_walk() {
    let temp = tempfile::tempdir().unwrap();
    let repo = gix::init(temp.path()).unwrap();
    let top = doubling_trees(&repo, 40);
    let flattened = flatten_tree(&repo, top).unwrap_err();
    assert!(flattened.to_string().contains("folders"), "{flattened}");
    let diffed = tree_diff(&repo, None, top).unwrap_err();
    assert!(diffed.to_string().contains("folders"), "{diffed}");
    // A small one still walks.
    let small = doubling_trees(&repo, 6);
    assert!(flatten_tree(&repo, small).unwrap().is_empty());
    assert!(tree_diff(&repo, None, small).unwrap().is_empty());
}

#[test]
fn a_git_with_endless_loose_refs_is_refused_quickly() {
    let temp = tempfile::tempdir().unwrap();
    let repo = gix::init(temp.path()).unwrap();
    assert!(crate::history::trust::check_quickly(temp.path(), &repo).is_ok());
    let tags = temp.path().join(".git/refs/tags");
    for n in 0..10_001 {
        fs::write(tags.join(format!("t{n}")), "").unwrap();
    }
    let refused = crate::history::trust::check_quickly(temp.path(), &repo).unwrap_err();
    assert!(refused.to_string().contains("refs"), "{refused}");
}

#[test]
fn a_git_with_endless_files_is_refused_at_open() {
    let temp = tempfile::tempdir().unwrap();
    let repo = gix::init(temp.path()).unwrap();
    assert!(crate::history::trust::check_location(temp.path(), &repo).is_ok());
    let objects = temp.path().join(".git/objects/ab");
    fs::create_dir_all(&objects).unwrap();
    for n in 0..5_001 {
        fs::write(objects.join(format!("{n:038}")), "").unwrap();
    }
    let refused = crate::history::trust::check_location(temp.path(), &repo).unwrap_err();
    assert!(refused.to_string().contains("files"), "{refused}");
}

#[test]
fn a_folder_named_many_times_cannot_flood_a_diff() {
    let temp = tempfile::tempdir().unwrap();
    let repo = gix::init(temp.path()).unwrap();
    let blob = repo.write_blob(b"x").unwrap().detach();
    let entries = |count: usize, mode: tree::EntryMode, oid: ObjectId| {
        let mut entries: Vec<tree::Entry> = (0..count)
            .map(|n| tree::Entry {
                mode,
                filename: BString::from(format!("e{n:04}")),
                oid,
            })
            .collect();
        entries.sort();
        Tree { entries }
    };
    let folder = repo
        .write_object(entries(300, tree::EntryKind::Blob.into(), blob))
        .unwrap()
        .detach();
    let top = repo
        .write_object(entries(1_000, tree::EntryKind::Tree.into(), folder))
        .unwrap()
        .detach();
    let refused = tree_diff(&repo, None, top).unwrap_err();
    assert!(refused.to_string().contains("files"), "{refused}");
}
