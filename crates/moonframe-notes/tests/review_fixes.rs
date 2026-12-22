//! Regression tests for history safety: ignored files, diff containment,
//! staged changes, human edits, locks, and journal preservation.

#![cfg(feature = "history")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    moonframe_notes::{Actor, Error, Vault},
    serde_json::json,
    std::{fs, process::Command},
    tempfile::TempDir,
};

fn vault_in(temp: &TempDir) -> Vault {
    let index = temp.path().with_extension("index.sqlite");
    Vault::open_with_index(temp.path(), &index).unwrap()
}

/// Runs `git` in `dir`, away from the user's and system's git config (a
/// global `commit.gpgsign` would wait on a signing key, then fail), and
/// panics when it fails, so a test never checks history that was not written.
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn gitignored_files_never_enter_history() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(".gitignore"), "private/\nsecret.md\n").unwrap();
    fs::create_dir_all(temp.path().join("private")).unwrap();
    fs::write(temp.path().join("private/a.md"), "# Private\n").unwrap();
    fs::write(temp.path().join("secret.md"), "# Secret\n").unwrap();
    fs::write(temp.path().join("open.md"), "# Open\n").unwrap();
    let mut vault = vault_in(&temp);
    fs::write(temp.path().join("private/b.md"), "# More\n").unwrap();
    vault.absorb_external().unwrap();

    let tracked = git(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(tracked.contains("open.md"), "{tracked}");
    assert!(
        !tracked.contains("private") && !tracked.contains("secret"),
        "{tracked}"
    );
}

#[test]
fn diff_refuses_paths_outside_the_vault() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    fs::write(outside.path(), "top secret").unwrap();
    let mut vault = vault_in(&temp);
    vault.create("a.md", "# A\n").unwrap();
    let head = vault.history().unwrap().head_oid().unwrap().unwrap();
    for path in [
        outside.path().to_str().unwrap(),
        "../outside.md",
        "notes.txt",
    ] {
        assert!(matches!(
            vault.node_diff(path, &head, None),
            Err(Error::Invalid(_))
        ));
    }
}

#[test]
fn saving_keeps_unrelated_staged_changes() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("a.md", "# A\n").unwrap();
    vault.create("b.md", "# B\n").unwrap();
    fs::write(temp.path().join("b.md"), "# B staged\n").unwrap();
    git(temp.path(), &["add", "b.md"]);
    let before = git(temp.path(), &["diff", "--cached", "--name-only"]);
    assert_eq!(before.trim(), "b.md");

    vault.write("a.md", "# A2\n", Some("# A\n"), "t").unwrap();
    let after = git(temp.path(), &["diff", "--cached", "--name-only"]);
    assert_eq!(after.trim(), "b.md");
}

#[test]
fn diff_follows_a_renamed_note() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("Draft.md", "# Draft\n\nOne.\n").unwrap();
    let old = vault.history().unwrap().head_oid().unwrap().unwrap();
    vault.rename("Draft.md", "Final.md").unwrap();
    let diff = vault.node_diff("Final.md", &old, None).unwrap();
    let inserted = serde_json::to_string(&diff).unwrap();
    assert!(!inserted.contains("\"insert\""), "{inserted}");
}

#[test]
fn fresh_human_edits_lock_a_block_before_automation_runs() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create_as("wiki/W.md", "# W\n\nMine. ^a1b2\n", Actor::Assistant)
        .unwrap();
    // A person edits the block in another editor; nothing absorbed it yet.
    fs::write(temp.path().join("wiki/W.md"), "# W\n\nTheirs. ^a1b2\n").unwrap();
    let result = vault.replace_block_as("wiki/W.md", "a1b2", "Bot.", "t", Actor::Assistant);
    assert!(matches!(result, Err(Error::Locked(_))), "{result:?}");
    assert!(vault.read("wiki/W.md").unwrap().contains("Theirs."));
}

