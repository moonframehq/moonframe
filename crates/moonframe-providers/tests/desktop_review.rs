//! The real review controller, publisher and reload behind a layout undo.
#![cfg(all(
    feature = "desktop",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../examples/desktop_undo/fixture.rs"]
mod fixture;

use {
    fixture::{CONTROLS, Remote, open, source, spacing},
    moonframe_core::SHELL,
    moonframe_desktop::{
        Error, HistoryKind, InstanceId, OperationId, Snapshot, UndoHistory, UndoReceipt,
    },
    moonframe_providers::desktop::review::{LayoutEdit, LayoutReview, ReviewAccess},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::Arc,
        time::Instant,
    },
};

struct Session {
    root: PathBuf,
    remote: Remote,
    review: Arc<LayoutReview>,
    history: UndoHistory,
}

impl Session {
    fn gap(&self) -> f32 {
        self.remote.screen().unwrap().0
    }

    fn disk(&self) -> String {
        fs::read_to_string(source(&self.root)).unwrap()
    }

    fn apply(&self, edit: LayoutEdit) -> UndoReceipt {
        let explained = self.review.explain(SHELL).unwrap();
        let (ticket, _) = self.review.preview(&explained, edit).unwrap();
        let published = self.review.approve(ticket).unwrap();
        assert_eq!(published.verified, Ok(()));
        self.history
            .record(
                &Snapshot::completed(OperationId::random()),
                published.change,
            )
            .unwrap()
    }
}

/// Run `test` on a worker against a live window, then return what it showed.
fn with(access: ReviewAccess, test: impl FnOnce(&Session) + Send + 'static) -> Vec<f32> {
    let dir = tempfile::tempdir().unwrap();
    let root: &Path = dir.path();
    let (window, remote, review) = open(root, access).unwrap();
    let shown = window.shown.clone();
    let session = Session {
        root: root.to_owned(),
        remote,
        history: UndoHistory::new(
            InstanceId::new("player").unwrap(),
            HistoryKind::Layout,
            review.clone(),
        ),
        review,
    };
    window
        .run(move || {
            test(&session);
            Ok(())
        })
        .unwrap();
    let shown = shown.lock().unwrap();
    shown.clone()
}

#[test]
fn undoes_and_redoes_a_reviewed_edit_after_a_seek_and_typing() {
    let shown = with(ReviewAccess::Edit, |session| {
        let receipt = session.apply(spacing(24, 8));
        assert_eq!(session.gap(), 8.0);
        session.remote.seek(44_100).unwrap();
        session.remote.type_note("Second take").unwrap();

        let now = session.history.check(&receipt).unwrap().revision;
        let undone = session.history.undo(&receipt, &now).unwrap();
        assert!(undone.is_complete());
        let later = ("Frame 44100".to_owned(), "Second take".to_owned());
        let (gap, position, note) = session.remote.screen().unwrap();
        assert_eq!((gap, (position, note)), (24.0, later.clone()));
        assert_eq!(session.disk(), CONTROLS);

        let redone = session
            .history
            .undo(&undone.inverse.unwrap(), &undone.revision)
            .unwrap();
        let (gap, position, note) = session.remote.screen().unwrap();
        assert_eq!((gap, (position, note)), (8.0, later));
        assert_eq!(session.disk(), spacing(24, 8).after);
        assert!(redone.inverse.is_some());
    });
    // The preview showed the candidate once. Undo and redo asked nothing.
    assert_eq!(shown, [8.0]);
}

#[test]
fn an_explain_only_session_never_previews_or_writes() {
    let shown = with(ReviewAccess::Explain, |session| {
        let explained = session.review.explain(SHELL).unwrap();
        assert!(explained.summary().get("inputs").is_some());
        assert_eq!(
            session.review.preview(&explained, spacing(24, 8)).err(),
            Some(Error::Denied)
        );
        // Nor can it look at a view outside its scope.
        assert_eq!(session.review.explain("inbox").err(), Some(Error::Denied));
        assert_eq!((session.gap(), session.disk()), (24.0, CONTROLS.into()));
    });
    assert!(shown.is_empty());
}

#[test]
fn a_stale_approval_writes_nothing() {
    with(ReviewAccess::Edit, |session| {
        let review = &session.review;
        let explained = review.explain(SHELL).unwrap();

        // Another preview replaced this one.
        let (first, _) = review.preview(&explained, spacing(24, 8)).unwrap();
        let (second, summary) = review.preview(&explained, spacing(24, 12)).unwrap();
        assert_eq!(
            summary.message,
            "Controls spacing changes from 24 to 12 pt."
        );
        assert_eq!(review.approve(first).err(), Some(Error::Stale));

        // The view moved on since the person saw the second one.
        session.remote.seek(10).unwrap();
        assert_eq!(review.approve(second).err(), Some(Error::Stale));
        assert_eq!(
            review.preview(&explained, spacing(24, 8)).err(),
            Some(Error::Stale)
        );

        // Someone else saved the file.
        let explained = review.explain(SHELL).unwrap();
        let (third, _) = review.preview(&explained, spacing(24, 8)).unwrap();
        let theirs = format!("{CONTROLS}-- theirs\n");
        fs::write(source(&session.root), &theirs).unwrap();
        assert_eq!(review.approve(third).err(), Some(Error::Conflict));
        assert_eq!((session.gap(), session.disk()), (24.0, theirs));

        // Declining ends a decision too.
        fs::write(source(&session.root), CONTROLS).unwrap();
        let (fourth, _) = review.preview(&explained, spacing(24, 8)).unwrap();
        review.reject(fourth).unwrap();
        assert_eq!(session.disk(), CONTROLS);
    });
}

