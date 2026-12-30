//! What goes wrong for a while, or is taken away, and what is here after it.

use {super::*, std::fs};

const PELICAN: &[u8] = b"From: Zed <zed@example.org>\r\nTo: alice@moonmail.test\r\nSubject: Pelican\r\nMessage-ID: <pelican@example.org>\r\n\r\nAbout the wetlands.\r\n";

fn signed_in() -> Memory {
    let kept = Memory::default();
    let record = Record {
        sign_in: Some(sign_in(PASSWORD)),
        allowed: true,
        off: false,
    };
    record.save(&kept).unwrap();
    kept
}

/// Whether a file in `folder` has `word`, in whatever case.
fn holds(folder: &Path, word: &str) -> bool {
    fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return holds(&path, word);
        }
        let bytes = fs::read(&path).unwrap().to_ascii_lowercase();
        bytes.windows(word.len()).any(|at| at == word.as_bytes())
    })
}

/// What a server's `NO` to the password becomes, over the wire.
fn refused(words: &str) -> moonmail_network::Error {
    let maild = Maild::start(Config {
        login_refusal: Some(words.to_owned()),
        ..Config::default()
    })
    .unwrap();
    let account = here(Provider::Other, ALICE).unwrap();
    connect(&maild)(&account, &sign_in(PASSWORD).secret())
        .err()
        .unwrap()
}

#[test]
fn a_busy_server_is_not_taken_for_a_refused_password() {
    use moonmail_network::Error;
    for passing in [
        "[UNAVAILABLE] Not now",
        "[OVERQUOTA] Not now",
        "[ALERT] Too many simultaneous connections. (Failure)",
        "[ALERT] Account exceeded command or bandwidth limits.",
    ] {
        let error = refused(passing);
        assert!(matches!(error, Error::LoginUnavailable), "{passing}");
    }
    for wrong in [
        "[AUTHENTICATIONFAILED] Invalid credentials (Failure)",
        "authentication failed",
    ] {
        assert!(matches!(refused(wrong), Error::LoginRejected), "{wrong}");
    }
}

#[test]
fn a_refused_sign_in_is_tried_again_and_heals() {
    use moonmail_network::Error;
    let maild = maild(5);
    let folder = tempfile::tempdir().unwrap();
    // 0: it works, 1: Gmail is busy, 2: it refuses the password.
    let (mood, tries) = (Arc::new(AtomicUsize::new(1)), Arc::new(AtomicUsize::new(0)));
    let (now, count, connect) = (Arc::clone(&mood), Arc::clone(&tries), connect(&maild));
    let server = Server::new(
        |email| here(Provider::Other, email),
        Box::new(move |account, secret| {
            count.fetch_add(1, Ordering::SeqCst);
            match now.load(Ordering::SeqCst) {
                0 => connect(account, secret),
                1 => Err(Error::LoginUnavailable),
                _ => Err(Error::LoginRejected),
            }
        }),
        |folder| folder.name == "INBOX",
    );
    let app = app_at(server, folder.path(), signed_in());
    app.start();
    let settings = Connected(Arc::clone(&app.gmail));
    let state = || settings.connections().unwrap()[0].state.clone();

    until("it is busy", || app.gmail.lock().mail.problem.is_some());
    assert!(!app.gmail.expired());
    assert!(matches!(state(), State::Failed(_)));

    mood.store(2, Ordering::SeqCst);
    app.gmail.hurry();
    until("it is refused", || app.gmail.expired());
    assert_eq!(state(), State::SignIn);

    // Another failure does not say that the password works again.
    mood.store(1, Ordering::SeqCst);
    let before = tries.load(Ordering::SeqCst);
    app.gmail.hurry();
    until("it is tried", || tries.load(Ordering::SeqCst) > before);
    until("it failed", || !app.gmail.lock().mail.syncing);
    assert!(app.gmail.expired());

    mood.store(0, Ordering::SeqCst);
    app.gmail.hurry();
    app.in_step();
    assert!(!app.gmail.expired());
    assert_eq!(state(), State::Connected);
    until("it is told", || {
        let events = app.events.lock().unwrap();
        let last = events.iter().rev().find_map(|event| event.get("app"));
        last.is_some_and(|told| told["auth"]["status"] == "signed_in")
    });
}

#[test]
fn a_locked_keyring_is_said_and_read_again() {
    let maild = maild(5);
    let folder = tempfile::tempdir().unwrap();
    let kept = signed_in();
    kept.1.store(true, Ordering::SeqCst);
    let app = app(&maild, folder.path(), kept.clone());
    let settings = Connected(Arc::clone(&app.gmail));
    let why = settings.connections().unwrap_err();
    assert!(why.contains("locked"), "{why}");
    assert!(app.search("the").unwrap_err().contains("locked"));
    // Nothing is saved over what could not be read.
    assert!(app.gmail.allow(false).is_err());

    kept.1.store(false, Ordering::SeqCst);
    app.gmail.hurry();
    app.in_step();
    assert!(app.search("the").is_ok());
    assert_eq!(app.asked.load(Ordering::SeqCst), 0);
    assert_eq!(settings.connections().unwrap()[0].state, State::Connected);
}