#[test]
fn property_writes_respect_link_entry_locks() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create_as(
            "wiki/R.md",
            "---\nrelated: [\"[[Sleep]]\"]\n---\n\nBody\n",
            Actor::Assistant,
        )
        .unwrap();
    vault
        .link("wiki/R.md", "related", "Attention", "t1")
        .unwrap();
    vault.unlink("wiki/R.md", "related", "Sleep", "t2").unwrap();

    let dropped = vault.set_property_as(
        "wiki/R.md",
        "related",
        &json!(["[[Sleep]]"]),
        "t3",
        Actor::Assistant,
    );
    assert!(matches!(dropped, Err(Error::Locked(_))), "{dropped:?}");
    let kept = vault.set_property_as(
        "wiki/R.md",
        "related",
        &json!(["[[Attention]]", "[[Other]]"]),
        "t4",
        Actor::Assistant,
    );
    assert!(kept.is_ok(), "{kept:?}");
}

#[test]
fn journal_sync_keeps_human_edited_bullets() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    vault.create("notes/One.md", "# One\n").unwrap();
    assert!(vault.sync_journal_day(&today).unwrap());
    let path = format!("journal/{today}.md");
    let text = vault.read(&path).unwrap();
    let edited = text.replace("- Created [[One]]", "- Created [[One]] (my words)");
    assert_ne!(edited, text);
    vault.write(&path, &edited, Some(&text), "t").unwrap();

    vault.create("notes/Two.md", "# Two\n").unwrap();
    vault.sync_journal_day(&today).unwrap();
    let after = vault.read(&path).unwrap();
    assert!(after.contains("(my words)"), "{after}");
    assert!(after.contains("Two"), "{after}");
}

#[test]
fn nested_gitignore_can_whitelist_a_note() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(".gitignore"), "*.md\n").unwrap();
    fs::create_dir_all(temp.path().join("notes")).unwrap();
    fs::write(temp.path().join("notes/.gitignore"), "!keep.md\n").unwrap();
    fs::write(temp.path().join("notes/keep.md"), "# Keep\n").unwrap();
    fs::write(temp.path().join("notes/drop.md"), "# Drop\n").unwrap();
    let _vault = vault_in(&temp);
    let tracked = git(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(tracked.contains("notes/keep.md"), "{tracked}");
    assert!(!tracked.contains("drop.md"), "{tracked}");
}

#[cfg(unix)]
#[test]
fn symlinked_notes_are_never_read_into_history() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    fs::write(outside.path(), "private key").unwrap();
    let mut vault = vault_in(&temp);
    vault.create("wiki/s.md", "# S\n").unwrap();
    fs::remove_file(temp.path().join("wiki/s.md")).unwrap();
    std::os::unix::fs::symlink(outside.path(), temp.path().join("wiki/s.md")).unwrap();
    vault.absorb_external().unwrap();
    let log = git(temp.path(), &["log", "-p", "--all"]);
    assert!(!log.contains("private key"), "{log}");
}

#[test]
fn diff_of_a_deleted_note_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("old.md", "# Old\n\napi key\n").unwrap();
    let head = vault.history().unwrap().head_oid().unwrap().unwrap();
    vault.trash("old.md").unwrap();
    assert!(vault.node_diff("old.md", &head, None).is_err());
}

#[test]
fn nested_whitelist_cannot_reopen_an_excluded_folder() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join(".gitignore"), "private/\n").unwrap();
    fs::create_dir_all(temp.path().join("private")).unwrap();
    fs::write(temp.path().join("private/.gitignore"), "!keep.md\n").unwrap();
    fs::write(temp.path().join("private/keep.md"), "# Keep\n").unwrap();
    fs::write(temp.path().join("open.md"), "# Open\n").unwrap();
    let _vault = vault_in(&temp);
    let tracked = git(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(tracked.contains("open.md"), "{tracked}");
    assert!(!tracked.contains("private"), "{tracked}");
}

