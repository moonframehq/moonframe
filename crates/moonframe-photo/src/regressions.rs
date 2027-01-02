use {
    super::*,
    image::{Rgb, RgbImage},
    moonframe_core::PickKind,
    rusqlite::Connection,
    std::{fs, sync::atomic::AtomicBool},
};

fn original(root: &Path) -> PathBuf {
    let path = root.canonicalize().unwrap().join("a.png");
    RgbImage::from_pixel(8, 8, Rgb([120, 90, 50]))
        .save(&path)
        .unwrap();
    path
}

#[test]
fn editors_keep_variant_identity_and_reject_stale_undo() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = original(root);
    let alias = path.with_file_name("b.png");
    fs::copy(&path, &alias).unwrap();
    let mut a = Catalogue::open(root).unwrap();
    let mut b = Catalogue::open(root).unwrap();
    let mut first = Project::open(&path, root, &a).unwrap();
    first.variant(root, &mut a, true).unwrap();
    let mut second = Project::open(&alias, root, &b).unwrap();
    first.variant(root, &mut a, false).unwrap();
    let recipe = Recipe {
        exposure: 1.,
        ..second.recipe
    };
    second
        .develop(root, &mut b, recipe, Development::Commit)
        .unwrap();
    assert!(a.recipe(&first.id).unwrap() == Some(first.recipe));
    first.variant(root, &mut a, false).unwrap();
    assert!(first.recipe == recipe);
    let newer = Recipe {
        exposure: 2.,
        ..recipe
    };
    first
        .develop(root, &mut a, newer, Development::Commit)
        .unwrap();
    assert!(second.history(root, &mut b, false).is_err());
    assert!(second.variant(root, &mut b, true).is_err());
    assert!(second.recipe == recipe);
    assert!(b.recipe(&second.id).unwrap() == Some(newer));
    assert_eq!(b.notes(&second.id).unwrap().variants, 2);
}

#[test]
fn failed_accept_can_be_retried_or_discarded() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut db = Catalogue::open(root).unwrap();
    let mut p = Project::open(&original(root), root, &db).unwrap();
    let external = Connection::open(root.join("photos.sqlite")).unwrap();
    external.execute_batch("CREATE TRIGGER block BEFORE INSERT ON variants BEGIN SELECT raise(ABORT,'blocked'); END;").unwrap();
    for discard in [true, false] {
        p.review(root, r#"{"exposure":1}"#).unwrap();
        let proposal = p.snapshot()["proposal"].clone();
        assert!(p.decide(root, &mut db, true).is_err());
        assert_eq!(p.snapshot()["proposal"], proposal);
        if discard {
            p.decide(root, &mut db, false).unwrap();
            p.decide(root, &mut db, false).unwrap();
            assert!(p.snapshot()["proposal"].is_null());
        }
    }
    external.execute_batch("DROP TRIGGER block").unwrap();
    p.decide(root, &mut db, true).unwrap();
    assert_eq!(p.recipe.exposure, 1.);
}

#[test]
fn invalid_variant_and_failed_preview_leave_active_edit_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = original(root);
    let mut db = Catalogue::open(root).unwrap();
    let mut p = Project::open(&path, root, &db).unwrap();
    p.variant(root, &mut db, true).unwrap();
    let active = db.active(&p.id).unwrap();
    assert!(p.variant(&path, &mut db, false).is_err());
    assert!(db.active(&p.id).unwrap() == active);
    let external = Connection::open(root.join("photos.sqlite")).unwrap();
    external
        .execute("UPDATE variants SET recipe='broken' WHERE number=0", [])
        .unwrap();
    assert!(p.variant(root, &mut db, false).is_err());
    assert!(db.active(&p.id).unwrap() == active);
    external
        .execute("UPDATE variants SET recipe=?1 WHERE number=0", [
            r#"{"version":99}"#,
        ])
        .unwrap();
    p.variant(root, &mut db, false).unwrap();
    assert!(p.readonly);
    p.variant(root, &mut db, false).unwrap();
    assert!(!p.readonly);
    assert!(db.lookup(&path, "unseen").unwrap().is_none());
    external
        .execute_batch("DROP TABLE locations; DROP TABLE variants")
        .unwrap();
    assert!(matches!(
        db.lookup(&path, "unseen"),
        Err(catalogue::ReadError::Database(_))
    ));
    assert!(matches!(
        db.active(&p.id),
        Err(catalogue::ReadError::Database(_))
    ));
}