#[test]
fn an_edit_that_changes_more_than_layout_is_not_shown() {
    let shown = with(ReviewAccess::Edit, |session| {
        let explained = session.review.explain(SHELL).unwrap();
        let edit = LayoutEdit {
            after: CONTROLS.replace("Pause", "Delete"),
            ..spacing(24, 8)
        };
        assert_eq!(
            session.review.preview(&explained, edit).err(),
            Some(Error::Unsupported)
        );
        assert_eq!(session.disk(), CONTROLS);
    });
    assert!(shown.is_empty());
}

#[test]
fn undo_refuses_a_source_someone_changed() {
    with(ReviewAccess::Edit, |session| {
        let receipt = session.apply(spacing(24, 8));
        let seen = session.history.check(&receipt).unwrap().revision;
        let theirs = format!("{}-- theirs\n", session.disk());
        fs::write(source(&session.root), &theirs).unwrap();
        assert_eq!(
            session.history.undo(&receipt, &seen).unwrap_err().code,
            Error::Stale
        );
        assert_eq!((session.gap(), session.disk()), (8.0, theirs));

        // The receipt applies again once the reviewed source is back.
        fs::write(source(&session.root), spacing(24, 8).after).unwrap();
        session.history.undo(&receipt, &seen).unwrap();
        assert_eq!(session.gap(), 24.0);
    });
}

#[test]
fn a_published_edit_that_breaks_on_load_is_reported() {
    with(ReviewAccess::Edit, |session| {
        let explained = session.review.explain(SHELL).unwrap();
        let (ticket, _) = session.review.preview(&explained, spacing(24, 8)).unwrap();
        // Another file breaks before the window reloads.
        fs::write(session.root.join("main.luau"), "return nope(").unwrap();
        let published = session.review.approve(ticket).unwrap();
        assert!(published.verified.is_err());
        assert_eq!(session.disk(), spacing(24, 8).after);
    });
}

#[test]
fn undo_keeps_the_scope_checks_of_the_review() {
    with(ReviewAccess::Edit, |session| {
        let receipt = session.apply(spacing(24, 8));
        let seen = session.history.check(&receipt).unwrap().revision;
        // The component gallery now draws the controls too. Nobody granted it.
        session.remote.act(|ws| ws.show_demos(true)).unwrap();
        assert_eq!(
            session.history.undo(&receipt, &seen).unwrap_err().code,
            Error::Denied
        );
        assert_eq!(session.disk(), spacing(24, 8).after);
        assert!(session.history.check(&receipt).unwrap().is_ready());
    });
}

#[test]
fn an_undo_the_window_cannot_load_is_partial() {
    with(ReviewAccess::Edit, |session| {
        let receipt = session.apply(spacing(24, 8));
        let seen = session.history.check(&receipt).unwrap().revision;
        fs::write(session.root.join("main.luau"), "return nope(").unwrap();
        let undone = session.history.undo(&receipt, &seen).unwrap();
        assert_eq!(undone.failures.len(), 1);
        assert_eq!(undone.failures[0].item, "Controls spacing");
        assert_eq!(session.disk(), CONTROLS);
        assert!(undone.inverse.is_some() && undone.remaining.is_none());
    });
}

/// `cargo test --release -p moonframe-providers --features desktop --test
/// desktop_review -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, run it in release"]
fn bench_reviewed_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (window, _, review) = open(dir.path(), ReviewAccess::Edit).unwrap();
    let busy = window.busy.clone();
    let mut whole = window
        .run(move || {
            let history = UndoHistory::new(
                InstanceId::new("player")?,
                HistoryKind::Layout,
                review.clone(),
            );
            let explained = review.explain(SHELL)?;
            let (ticket, _) = review.preview(&explained, spacing(24, 8))?;
            let change = review.approve(ticket)?.change;
            let mut next = history.record(&Snapshot::completed(OperationId::random()), change)?;
            let mut times = Vec::new();
            for _ in 0..200 {
                let start = Instant::now();
                let now = history.check(&next)?.revision;
                next = history.undo(&next, &now)?.inverse.ok_or("no way back")?;
                times.push(start.elapsed());
            }
            Ok(times)
        })
        .unwrap();
    for (name, times) in [
        ("undo", &mut whole),
        ("window thread", &mut *busy.lock().unwrap()),
    ] {
        times.sort();
        let at = |p: usize| times[(times.len() - 1) * p / 100];
        println!(
            "{name}: p50 {:?} p95 {:?} p99 {:?} max {:?}",
            at(50),
            at(95),
            at(99),
            at(100)
        );
    }
}