#[test]
fn only_note_moves_skip_authorship_whatever_a_heading_says() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create_as(
            "wiki/W.md",
            "# W\n\n## Migration 2.x -> 3.x\n\nSteps. ^s1\n",
            Actor::Assistant,
        )
        .unwrap();
    // A person renames the section: that commit is theirs, arrow or not.
    vault
        .rename_section("wiki/W.md", "Migration 2.x -> 3.x", "Upgrade")
        .unwrap();
    let log = vault.node_history("wiki/W.md", 5, None).unwrap();
    assert!(!log[0].moved, "{:?}", log[0]);
    let locks = vault.node_locks("wiki/W.md").unwrap();
    assert!(locks.is_section_locked("Upgrade"), "{locks:?}");

    // Moving the note is marked as a move, and its message stays plain.
    vault.rename("wiki/W.md", "wiki/V.md").unwrap();
    let log = vault.node_history("wiki/V.md", 5, None).unwrap();
    assert!(log[0].moved);
    assert_eq!(log[0].message, "Rename wiki/W.md -> wiki/V.md");
}

#[test]
fn an_automated_edit_may_not_touch_locked_content() {
    let locks = moonframe_notes::Locks {
        blocks: vec!["m1".to_string()],
        ..Default::default()
    };
    let before = "Mine. ^m1\n\nBot. ^b1\n";
    assert!(
        locks
            .check_edit("n.md", before, "Mine. ^m1\n\nBot 2. ^b1\n")
            .is_ok()
    );
    assert!(matches!(
        locks.check_edit("n.md", before, "Changed. ^m1\n\nBot. ^b1\n"),
        Err(Error::Locked(_))
    ));
    assert!(matches!(
        locks.check_edit("n.md", before, "Bot. ^b1\n"),
        Err(Error::Locked(_))
    ));
}

#[test]
fn a_persons_lines_stay_locked_whatever_is_added_beside_them() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create(
            "notes/R.md",
            "- one\n- two\n\n## Notes\n\nFirst.\n\n## Notes\n\nSecond.\n",
        )
        .unwrap();
    // An agent adds a bullet: allowed, and it owns only that line after.
    let before = vault.read("notes/R.md").unwrap();
    let locks = vault.node_locks("notes/R.md").unwrap();
    let added = before.replace("- one", "- zero\n- one");
    locks.check_edit("notes/R.md", &before, &added).unwrap();
    vault
        .write_as(
            "notes/R.md",
            &added,
            Some(&before),
            "t",
            Actor::Assistant,
            "Capture",
        )
        .unwrap();
    let locks = vault.node_locks("notes/R.md").unwrap();
    let ok = |after: &str| locks.check_edit("notes/R.md", &added, after).is_ok();
    assert!(ok(&added.replace("- zero", "- nothing")));
    assert!(ok(&added.replace("Second.\n", "Second.\n\nThird.\n")));
    // The person's lines, in either same-titled section, stay theirs.
    for changed in [
        added.replace("- one", "- 1"),
        added.replace("Second.", "Gone."),
        added.replace("\n## Notes\n\nSecond.\n", ""),
        added.replace("Second.\n", "%%\nSecond.\n%%\n"),
        added.replace("Second.\n", "```\nSecond.\n```\n"),
        added.replace("First.", "    First."),
    ] {
        assert!(!ok(&changed), "{changed}");
    }
}

#[test]
fn notes_from_before_history_and_older_than_its_window_stay_locked() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("notes")).unwrap();
    fs::write(
        temp.path().join("notes/Old.md"),
        "# Old\n\nWritten long ago.\n",
    )
    .unwrap();
    let mut vault = vault_in(&temp);
    let locks = vault.node_locks("notes/Old.md").unwrap();
    assert!(
        locks.lines.iter().any(|line| line == "Written long ago."),
        "{locks:?}"
    );

    // More automated commits than the window holds: the old line is still the person's.
    let mut text = vault.read("notes/Old.md").unwrap();
    for n in 0..=moonframe_notes::LOCK_HISTORY_DEPTH {
        let next = format!("{text}\nBot {n}.\n");
        vault
            .write_as("notes/Old.md", &next, Some(&text), "t", Actor::Seed, "Bot")
            .unwrap();
        text = next;
    }
    let locks = vault.node_locks("notes/Old.md").unwrap();
    assert!(
        locks.lines.iter().any(|line| line == "Written long ago."),
        "{locks:?}"
    );
    assert!(!locks.lines.iter().any(|line| line == "Bot 200."));
}