#[test]
fn dialog_results_belong_to_one_window_action_and_selection() {
    let a = picker::Ticket::issue(1, Panel::Open).unwrap();
    let b = picker::Ticket::issue(2, Panel::Open).unwrap();
    let answer = |ticket: &picker::Ticket, path: &str| {
        from_json(&json!({"token":ticket.0,"paths":[path]})).unwrap()
    };
    assert!(!authorize_picker(2, PickKind::Open, &answer(&a, "/a")));
    assert!(authorize_picker(1, PickKind::Open, &answer(&a, "/a")));
    assert!(authorize_picker(2, PickKind::Open, &answer(&b, "/b")));
    let token = b.0.clone();
    assert!(b.redeem(Panel::Open, &token, &["/a".into()]).is_err());
    let token = a.0.clone();
    assert!(a.redeem(Panel::Import, &token, &["/a".into()]).is_err());
    let ticket = picker::Ticket::issue(1, Panel::Open).unwrap();
    let late = answer(&ticket, "/a");
    let cancel = from_json(&json!({"token":ticket.0,"cancelled":true})).unwrap();
    assert!(!authorize_picker(1, PickKind::Open, &cancel));
    assert!(!authorize_picker(1, PickKind::Open, &late));
    let ticket = picker::Ticket::issue(1, Panel::Open).unwrap();
    let late = answer(&ticket, "/a");
    drop(ticket);
    assert!(!authorize_picker(1, PickKind::Open, &late));
}

#[test]
fn organizing_aliases_refilters_and_replacement_invalidates_marks() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = original(root);
    let alias = path.with_file_name("copy.png");
    fs::copy(&path, &alias).unwrap();
    let mut s = Session::new(1, root).unwrap();
    let id = files::identity(&files::read(&path).unwrap());
    for file in [&path, &alias] {
        s.db.record(&id, file, &library::stamp(file)).unwrap();
    }
    s.db.organize(&id, 5, "one", "two").unwrap();
    let lib = &mut s.library;
    *lib = Library::new(vec![path.clone(), alias], &s.db, &AtomicBool::default()).unwrap();
    lib.select(0, &id);
    lib.search(String::new(), 4);
    assert_eq!(lib.visible(), [0, 1]);
    s.db.organize(&id, 1, "new", "").unwrap();
    lib.refresh(&id, &s.db.notes(&id).unwrap());
    assert!(lib.visible().is_empty() && lib.selected.is_none() && lib.page == 0);
    assert!(lib.entries.iter().all(|e| e.notes.tags == "new"));
    lib.search(String::new(), 0);
    lib.entries[0].thumb = Some(library::thumbnail(&path, root, false).unwrap().file);
    lib.entries[0].gps = Some([1., 2.]);
    let marks = || {
        vec![Mark {
            index: 1,
            id: id.clone(),
        }]
    };
    assert!(s.selection(marks()).is_ok());
    fs::write(&path, "changed").unwrap();
    assert!(s.selection(marks()).is_err());
    s.library.select(0, "other");
    let e = &s.library.entries[0];
    assert!(e.thumb.is_none() && e.gps.is_none());
    assert!(s.selection(marks()).is_err());
}

#[test]
fn cancellation_interrupts_scans_and_catalogue_reads() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let stop = AtomicBool::new(true);
    let db = Catalogue::open(root).unwrap();
    assert!(library::folder(root, &stop).is_err());
    assert!(Library::new(vec![original(root)], &db, &stop).is_err());
}

#[test]
fn portable_alpha_is_composited_after_colour_conversion() {
    for p3 in [false, true] {
        let mut data = vec![];
        let mut info = png::Info::with_size(2, 1);
        info.color_type = png::ColorType::Rgba;
        if p3 {
            info.icc_profile = Some(
                moxcms::ColorProfile::new_display_p3()
                    .encode()
                    .unwrap()
                    .into(),
            );
        }
        let encoder = png::Encoder::with_info(&mut data, info).unwrap();
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[0, 0, 0, 128, 128, 128, 128, 128])
            .unwrap();
        let linear = files::portable(&data).unwrap();
        let rgb = process::encode(&linear, film::Space::Srgb);
        for (pixel, expected) in rgb.pixels().zip([187, 204]) {
            assert!(
                pixel.0.iter().all(|v| v.abs_diff(expected) <= 1),
                "{pixel:?}"
            );
        }
    }
}

#[test]
fn live_dimensions_follow_preview_lifetime_across_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut db = Catalogue::open(root).unwrap();
    let mut project = Project::open(&original(root), root, &db).unwrap();
    let mut paths = vec![];
    for i in 0..300 {
        project
            .develop(
                root,
                &mut db,
                Recipe {
                    exposure: i as f32 / 100.,
                    ..project.recipe
                },
                Development::Preview { zoomed: false },
            )
            .unwrap();
        let path = PathBuf::from(project.snapshot()["preview"].as_str().unwrap());
        assert_eq!(preview_size(&path), Some((8., 8.)));
        paths.push(path);
    }
    assert_eq!(
        paths.iter().filter(|p| preview_size(p).is_some()).count(),
        2
    );
    drop(project);
    assert!(
        paths
            .iter()
            .all(|p| preview_size(p).is_none() && !p.exists())
    );
}

