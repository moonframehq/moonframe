use {
    super::*,
    moonframe_providers::{Event, Native, Natives, Providers, grant_save},
    std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    },
};

#[test]
fn actual_worker_never_broadcasts_or_crosses_windows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("providers/edit");
    fs::create_dir_all(&folder).unwrap();
    let config =
        include_str!("../../../../examples/plugins/video-studio/providers/edit/provider.toml");
    fs::write(
        folder.join("provider.toml"),
        format!(
            "{config}\nfolder = '{}'\nfile = '{}'\n",
            root.display(),
            root.join("never.json").display()
        ),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let mut natives = Natives::new();
    natives.insert("edit".into(), Arc::new(crate::native));
    let mut workers = Providers::start_with(
        root.into(),
        root.join("build"),
        Arc::new(move |event| {
            if !matches!(event, Event::State { .. }) {
                let _ = tx.send(event);
            }
        }),
        natives,
    );
    let request = from_json(&json!({"watch":true})).unwrap();
    workers.send("edit", OWNER, request.clone()).unwrap();
    for bad in [
        "video-studio",
        "window-7",
        "video-studio#shown/child",
        "video-studio#clone",
    ] {
        workers.send_for("edit", bad, 1, request.clone()).unwrap();
    }
    let receive = |id| {
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::Sent {
            to, origin, msg, ..
        } = event
        else {
            panic!("{event:?}")
        };
        assert_eq!(to, OWNER);
        assert_eq!(origin, Some(id));
        to_json(&msg)
    };
    let mut send = |id, value| {
        workers
            .send_for("edit", OWNER, id, from_json(&value).unwrap())
            .unwrap();
        receive(id)
    };
    let save = send(2, json!({"panel":"save"}));
    let token = &save["token"];
    assert!(token.is_string());
    assert!(send(1, json!({"save":root.join("no.json"),"token":token}))["problem"].is_string());
    send(1, json!({"new":{"name":"Private"}}));
    let title = json!({"op":"insert","track":"T1","clip":{"id":"a","start":0,"duration":3,"text":"First cut"}});
    let changed = send(1, json!({"apply":title}));
    assert_eq!(changed["project"]["dirty"], true);
    assert_eq!(
        send(1, json!({"select":["a"]})),
        json!({"selection":{"selected":["a"]}})
    );
    assert_eq!(send(1, json!({"seek":1})), json!({"playhead":1.0}));
    let split = send(1, json!({"split_playhead":true}));
    assert_eq!(
        split["project"]["document"]["tracks"][1]["clips"][1]["start"],
        1.
    );
    assert_eq!(send(1, json!({"undo":true}))["project"]["can_redo"], true);
    assert_eq!(send(1, json!({"redo":true}))["project"]["duration"], 3.);
    let other = send(2, json!({"watch":true}));
    assert_eq!(other["project"]["can_undo"], false);
    assert!(!other.to_string().contains("Private"));
    assert_eq!(
        send(1, json!({"watch":true}))["project"]["document"]["name"],
        "Private"
    );
    send(2, json!({"new":{"name":"Kept"}}));
    workers
        .send_for("edit", "", 1, from_json(&json!({"closed":true})).unwrap())
        .unwrap();
    workers.send_for("edit", OWNER, 1, request.clone()).unwrap();
    let fresh = receive(1);
    assert!(!fresh.to_string().contains("Private"));
    assert_eq!(fresh["project"]["can_undo"], false);
    workers.send_for("edit", OWNER, 2, request).unwrap();
    assert_eq!(receive(2)["project"]["document"]["name"], "Kept");
    assert!(!root.join("never.json").exists());
    assert!(!root.join("current.json").exists());
}

fn ask(p: &mut Project, message: Value) -> Value {
    to_json(&p.request(&message, true).unwrap())
}

fn panel(p: &mut Project, kind: &str) -> Value {
    ask(p, json!({"panel":kind}))["token"].clone()
}