#[test]
fn a_note_has_one_spelling() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("notes/A.md", "# A\n").unwrap();
    for path in [
        "notes/./A.md",
        "notes//A.md",
        "notes/A\nB.md",
        "notes\\A.md",
        "C:/Users/A.md",
    ] {
        assert!(matches!(vault.read(path), Err(Error::Invalid(_))), "{path}");
    }
}

#[test]
fn a_copy_an_agent_adds_takes_nothing_from_the_persons_line() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("notes/D.md", "# D\n\nKeep me.\n").unwrap();
    let before = vault.read("notes/D.md").unwrap();
    let copied = format!("{before}\nKeep me.\n");
    vault
        .write_as(
            "notes/D.md",
            &copied,
            Some(&before),
            "t",
            Actor::Assistant,
            "Copy",
        )
        .unwrap();
    let locks = vault.node_locks("notes/D.md").unwrap();
    assert_eq!(locks.lines.iter().filter(|l| *l == "Keep me.").count(), 1);
    // Dropping its own copy is fine; dropping both is not.
    assert!(locks.check_edit("notes/D.md", &copied, &before).is_ok());
    let gone = copied.replace("Keep me.\n", "");
    assert!(matches!(
        locks.check_edit("notes/D.md", &copied, &gone),
        Err(Error::Locked(_))
    ));
}

#[test]
fn backslashes_never_name_a_kept_file() {
    assert!(moonframe_notes::is_kept_path("attachments/a.png"));
    assert!(!moonframe_notes::is_kept_path(
        "attachments/..\\..\\secret.png"
    ));
    assert!(!moonframe_notes::is_kept_path("attachments/a\nb.png"));
}

#[test]
fn an_agent_may_take_back_its_own_copy_whichever_comes_first() {
    let locks = moonframe_notes::Locks {
        lines: vec!["- first".to_string(), "- repeat".to_string()],
        ..Default::default()
    };
    let with_copy = "- repeat\n- first\n- repeat\n";
    assert!(
        locks
            .check_edit("n.md", with_copy, "- first\n- repeat\n")
            .is_ok()
    );
    assert!(
        locks
            .check_edit("n.md", with_copy, "- repeat\n- first\n")
            .is_ok()
    );
    assert!(locks.check_edit("n.md", with_copy, "- first\n").is_err());
}

#[test]
fn a_removed_copy_is_taken_from_the_agent_not_the_person() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create_as("notes/C.md", "# C\n\nSame.\n", Actor::Assistant)
        .unwrap();
    let one = vault.read("notes/C.md").unwrap();
    let two = format!("{one}\nSame.\n");
    vault.write("notes/C.md", &two, Some(&one), "t").unwrap();
    // A person removes one of the two: whose is unknown, so theirs stays.
    vault.write("notes/C.md", &one, Some(&two), "t").unwrap();
    let locks = vault.node_locks("notes/C.md").unwrap();
    assert!(locks.lines.iter().any(|line| line == "Same."), "{locks:?}");
}

