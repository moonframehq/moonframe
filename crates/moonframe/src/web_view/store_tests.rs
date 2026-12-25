use {super::*, futures::channel::mpsc::UnboundedReceiver};

fn open(file: Option<&Path>) -> (Kept, UnboundedReceiver<Told>) {
    let (sender, told) = futures::channel::mpsc::unbounded();
    (Kept::open(file.map(Path::to_owned), sender), told)
}

#[test]
fn only_what_changed_is_reported_and_all_of_it_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(dir.path(), "window/draw#plan", "plan");
    let (mut kept, mut told) = open(Some(&file));
    assert!(kept.take(r#"{"keep":{"a":{"x":1},"b":[2],"\"c\"":"<é>"}}"#));
    assert!(kept.take(r#"{"keep":{"a":{"x":2},"b":null}}"#));
    assert!(!kept.take(r#"{"keep":{"a":{"x":2},"b":null}}"#));
    kept.save();
    assert!(told.try_recv().is_err(), "a save that works says nothing");

    let (kept, _told) = open(Some(&file));
    assert_eq!(kept.json(), r#"{"\"c\"":"<é>","a":{"x":2}}"#);
    assert_eq!(kept.bytes, r#""c""<é>"a{"x":2}"#.len());
    let script = String::from_utf8(kept.script()).unwrap();
    assert!(
        script.contains(r#"JSON.parse("{\"\\\"c\\\"\":\"<é>\",\"a\":{\"x\":2}}")"#),
        "{script}"
    );
}

#[test]
fn a_page_is_heard_and_nonsense_is_not() {
    let (mut kept, mut told) = open(None);
    assert!(!kept.take(r#"{"ready":true}"#));
    assert!(!kept.take(r#"{"send":{"outline":"2 boxes"}}"#));
    assert!(!kept.take(r#"{"send":null}"#));
    assert!(!kept.take("not a report"));
    kept.take(&format!(r#"{{"send":"{}"}}"#, "x".repeat(MAX_SENT)));
    assert_eq!(told.try_recv().unwrap(), Told::Ready);
    assert_eq!(
        told.try_recv().unwrap(),
        Told::Sent(Data::map([("outline", Data::from("2 boxes"))]))
    );
    assert_eq!(told.try_recv().unwrap(), Told::Sent(Data::Nil));
    assert!(told.try_recv().is_err());
}

#[test]
fn a_file_that_cannot_be_read_is_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.json");
    fs::write(&file, "half a dra").unwrap();
    let (mut kept, mut told) = open(Some(&file));
    assert!(matches!(told.try_recv().unwrap(), Told::Saved(Err(_))));
    kept.take(r#"{"keep":{"a":1}}"#);
    kept.save();
    assert_eq!(fs::read_to_string(&file).unwrap(), "half a dra");
}

#[test]
fn a_page_opens_once_and_saves_as_it_closes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.json");
    let home = Home {
        folder: dir.path().to_owned(),
        package: dir.path().to_owned(),
    };
    let (sender, _told) = futures::channel::mpsc::unbounded();
    let again = || {
        Store::open(
            Some(file.clone()),
            home.clone(),
            "page".to_owned(),
            sender.clone(),
        )
    };
    let store = again().unwrap();
    assert!(again().is_err());
    store.report(r#"{"keep":{"a":1}}"#.to_owned());
    block_on(flush());
    assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"a":1}"#);
    drop(store);
    let store = again().unwrap();
    store.report(r#"{"keep":{"a":2}}"#.to_owned());
    drop(store);
    block_on(flush());
    assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"a":2}"#);
}

#[test]
fn a_page_opened_again_has_what_the_last_one_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.json");
    let home = Home {
        folder: dir.path().to_owned(),
        package: dir.path().to_owned(),
    };
    let (sender, _told) = futures::channel::mpsc::unbounded();
    let again = || {
        Store::open(
            Some(file.clone()),
            home.clone(),
            "page".to_owned(),
            sender.clone(),
        )
        .unwrap()
    };
    // Hold the first writer across a flush and reopen. A flush must not
    // take the completion signal away from the next page.
    let (release, wait) = mpsc::channel();
    let first = again();
    first.run(move |_| wait.recv().unwrap());
    first.report(r#"{"keep":{"0":1}}"#.to_owned());
    drop(first);
    drop(flush());
    let second = again();
    second.report(r#"{"keep":{"1":1}}"#.to_owned());
    drop(second);
    release.send(()).unwrap();

    // Each is closed at once, most before their thread has even started.
    for name in 2..30 {
        again().report(format!(r#"{{"keep":{{"{name}":1}}}}"#));
    }
    let (tell, told) = mpsc::channel();
    let store = again();
    store.run(move |kept| tell.send(kept.values.len()).unwrap());
    assert_eq!(told.recv().unwrap(), 30);
}

#[test]
fn a_page_leaving_is_heard_out_and_the_next_has_what_it_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.json");
    let home = Home {
        folder: dir.path().to_owned(),
        package: dir.path().to_owned(),
    };
    let (sender, _told) = futures::channel::mpsc::unbounded();
    let again = || {
        Store::open(
            Some(file.clone()),
            home.clone(),
            "page".to_owned(),
            sender.clone(),
        )
    };
    let leaving = again().unwrap();
    let mut settled = leaving.settled();
    leaving.leave();
    let next = again().unwrap();
    assert!(again().is_err(), "the next one has the file");
    leaving.report(r#"{"keep":{"last":1}}"#.to_owned());
    assert!(settled.try_recv().unwrap().is_none());
    leaving.report(r#"{"settled":true}"#.to_owned());
    block_on(settled).unwrap();
    drop(leaving);
    let (tell, told) = mpsc::channel();
    next.run(move |kept| tell.send(kept.json()).unwrap());
    assert_eq!(told.recv().unwrap(), r#"{"last":1}"#);
}

#[test]
fn a_page_is_in_the_package_that_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("draw");
    for folder in ["draw/components", "draw/page", "draw/empty", "other"] {
        fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    fs::write(package.join("page/index.html"), "").unwrap();
    fs::write(dir.path().join("other/index.html"), "").unwrap();
    let home = Home {
        folder: package.join("components"),
        package: package.clone(),
    };
    assert_eq!(
        page_folder(&home, "../page").unwrap(),
        package.join("page").canonicalize().unwrap()
    );
    let other = dir.path().join("other");
    for outside in ["../empty", "../../other", "page", other.to_str().unwrap()] {
        assert!(page_folder(&home, outside).is_err(), "{outside}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&other, package.join("link")).unwrap();
        assert!(page_folder(&home, "../link").is_err());
    }
}