#[test]
fn blocked_window_does_not_stall_another_or_replay_queued_navigation() {
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (tx, rx) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let gate = Mutex::new(Some(wait));
    let host = Handle::new(
        "photo",
        root,
        Data::Nil,
        Arc::new(move |event| {
            let moonframe_providers::Event::Sent {
                origin: Some(window),
                msg,
                ..
            } = event
            else {
                return;
            };
            let _ = tx.send((window, to_json(&msg)));
            if window == 1
                && let Some(wait) = gate.lock().unwrap().take()
            {
                let _ = wait.recv_timeout(Duration::from_secs(5));
            }
        }),
    );
    let start =
        |window| worker::Worker::start(window, root.into(), root.into(), host.clone()).unwrap();
    let next = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let first = start(1);
    first.push(Request::Watch).unwrap();
    assert_eq!(next().0, 1);
    for generation in 1..=100 {
        first
            .push(Request::Select {
                index: 1,
                generation,
            })
            .unwrap();
    }
    let second = start(2);
    second.push(Request::Watch).unwrap();
    assert_eq!(next().0, 2);
    resume.send(()).unwrap();
    let (window, result) = next();
    assert_eq!(window, 1);
    assert_eq!(result["generation"], 100);
}

#[test]
fn release_after_drafts_creates_one_undo_step() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut db = Catalogue::open(root).unwrap();
    let mut p = Project::open(&original(root), root, &db).unwrap();
    let start = p.recipe;
    for exposure in [0.2, 0.5, 1.] {
        p.develop(
            root,
            &mut db,
            Recipe { exposure, ..start },
            Development::Preview { zoomed: false },
        )
        .unwrap();
        assert!(db.recipe(&p.id).unwrap().is_none());
    }
    p.develop(root, &mut db, p.recipe, Development::Commit)
        .unwrap();
    p.history(root, &mut db, false).unwrap();
    assert!(p.recipe == start);
}

#[test]
fn remount_revokes_a_pending_dialog_and_rolls_back_an_interrupted_drag() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = original(root);
    let host = Handle::new("photo", root, Data::Nil, std::sync::Arc::new(|_| {}));
    let mut session = Session::new(5, root).unwrap();
    let mut p = Project::open(&path, root, &session.db).unwrap();
    let original = p.recipe;
    p.develop(
        root,
        &mut session.db,
        Recipe {
            exposure: 1.,
            ..original
        },
        Development::Preview { zoomed: true },
    )
    .unwrap();
    session.project = Some(p);
    let panel = session
        .request(
            Request::Panel { kind: Panel::Open },
            root,
            root,
            &host,
            || false,
        )
        .unwrap();
    let pick = moonframe_core::Pick {
        kind: PickKind::Open,
        multiple: false,
        prompt: None,
        types: vec!["png".into()],
        name: None,
        folder: None,
        reply: from_json(&panel).unwrap(),
    };
    session
        .request(Request::Watch, root, root, &host, || false)
        .unwrap();
    let answer = picker_answer(5, &pick, Some(vec![path]));
    assert_eq!(answer.get("cancelled"), Some(&Data::Bool(true)));
    let p = session.project.unwrap();
    assert!(p.recipe == original);
    assert!(session.db.recipe(&p.id).unwrap().is_none());
}

#[test]
fn applying_to_the_open_photo_or_an_alias_follows_the_new_variant() {
    for saved in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let path = original(root);
        let copy = path.with_file_name("alias.png");
        fs::copy(&path, &copy).unwrap();
        let host = Handle::new("photo", root, Data::Nil, std::sync::Arc::new(|_| {}));
        let mut session = Session::new(7, root).unwrap();
        let mut project = Project::open(&path, root, &session.db).unwrap();
        if saved {
            let edit = Recipe {
                exposure: 0.5,
                ..project.recipe
            };
            project
                .develop(root, &mut session.db, edit, Development::Commit)
                .unwrap();
        }
        let before = project.recipe;
        let id = project.id.clone();
        session
            .db
            .record(&id, &copy, &library::stamp(&copy))
            .unwrap();
        session.library = Library::new(
            vec![path.clone(), copy],
            &session.db,
            &AtomicBool::default(),
        )
        .unwrap();
        session.library.select(0, &id);
        for entry in &mut session.library.entries {
            entry.thumb = Some(library::thumbnail(&entry.path, root, false).unwrap().file);
        }
        session.project = Some(project);
        // Include both aliases for an implicit recipe, only the other path
        // for a previously saved edit. Either way create just one variant.
        let indices = ((if saved {
            2
        } else {
            1
        })..=2)
            .map(|index| Mark {
                index,
                id: id.clone(),
            })
            .collect();
        let applied = session
            .request(Request::Apply { indices }, root, root, &host, || false)
            .unwrap();
        assert_eq!(applied["photo"]["notes"]["variants"], 2);
        assert_eq!(applied["photo"]["undo"], false);
        assert!(
            session
                .library
                .entries
                .iter()
                .all(|e| e.notes.variants == 2)
        );
        let edit = Recipe {
            exposure: 1.5,
            ..before
        };
        session
            .request(
                Request::Develop {
                    recipe: edit,
                    draft: false,
                    zoomed: false,
                },
                root,
                root,
                &host,
                || false,
            )
            .unwrap();
        assert!(session.db.recipe(&id).unwrap() == Some(edit));
        let mut reopened = Project::open(&path, root, &session.db).unwrap();
        assert!(reopened.recipe == edit);
        reopened.variant(root, &mut session.db, false).unwrap();
        assert!(reopened.recipe == before);
    }
}