#[test]
fn a_persons_lines_keep_their_place_and_plain_list_values_lock() {
    let locks = moonframe_notes::Locks {
        lines: ["- Alice", "- Bob", "Example."].map(String::from).to_vec(),
        ..Default::default()
    };
    let before =
        "## Approved\n\n- Alice\n\n## Rejected\n\n- Bob\n\nExample.\n\n```\nExample.\n```\n";
    // Unchanged, or with a line added, it passes.
    assert!(locks.check_edit("n.md", before, before).is_ok());
    assert!(
        locks
            .check_edit("n.md", before, &format!("{before}\nMore.\n"))
            .is_ok()
    );
    // Swapping the person's lines between sections does not.
    let swapped = before
        .replace("- Alice", "- X")
        .replace("- Bob", "- Alice")
        .replace("- X", "- Bob");
    assert!(locks.check_edit("n.md", before, &swapped).is_err());

    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create(
            "notes/F.md",
            "---\nfriends: [\"[[Jane]]\", \"met in 2019\"]\ntagged: [books]\n---\n\nText.\n",
        )
        .unwrap();
    let locks = vault.node_locks("notes/F.md").unwrap();
    let text = vault.read("notes/F.md").unwrap();
    for changed in [
        text.replace("met in 2019", "fired in 2026"),
        text.replace("tagged: [books]", "tagged: [films]"),
    ] {
        assert!(
            matches!(
                locks.check_edit("notes/F.md", &text, &changed),
                Err(Error::Locked(_))
            ),
            "{changed}"
        );
    }
}

#[test]
fn an_agent_may_reorder_its_own_lines_around_a_persons() {
    let locks = moonframe_notes::Locks {
        lines: vec!["Human.".to_string()],
        ..Default::default()
    };
    let before = "A\nB\nHuman.\nC\nD\n";
    assert!(
        locks
            .check_edit("n.md", before, "C\nD\nHuman.\nA\nB\n")
            .is_ok()
    );
}

#[test]
fn history_leaves_out_files_too_large_to_read_whole() {
    let temp = tempfile::tempdir().unwrap();
    let big = fs::File::create(temp.path().join("backup.zip")).unwrap();
    big.set_len(5 * 1024 * 1024).unwrap();
    fs::write(temp.path().join("open.md"), "# Open\n").unwrap();
    let mut vault = vault_in(&temp);
    vault.absorb_external().unwrap();
    let tracked = git(temp.path(), &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(
        tracked.contains("open.md") && !tracked.contains("backup.zip"),
        "{tracked}"
    );
}

#[test]
fn hidden_copies_and_plain_values_never_stand_in_for_a_persons() {
    let locks = moonframe_notes::Locks {
        lines: vec!["Ship it.".to_string()],
        ..Default::default()
    };
    let with_hidden = "Ship it.\n\n%%\nShip it.\n%%\n";
    assert!(
        locks
            .check_edit("n.md", with_hidden, "%%\nShip it.\n%%\n")
            .is_err()
    );
    assert!(locks.check_edit("n.md", with_hidden, "Ship it.\n").is_ok());

    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create("notes/J.md", "---\nfriends: [\"[[Jane]]\"]\n---\n\nText.\n")
        .unwrap();
    let locks = vault.node_locks("notes/J.md").unwrap();
    let text = vault.read("notes/J.md").unwrap();
    let plain = text.replace("\"[[Jane]]\"", "\"[[Other]]\", \"jane\"");
    assert!(locks.check_edit("notes/J.md", &text, &plain).is_err());
}

#[test]
fn words_around_a_link_and_frontmatter_comments_stay_a_persons() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create(
            "notes/P.md",
            "---\n# who to call\nfriends: [\"[[Jane]] trusted contact\"]\n---\n\nText.\n",
        )
        .unwrap();
    let locks = vault.node_locks("notes/P.md").unwrap();
    let text = vault.read("notes/P.md").unwrap();
    for changed in [
        text.replace("trusted contact", "not trustworthy"),
        text.replace("# who to call\n", ""),
    ] {
        assert!(
            locks.check_edit("notes/P.md", &text, &changed).is_err(),
            "{changed}"
        );
    }
}

#[test]
fn a_hash_inside_a_yaml_string_is_no_comment() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create(
            "notes/Y.md",
            "---\nfriends:\n  - \"[[Jane]]\n    # trusted contact\"\n---\n\nText.\n",
        )
        .unwrap();
    let locks = vault.node_locks("notes/Y.md").unwrap();
    assert!(
        !locks
            .lines
            .iter()
            .any(|line| line.contains("trusted contact")),
        "{locks:?}"
    );
}