#[test]
fn mail_deleted_in_gmail_is_deleted_here() {
    let maild = maild(20);
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("gmail");
    let mirror = Mirror::new(root.clone());
    let mut user = session(&maild);
    user.append("INBOX", PELICAN).finish().unwrap();
    sync(&mirror, &maild);
    let found = mirror.search(ALICE, "pelican", 5).unwrap().rows;
    assert_eq!((mirror.total().unwrap(), found.len()), (21, 1));
    assert!(holds(&root, "wetlands"));

    user.select("INBOX").unwrap();
    user.uid_store("21", "+FLAGS (\\Deleted)").unwrap();
    user.uid_expunge("21").unwrap();
    sync(&mirror, &maild);
    assert_eq!(mirror.total().unwrap(), 20);
    assert!(!holds(&root, "wetlands") && !holds(&root, "pelican"));
    // The others are all here.
    assert!(
        !mirror
            .search(ALICE, "from:priya", 5)
            .unwrap()
            .rows
            .is_empty()
    );

    // Taken out of the trash, it is here again, as another message.
    user.append("INBOX", PELICAN).finish().unwrap();
    sync(&mirror, &maild);
    let back = mirror.search(ALICE, "pelican wetlands", 5).unwrap().rows;
    assert_eq!((mirror.total().unwrap(), back.len()), (21, 1));
    assert_ne!(back[0].id, found[0].id);
    assert!(mirror.message(ALICE, found[0].id.0).is_err());
}

#[test]
fn a_message_that_cant_be_read_keeps_no_other_from_coming() {
    let maild = maild(20);
    let mut user = session(&maild);
    // The newest, so it is the first to be downloaded.
    user.append("INBOX", b"").finish().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mirror = Mirror::new(folder.path().join("gmail"));
    sync(&mirror, &maild);
    assert_eq!(mirror.total().unwrap(), 20);
    user.append("INBOX", PELICAN).finish().unwrap();
    sync(&mirror, &maild);
    assert_eq!(mirror.total().unwrap(), 21);
}

#[test]
fn whose_mail_it_is_is_written_once_and_an_unread_answer_deletes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("gmail");
    let mirror = Mirror::new(root.clone());
    mirror.open(ALICE).unwrap();
    let (owner, mail) = (root.join("owner"), root.join("archive.sqlite3"));
    fs::write(&mail, "mail").unwrap();
    let written = fs::metadata(&owner).unwrap().modified().unwrap();
    thread::sleep(Duration::from_millis(20));
    mirror.open(ALICE).unwrap();
    assert_eq!(fs::metadata(&owner).unwrap().modified().unwrap(), written);
    assert!(mail.exists());

    // Something there that is not to be read, as a failing disk's file.
    fs::remove_file(&owner).unwrap();
    fs::create_dir(&owner).unwrap();
    assert!(mirror.open(ALICE).is_err());
    assert!(mail.exists());

    fs::remove_dir(&owner).unwrap();
    fs::write(&owner, ACCOUNTS[1]).unwrap();
    mirror.open(ALICE).unwrap();
    assert!(!mail.exists());
    assert_eq!(fs::read_to_string(&owner).unwrap(), ALICE);
}

#[test]
fn a_reload_waits_for_the_last_one_and_blames_no_other_app() {
    let maild = maild(5);
    let folder = tempfile::tempdir().unwrap();
    let kept = signed_in();
    // The last one is held up by a slow server as it ends.
    let (held, let_go) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (waits, open, connect) = (Arc::clone(&held), Arc::clone(&let_go), connect(&maild));
    let slow = Server::new(
        |email| here(Provider::Other, email),
        Box::new(move |account, secret| {
            waits.store(true, Ordering::SeqCst);
            until("let go", || open.load(Ordering::SeqCst));
            connect(account, secret)
        }),
        |folder| folder.name == "INBOX",
    );
    let last = app_in(u32::MAX, slow, folder.path(), kept.clone());
    last.start();
    until("it is held up", || held.load(Ordering::SeqCst));

    let next = app_in(u32::MAX, server(&maild), folder.path(), kept);
    next.gmail.start();
    drop(last);
    // It says that it starts, and no more.
    until("it is told", || !next.events.lock().unwrap().is_empty());
    let told = next.events.lock().unwrap()[0]["app"].clone();
    assert_eq!(told["auth"]["status"], "checking");
    assert!(told.get("without").is_none());
    assert!(next.gmail.lock().without().is_none());
    assert!(next.search("the").unwrap_err().contains("still starting"));

    let_go.store(true, Ordering::SeqCst);
    next.in_step();
    assert!(next.search("the").is_ok());
    assert!(
        !json!(*next.events.lock().unwrap())
            .to_string()
            .contains("another")
    );
}
