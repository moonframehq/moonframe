use {
    super::{
        super::{
            Host,
            tests::{KEY, wait},
        },
        *,
    },
    crate::{
        Phase, connection,
        tests::{Seen, chats, message, replies},
    },
    herdr_chat_protocol::{ClientMessage, read_frame},
    moonframe_providers::Native as _,
    serde_json::json,
    sheprd_client::private_endpoint::Reader,
};

/// A chat live on a computer whose home is `dir/r`, which is off while that
/// holds `off`.
fn there(dir: &Path) -> (Chats, Handle, Seen, Reader) {
    let home = dir.join("r");
    std::fs::create_dir_all(&home).unwrap();
    let home = home.display();
    let reach = format!("[ ! -e '{home}/off' ] || exit 255; exec /bin/sh -c \"$1\"");
    let settings = json!({ "starters": ["chat"], "store": "STORE",
        "program": "/nowhere/sheprd-acp", "machines": [{ "id": "box", "name": "The box",
            "command": ["/bin/sh", "-c", reach, "ssh"] }] });
    let (chats, host, seen) = chats(dir, &settings.to_string());
    let ((_, writer), (server, _)) = connection::pair();
    let cwd = format!("{home}/moonframe/chats/{KEY}/window-3");
    let on = Host::new("box".to_owned(), "The box".to_owned());
    lock(&chats.state).chats.push(Chat {
        context: Some("You draw.".to_owned()),
        endpoint: Some(KEY.parse().unwrap()),
        host: Some(on),
        phase: Phase::Live,
        writer: Some(writer),
        ..Chat::starting("c".to_owned(), "chat".to_owned(), "claude".to_owned(), cwd)
    });
    (chats, host, seen, server)
}

fn ask(chats: &mut Chats, host: &Handle, text: &str, files: &[&Path]) {
    let sent = json!({ "prompt": text, "chat": "c", "files": files });
    chats.receive(host, "chat", message(&sent.to_string()));
}

fn taken(server: &mut Reader) -> (String, Vec<String>) {
    let Some(ClientMessage::Command { command, .. }) = read_frame(server).unwrap() else {
        panic!("a command")
    };
    let files = files_of(&command);
    let Command::Prompt { text, .. } = command else {
        panic!("a prompt")
    };
    (text, files)
}

fn left(chats: &Chats) -> impl Fn() -> usize + use<> {
    let shared = Arc::clone(&chats.state);
    move || lock(&shared).chats[0].uploading().count()
}

#[test]
fn a_prompt_waits_for_its_files_and_keeps_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen, mut server) = there(dir.path());
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "notes").unwrap();
    let off = dir.path().join("r/off");
    std::fs::write(&off, "").unwrap();
    ask(&mut chats, &host, "one", &[&file]);
    ask(&mut chats, &host, "two", &[]);
    let count = left(&chats);
    let shared = Arc::clone(&chats.state);
    wait(&mut chats, &host, "it is tried", || {
        let state = lock(&shared);
        let on = state.chats[0].host.as_ref().unwrap();
        !on.uploads.busy && on.uploads.after.is_some()
    });
    assert_eq!(count(), 2);
    assert!(replies(&seen).is_empty(), "{:?}", replies(&seen));

    std::fs::remove_file(&off).unwrap();
    wait(&mut chats, &host, "both went", || count() == 0);
    let (text, files) = taken(&mut server);
    assert_eq!(
        moonframe_chat_view::unframe(&text),
        (Some("You draw."), "one")
    );
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "notes");
    assert!(files[0].ends_with("/window-3/files/1/notes.txt"));
    assert_eq!(taken(&mut server), ("two".to_owned(), Vec::new()));
}

#[test]
fn a_prompt_whose_file_is_gone_leaves_the_brief_to_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen, mut server) = there(dir.path());
    let gone = dir.path().join("gone.txt");
    ask(&mut chats, &host, "one", &[&gone]);
    let count = left(&chats);
    wait(&mut chats, &host, "it is refused", || count() == 0);
    let answer = replies(&seen).pop().unwrap();
    assert_eq!(answer["ok"], false, "{answer}");
    let brief = lock(&chats.state).chats[0].context.clone();
    assert_eq!(brief.as_deref(), Some("You draw."));

    // One that waits behind it gets it as well.
    ask(&mut chats, &host, "two", &[&gone]);
    ask(&mut chats, &host, "three", &[]);
    wait(&mut chats, &host, "the next goes", || count() == 0);
    let (text, _) = taken(&mut server);
    assert_eq!(
        moonframe_chat_view::unframe(&text),
        (Some("You draw."), "three")
    );
    assert_eq!(lock(&chats.state).chats[0].context, None);
}

#[test]
fn what_waits_for_files_shares_the_room_and_ends_with_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen, _server) = there(dir.path());
    lock(&chats.state).chats[0].writer = None;
    lock(&chats.state).chats[0].phase = Phase::Reconnecting;
    let file = dir.path().join("notes.txt");
    for _ in 0..hold::MAX_HELD {
        ask(&mut chats, &host, "one", &[&file]);
    }
    assert!(replies(&seen).is_empty());
    ask(&mut chats, &host, "over", &[&file]);
    assert_eq!(replies(&seen).len(), 1);
    // A drop keeps them; the end of its program does not.
    assert!(link::dropped(&chats.state, &host, "c", None));
    assert_eq!(left(&chats)(), hold::MAX_HELD);
    assert!(!link::dropped(&chats.state, &host, "c", Some("over")));
    assert_eq!(left(&chats)(), 0);
    assert_eq!(replies(&seen).len(), 1 + hold::MAX_HELD);
    assert!(lock(&chats.state).pending.is_empty());
}