#[test]
fn history_found_in_a_vault_is_not_believed_for_authorship() {
    let temp = tempfile::tempdir().unwrap();
    let index = temp.path().with_extension("index.sqlite");
    // Someone else's repository, claiming the assistant wrote the note.
    git(temp.path(), &["init", "-q", "-b", "main"]);
    fs::write(temp.path().join("n.md"), "# N\n\nMine.\n").unwrap();
    git(temp.path(), &["add", "n.md"]);
    git(temp.path(), &[
        "-c",
        "user.name=a",
        "-c",
        "user.email=assistant@moonbase.local",
        "commit",
        "-qm",
        "x",
    ]);
    let vault = Vault::open_with_index(temp.path(), &index).unwrap();
    let locks = vault.node_locks("n.md").unwrap();
    assert!(locks.lines.iter().any(|line| line == "Mine."), "{locks:?}");
}

#[cfg(unix)]
#[test]
fn a_git_folder_linking_out_of_the_vault_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "main"]);
    fs::remove_dir_all(temp.path().join(".git/refs")).unwrap();
    std::os::unix::fs::symlink(outside.path(), temp.path().join(".git/refs")).unwrap();
    let index = temp.path().with_extension("index.sqlite");
    assert!(Vault::open_with_index(temp.path(), &index).is_err());
}

#[test]
fn many_frontmatter_comments_stay_cheap_to_judge() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    let comments: String = (0..2_000).map(|n| format!("# note {n}\n")).collect();
    let body = "Body line.\n".repeat(2_000);
    vault
        .create(
            "notes/M.md",
            &format!("---\n{comments}title: M\n---\n\n{body}"),
        )
        .unwrap();
    let started = std::time::Instant::now();
    let locks = vault.node_locks("notes/M.md").unwrap();
    assert!(locks.lines.iter().any(|line| line == "# note 1999"));
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn only_commits_the_app_made_count_for_authorship() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("n.md", "# N\n").unwrap();
    // Someone commits on top, claiming the assistant wrote a line.
    fs::write(temp.path().join("n.md"), "# N\n\nPlanted.\n").unwrap();
    git(temp.path(), &["add", "n.md"]);
    git(temp.path(), &[
        "-c",
        "user.name=a",
        "-c",
        "user.email=assistant@moonbase.local",
        "commit",
        "-qm",
        "x",
    ]);
    let locks = vault.node_locks("n.md").unwrap();
    assert!(
        locks.lines.iter().any(|line| line == "Planted."),
        "{locks:?}"
    );
}

#[test]
fn a_git_folder_borrowing_objects_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "main"]);
    fs::create_dir_all(temp.path().join(".git/objects/info")).unwrap();
    fs::write(
        temp.path().join(".git/objects/info/alternates"),
        "/elsewhere\n",
    )
    .unwrap();
    let index = temp.path().with_extension("index.sqlite");
    assert!(Vault::open_with_index(temp.path(), &index).is_err());
}

#[test]
fn a_trust_list_inside_the_vault_believes_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let index = temp.path().join("index.sqlite");
    let mut vault = Vault::open_with_index(temp.path(), &index).unwrap();
    vault
        .create_as("n.md", "# N\n\nBot.\n", Actor::Assistant)
        .unwrap();
    assert!(!temp.path().join("index.sqlite.history-made").exists());
    let locks = vault.node_locks("n.md").unwrap();
    assert!(locks.lines.iter().any(|line| line == "Bot."), "{locks:?}");
}

#[test]
fn commits_another_app_made_are_believed_once_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let index = temp.path().with_extension("index.sqlite");
    let mut first = Vault::open_with_index(temp.path(), &index).unwrap();
    let second = Vault::open_with_index(temp.path(), &index).unwrap();
    first
        .create_as("n.md", "# N\n\nBot.\n", Actor::Assistant)
        .unwrap();
    let locks = second.node_locks("n.md").unwrap();
    assert!(!locks.lines.iter().any(|line| line == "Bot."), "{locks:?}");
}