#[test]
fn chooser_token_and_exact_grant_are_both_needed_and_save_never_turns_into_autosave() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("My edit.json");
    let mut p = Project::default();
    let token = panel(&mut p, "save");
    assert!(
        p.request(&json!({"save":path,"token":token}), true)
            .is_err()
    );
    grant_save(OWNER, &path);
    assert!(
        p.request(&json!({"save":path,"token":token}), true)
            .is_err()
    );
    let token = panel(&mut p, "save");
    assert!(
        p.request(&json!({"save":path,"token":token,"undo":true}), true)
            .is_err()
    );
    assert!(!path.exists());
    ask(&mut p, json!({"new":{"name":"A private edit"}}));
    let token = panel(&mut p, "save");
    let saved = ask(&mut p, json!({"save":path,"token":token}));
    assert_eq!(saved["project"]["filename"], "My edit.json");
    assert_eq!(saved["project"]["path"], Value::Null);
    assert!(!take_save(OWNER, &path));
    let before = fs::read(&path).unwrap();
    ask(&mut p, json!({"mark_playhead":"change"}));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(p.request(&json!({"save":true}), true).is_err());
    let token = panel(&mut p, "open");
    given::give("window-2", &path.canonicalize().unwrap());
    assert!(
        p.request(&json!({"open":path,"token":token}), true)
            .is_err()
    );
    given::give(OWNER, &path.canonicalize().unwrap());
    let token = panel(&mut p, "open");
    let opened = ask(&mut p, json!({"open":path,"token":token}));
    assert_eq!(opened["project"]["document"]["name"], "A private edit");
    assert_eq!(opened["project"]["can_undo"], false);
    ask(&mut p, json!({"mark_playhead":"another change"}));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn only_imported_files_can_be_probed_and_reopening_revokes_previews() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.mp4");
    fs::write(&path, b"not a movie").unwrap();
    let mut p = Project::default();
    let token = panel(&mut p, "import");
    assert!(
        p.request(&json!({"import":[path],"token":token}), true)
            .is_err()
    );
    assert!(
        p.request(
            &json!({"apply":{"op":"add_media","media":{"path":path}}}),
            true
        )
        .is_err()
    );
    assert!(p.request(&json!({"load":{"tracks":[]}}), true).is_err());
    given::give(OWNER, &path.canonicalize().unwrap());
    let token = panel(&mut p, "import");
    let project = ask(&mut p, json!({"import":[path],"token":token}));
    let id = project["project"]["document"]["media"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap();
    ask(
        &mut p,
        json!({"apply":{"op":"insert","track":"V1","clip":{"id":"c","media":id,"duration":1,"start":0}}}),
    );
    let file = dir.path().join("edit.json");
    file::write(&file, &p.edit.editor.document).unwrap();
    given::give(OWNER, &file.canonicalize().unwrap());
    let token = panel(&mut p, "open");
    ask(&mut p, json!({"open":file,"token":token}));
    assert!(p.preview().unwrap_err().contains("Import"));
    assert!(p.picked.is_empty());
}

#[test]
fn private_mode_sleeps_and_ignores_cutaway_settings() {
    let host = Handle::new(
        "edit",
        Path::new("."),
        Data::map([("private", true.into())]),
        Arc::new(|_| panic!("unexpected provider event")),
    );
    let mut provider = Edits::default();
    provider.start(&host).unwrap();
    assert!(!provider.needs_tick());
    provider.tick(&host);
    assert!(provider.mailbox.as_os_str().is_empty());
}

#[test]
#[ignore = "exercise installed FFmpeg and ffprobe with a generated test frame"]
fn probe_and_decode_a_real_picked_movie_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    let movie = dir.path().join("take.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=160x90:r=25:d=1",
            "-c:v",
            "mpeg4",
        ])
        .arg(&movie)
        .status()
        .unwrap();
    assert!(status.success());
    given::give(OWNER, &movie.canonicalize().unwrap());
    let mut p = Project::default();
    let token = panel(&mut p, "import");
    let project = ask(&mut p, json!({"import":[movie],"token":token}));
    let (id, media) = project["project"]["document"]["media"]
        .as_object()
        .unwrap()
        .iter()
        .next()
        .unwrap();
    assert_eq!(media["duration"], 1.);
    assert_eq!(media["width"], 160);
    assert_eq!(media["fps"], 25.);
    assert_eq!(media["audio"], false);
    ask(
        &mut p,
        json!({"apply":{"op":"insert","track":"V1","clip":{"id":"c","media":id,"duration":1,"start":0}}}),
    );
    ask(&mut p, json!({"seek":0.4}));
    let frame = ask(&mut p, json!({"preview":true}));
    assert!(frame["jpeg"].as_str().unwrap().starts_with("/9j/"));
    assert_eq!(frame["at"], 0.4);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