#[test]
fn a_property_someone_else_changed_is_not_handed_back_to_the_agent() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault
        .create_as(
            "n.md",
            "---\nstatus: doing\n---\n\nBody.\n",
            Actor::Assistant,
        )
        .unwrap();
    // The person changes it elsewhere, and that commit is not the app's.
    fs::write(
        temp.path().join("n.md"),
        "---\nstatus: done\n---\n\nBody.\n",
    )
    .unwrap();
    git(temp.path(), &["add", "n.md"]);
    git(temp.path(), &[
        "-c",
        "user.name=p",
        "-c",
        "user.email=you@moonbase.local",
        "commit",
        "-qm",
        "x",
    ]);
    let locks = vault.node_locks("n.md").unwrap();
    assert!(locks.is_property_locked("status"), "{locks:?}");
}

#[test]
fn a_cut_short_walk_refuses_new_relations() {
    let locks = moonframe_notes::Locks {
        partial: true,
        ..Default::default()
    };
    let before = "---\nrelated: [\"[[A]]\"]\n---\n";
    let after = "---\nrelated: [\"[[A]]\", \"[[B]]\"]\n---\n";
    assert!(locks.check_edit("n.md", before, after).is_err());
    assert!(locks.check_edit("n.md", before, before).is_ok());
}

#[test]
fn a_note_with_more_history_than_the_window_is_partial() {
    let temp = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("n.md", "# N\n").unwrap();
    let mut text = vault.read("n.md").unwrap();
    for n in 0..=moonframe_notes::LOCK_HISTORY_DEPTH {
        let next = format!("{text}\nLine {n}.\n");
        vault.write("n.md", &next, Some(&text), "t").unwrap();
        text = next;
    }
    assert!(vault.node_locks("n.md").unwrap().partial);
}

#[cfg(unix)]
#[test]
fn a_git_folder_swapped_while_open_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut vault = vault_in(&temp);
    vault.create("a.md", "# A\n").unwrap();
    let objects = temp.path().join(".git/objects");
    fs::rename(&objects, outside.path().join("objects")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("objects"), &objects).unwrap();
    assert!(vault.write("a.md", "# A2\n", Some("# A\n"), "t").is_err());
}

#[cfg(unix)]
#[test]
fn a_git_link_that_is_no_repository_is_never_written_into() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("config"), "keep me").unwrap();
    std::os::unix::fs::symlink(outside.path(), temp.path().join(".git")).unwrap();
    let index = temp.path().with_extension("index.sqlite");
    assert!(Vault::open_with_index(temp.path(), &index).is_err());
    assert_eq!(
        fs::read_to_string(outside.path().join("config")).unwrap(),
        "keep me"
    );
    assert!(!outside.path().join("HEAD").exists());
}

#[cfg(unix)]
#[test]
fn a_planted_gitignore_link_is_never_written_through() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("made");
    std::os::unix::fs::symlink(&target, temp.path().join(".gitignore")).unwrap();
    let index = temp.path().with_extension("index.sqlite");
    let _ = Vault::open_with_index(temp.path(), &index);
    assert!(!target.exists());
}

#[cfg(unix)]
#[test]
fn attachments_are_never_written_through_a_link() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let vault = vault_in(&temp);
    std::os::unix::fs::symlink(outside.path(), temp.path().join("attachments")).unwrap();
    assert!(
        vault
            .store_attachment(b"bytes", "a.png", Some((2026, 12)))
            .is_err()
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn an_attachment_link_never_resolves_out_of_the_vault() {
    let temp = tempfile::tempdir().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let mut vault = vault_in(&temp);
    let stored = vault
        .store_attachment(b"png", "a.png", Some((2026, 12)))
        .unwrap();
    vault
        .create("n.md", &format!("![[{}]]\n", stored.path))
        .unwrap();
    assert!(vault.resolve_attachment(&stored.path).unwrap().is_some());
    fs::remove_file(temp.path().join(&stored.path)).unwrap();
    std::os::unix::fs::symlink(outside.path(), temp.path().join(&stored.path)).unwrap();
    assert!(vault.resolve_attachment(&stored.path).unwrap().is_none());
}
