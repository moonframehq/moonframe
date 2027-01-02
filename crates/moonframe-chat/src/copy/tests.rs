use {
    super::{Copy, Kind, MANIFEST, MAX_FILES, Source, Who, line, write::zip},
    herdr_chat_protocol::Transcript,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        fs,
        io::{Cursor, Write as _},
        path::Path,
    },
    zip::{ZipWriter, write::SimpleFileOptions},
};

/// The least that reads as a PNG.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82";
/// `PNG` as a transcript holds it.
const PNG_DATA: &str = "iVBORw0KGgoAAAAASUVORK5CYII=";

fn transcript(kinds: &[Value]) -> Transcript {
    let mut whole = serde_json::to_value(Transcript::new("Claude")).unwrap();
    whole["entries"] = kinds
        .iter()
        .enumerate()
        .map(|(at, kind)| json!({ "id": at + 1, "kind": kind }))
        .collect();
    serde_json::from_value(whole).unwrap()
}

fn source(transcript: &Transcript) -> Source<'_> {
    Source {
        title: "Three days in Lisbon",
        from: Some("Ana"),
        created: 5,
        transcript,
        window: None,
        state: None,
        home: Some(Path::new("/Users/ana")),
    }
}

/// The files of a copy that opens, to spoil one at a time.
fn good() -> BTreeMap<String, Vec<u8>> {
    let manifest = json!({
        "format": "simple-copy", "version": 1, "title": "Trip", "created": 1, "moonframe": "1.0",
    });
    BTreeMap::from([
        (MANIFEST.to_owned(), manifest.to_string().into_bytes()),
        (
            "chat.json".to_owned(),
            br#"[{ "who": "user", "text": "Hi" }]"#.to_vec(),
        ),
        ("window/main.luau".to_owned(), b"return {}".to_vec()),
    ])
}

fn zipped<'a>(files: impl IntoIterator<Item = (&'a String, &'a Vec<u8>)>) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// What opening a good copy with `name` as `bytes` says.
fn with(name: &str, bytes: &[u8]) -> Result<Copy, String> {
    let mut files = good();
    files.insert(name.to_owned(), bytes.to_vec());
    Copy::from_bytes(&zipped(&files))
}

fn replaced(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut bytes = bytes.to_vec();
    let mut found = 0;
    for at in 0..=bytes.len() - from.len() {
        if bytes[at..].starts_with(from) {
            bytes[at..at + from.len()].copy_from_slice(to);
            found += 1;
        }
    }
    assert!(found > 0);
    bytes
}

#[test]
fn a_copy_holds_what_was_said_and_the_window_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window-3");
    fs::create_dir_all(window.join("components")).unwrap();
    fs::create_dir_all(window.join("images")).unwrap();
    fs::write(window.join("main.luau"), "-- from /Users/ana/trips").unwrap();
    fs::write(window.join("components/stop.luau"), "return 1").unwrap();
    fs::write(window.join("images/tram.png"), PNG).unwrap();
    fs::write(window.join("APP.md"), "private requirements").unwrap();
    fs::write(window.join("notes.txt"), "private").unwrap();
    fs::write(window.join(".env"), "SECRET=1").unwrap();
    let framed = moonframe_chat_view::frame(
        "The app's brief",
        "Plan it\n\u{1f4ce} /Users/ana/passport.pdf",
    );
    let transcript = transcript(&[
        json!({ "type": "user", "files": 1, "note": "recalled", "text": framed }),
        json!({ "type": "thought", "text": "a thought" }),
        json!({ "type": "tool", "call_id": "c", "title": "cat secrets", "kind": "execute",
            "status": "completed", "content": [{ "type": "text", "text": "tool output" }] }),
        json!({ "type": "agent", "text": "Saved in /Users/ana/trips, key ghp_0123456789abcdef" }),
        json!({ "type": "image", "author": "agent", "caption": "A tram",
            "image": { "data": PNG_DATA, "mime_type": "image/png" } }),
        json!({ "type": "image", "author": "user",
            "image": { "data": PNG_DATA, "mime_type": "image/png" } }),
        json!({ "type": "user", "text": "Add a day", "guest": { "name": "Bob", "tool": "simple" } }),
    ]);
    let state = json!({ "done": ["belem"], "file": "/Users/ana/x" });
    let to = dir.path().join("out/Lisbon.simple");
    let left_out = Source {
        window: Some(&window),
        state: Some(&state),
        ..source(&transcript)
    }
    .write(&to)
    .unwrap();
    assert_eq!(left_out, [
        "window/notes.txt",
        "passport.pdf",
        "a picture you sent"
    ]);

    let copy = Copy::read(&to).unwrap();
    assert_eq!(copy.title, "Three days in Lisbon");
    assert_eq!(copy.from.as_deref(), Some("Ana"));
    assert!(!copy.files.contains_key("window/APP.md"));
    assert!(copy.has_window());
    assert_eq!(
        copy.state,
        Some(json!({ "done": ["belem"], "file": "~/x" }))
    );
    let said: Vec<_> = copy
        .messages
        .iter()
        .map(|message| (message.who, message.name.as_deref(), message.text.as_str()))
        .collect();
    assert_eq!(said, [
        (Who::User, None, "Plan it"),
        (Who::Agent, None, "Saved in ~/trips, key ghp_[hidden]"),
        (Who::Agent, None, "A tram"),
        (Who::User, Some("Bob"), "Add a day"),
    ]);
    assert_eq!(copy.messages[2].image.as_deref(), Some("images/1.png"));

    let all = format!(
        "{:?}",
        copy.all()
            .unwrap()
            .values()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect::<Vec<_>>()
    );
    for private in [
        "/Users/ana",
        "brief",
        "recalled",
        "thought",
        "secrets",
        "tool output",
        "passport",
        "SECRET",
        "private",
        "0123456789abcdef",
    ] {
        assert!(!all.contains(private), "{private} is in the copy");
    }

    let folder = dir.path().join("opened");
    copy.unpack(&folder).unwrap();
    assert_eq!(
        fs::read_to_string(folder.join("window/main.luau")).unwrap(),
        "-- from ~/trips"
    );
    assert_eq!(
        fs::read(folder.join("window/images/tram.png")).unwrap(),
        PNG
    );
    assert_eq!(fs::read(folder.join("images/1.png")).unwrap(), PNG);
    #[cfg(unix)]
    for (name, mode) in [("", 0o700), ("window", 0o700), ("chat.json", 0o600)] {
        let found = fs::metadata(folder.join(name)).unwrap().permissions();
        let found = std::os::unix::fs::PermissionsExt::mode(&found);
        assert_eq!(found & 0o777, mode, "{name}");
    }
    // Never over what is there.
    fs::write(folder.join("window/main.luau"), "mine").unwrap();
    assert!(copy.unpack(&folder).is_err());
    assert_eq!(
        fs::read_to_string(folder.join("window/main.luau")).unwrap(),
        "mine"
    );
}

#[test]
fn a_file_named_as_a_key_stays_behind() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("components")).unwrap();
    fs::write(dir.path().join("main.luau"), "return {}").unwrap();
    let name = "components/ghp_0123456789abcdef.luau";
    fs::write(dir.path().join(name), "return {}").unwrap();
    let transcript = transcript(&[]);
    let (copy, left_out) = Source {
        window: Some(dir.path()),
        ..source(&transcript)
    }
    .copy()
    .unwrap();
    assert!(copy.has_window());
    assert_eq!(copy.files.len(), 1);
    assert_eq!(left_out, [format!("window/{name}")]);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_said_to_stay_behind() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    let components = window.join("components");
    fs::create_dir_all(&components).unwrap();
    fs::write(window.join("main.luau"), "return {}").unwrap();
    let transcript = transcript(&[]);
    for (closed, expected) in [
        (&components, "window/components"),
        (&window, "window/main.luau"),
    ] {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).unwrap();
        // Nothing is closed to root.
        let open = fs::read_dir(closed).is_ok();
        let (_, left_out) = Source {
            window: Some(&window),
            ..source(&transcript)
        }
        .copy()
        .unwrap();
        fs::set_permissions(closed, fs::Permissions::from_mode(0o700)).unwrap();
        if !open {
            assert_eq!(left_out, [expected]);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_the_window_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    fs::create_dir_all(window.join("components")).unwrap();
    fs::write(window.join("main.luau"), "return {}").unwrap();
    fs::write(dir.path().join("secret.luau"), "secret").unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("secret.luau"),
        window.join("components/a.luau"),
    )
    .unwrap();
    let transcript = transcript(&[json!({ "type": "agent", "text": "Hi" })]);
    let to = dir.path().join("a.simple");
    let left_out = Source {
        window: Some(&window),
        ..source(&transcript)
    }
    .write(&to)
    .unwrap();
    assert_eq!(left_out, ["window/components/a.luau"]);
    // Nor is one that stands for the window's own file.
    fs::remove_file(window.join("main.luau")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("secret.luau"), window.join("main.luau")).unwrap();
    Source {
        window: Some(&window),
        ..source(&transcript)
    }
    .write(&to)
    .unwrap();
    assert!(!Copy::read(&to).unwrap().has_window());
}

#[test]
fn names_and_pictures_say_no_more_than_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    fs::create_dir(&window).unwrap();
    fs::write(window.join("main.luau"), "return {}").unwrap();
    let mut taken = PNG[..8].to_vec();
    taken.extend(b"\0\0\0\x04tEXtHomecrc!");
    taken.extend(&PNG[8..]);
    fs::write(window.join("a.png"), &taken).unwrap();
    // One that is not whole says nothing that could be taken out.
    fs::write(window.join("b.png"), &taken[..20]).unwrap();
    let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &taken);
    let key = "ghp_0123456789abcdef";
    let transcript = transcript(&[
        json!({ "type": "user", "text": "Hi", "guest": { "name": key, "tool": "simple" } }),
        json!({ "type": "image", "author": "agent",
            "image": { "data": data, "mime_type": "image/png" } }),
    ]);
    let title = format!("{}{key}", "a".repeat(super::MAX_LINE - 10));
    let (copy, left_out) = Source {
        title: &title,
        from: Some("ghp_\u{200b}0123456789abcdef in /Users/ana/x"),
        window: Some(&window),
        ..source(&transcript)
    }
    .copy()
    .unwrap();
    assert_eq!(left_out, ["window/b.png"]);
    assert_eq!(copy.from.as_deref(), Some("ghp_[hidden] in ~/x"));
    assert_eq!(copy.messages[0].name.as_deref(), Some("ghp_[hidden]"));
    assert!(!copy.title.contains("0123"), "{}", copy.title);
    assert_eq!(copy.files["window/a.png"], PNG);
    assert_eq!(copy.files["images/1.png"], PNG);
}

#[test]
fn a_copy_without_a_window_is_a_conversation() {
    let transcript = transcript(&[json!({ "type": "agent", "text": "Hi" })]);
    let (copy, left_out) = source(&transcript).copy().unwrap();
    assert!(left_out.is_empty());
    let read = Copy::from_bytes(&zip(&copy).unwrap()).unwrap();
    assert_eq!(read, copy);
    assert!(!read.has_window());
}

#[test]
fn only_a_copys_own_files_are_taken() {
    assert!(with("window/components/a.luau", b"return 1").is_ok());
    for name in [
        "../main.luau",
        "/etc/passwd",
        "README.md",
        "images/1.svg",
        "images/a/1.png",
        "window/.hidden.png",
        "window/../../x.png",
        "window/APP.md",
        "window/a.wasm",
        "window/components/a/b.luau",
        "window/extra.luau",
        "window/provider.toml",
        "window\\main.luau",
        "window/style.luau/",
    ] {
        assert_eq!(Kind::of(name), None, "{name}");
        // A folder's name takes no bytes in a zip; the rest are refused.
        if !name.ends_with('/') {
            assert!(with(name, PNG).is_err(), "{name}");
        }
    }
}

#[test]
fn a_file_that_is_not_what_it_says_is_refused() {
    assert!(with("images/1.png", PNG).is_ok());
    assert!(with("images/1.png", b"<svg/>").is_err());
    assert!(with("images/1.gif", PNG).is_err());
    assert!(with("window/main.luau", &[0xff, 0xfe]).is_err());
    assert!(with("chat.json", b"{}").is_err());
    assert!(with("state.json", b"{").is_err());
    // A picture nobody sent, or that is the window's.
    for image in ["images/9.png", "window/main.luau"] {
        let chat = json!([{ "who": "agent", "image": image }]).to_string();
        assert!(with("chat.json", chat.as_bytes()).is_err(), "{image}");
    }
    for missing in [MANIFEST, "chat.json", "window/main.luau"] {
        let mut files = good();
        files.insert("window/style.luau".to_owned(), b"return {}".to_vec());
        files.remove(missing);
        assert!(Copy::from_bytes(&zipped(&files)).is_err(), "{missing}");
    }
}

#[test]
fn a_file_that_unpacks_too_large_is_refused() {
    let limit = usize::try_from(Kind::Source.limit()).unwrap();
    assert!(with("window/main.luau", &vec![b' '; limit]).is_ok());
    let error = with("window/main.luau", &vec![b' '; limit + 1]).unwrap_err();
    assert!(error.contains("too large"), "{error}");
    // Each fits, and together they do not.
    let mut files = good();
    let mut picture = PNG.to_vec();
    picture.resize(16 << 20, 0);
    for at in 0..4 {
        files.insert(format!("images/{at}.png"), picture.clone());
    }
    let zip = zipped(&files);
    assert!(zip.len() < 1 << 20);
    let error = Copy::from_bytes(&zip).unwrap_err();
    assert!(error.contains("too large"), "{error}");
}

#[test]
fn too_many_files_are_refused() {
    let mut files = good();
    for at in 0..=MAX_FILES {
        files.insert(format!("window/components/c{at}.luau"), Vec::new());
    }
    let error = Copy::from_bytes(&zipped(&files)).unwrap_err();
    assert!(error.contains("too many"), "{error}");
}

#[test]
fn a_second_end_does_not_hide_how_many_files_there_are() {
    let mut files = good();
    for at in 0..=MAX_FILES {
        files.insert(format!("window/components/c{at}.luau"), Vec::new());
    }
    let zip = zipped(&files);
    let end = zip.len() - 22;
    let list = &zip[end + 16..end + 20];
    let one = |size: u32, start: &[u8]| {
        let mut end = b"PK\x05\x06\0\0\0\0\x01\0\x01\0".to_vec();
        end.extend(size.to_le_bytes());
        end.extend(start);
        end.extend([0, 0]);
        end
    };
    let from = u32::from_le_bytes(list.try_into().unwrap());
    let whole = u32::try_from(zip.len()).unwrap();
    for decoy in [
        // A list that is not there, is empty, or ends before the record.
        one(46, &[0xff; 4]),
        one(46, &0_u32.to_le_bytes()),
        one(0, &whole.to_le_bytes()),
        one(46, list),
    ] {
        let error = Copy::from_bytes(&[zip.as_slice(), &decoy].concat()).unwrap_err();
        assert!(error.contains("damaged"), "{error}");
    }
    // One that takes the first record along in its list is read by itself:
    // the list holds one file, and so no manifest.
    let decoy = one(whole - from, list);
    assert!(Copy::from_bytes(&[zip.as_slice(), &decoy].concat()).is_err());
}

#[test]
fn a_zip_made_to_be_read_two_ways_is_refused() {
    let mut files = good();
    files.insert("images/1.png".to_owned(), PNG.to_vec());
    files.insert("images/2.png".to_owned(), PNG.to_vec());
    files.insert("window/components/A.luau".to_owned(), Vec::new());
    files.insert("window/components/b.luau".to_owned(), Vec::new());
    let zip = zipped(&files);
    assert!(Copy::from_bytes(&zip).is_ok());
    // The same name twice, and twice on a disk that ignores case.
    assert!(Copy::from_bytes(&replaced(&zip, b"images/2.png", b"images/1.png")).is_err());
    assert!(Copy::from_bytes(&replaced(&zip, b"ents/b.luau", b"ents/a.luau")).is_err());
    // Another name in the file's own header than in the list.
    let mut differs = zip.clone();
    let at = zip
        .windows(12)
        .position(|found| found == b"images/2.png")
        .unwrap();
    differs[at + 7] = b'3';
    assert!(Copy::from_bytes(&differs).is_err());
    // Something before it, after it, or missing from its end.
    assert!(Copy::from_bytes(&[b"#!/bin/sh\n", zip.as_slice()].concat()).is_err());
    assert!(Copy::from_bytes(&[zip.as_slice(), b"more"].concat()).is_err());
    assert!(Copy::from_bytes(&zip[..zip.len() - 1]).is_err());
    assert!(Copy::from_bytes(b"").is_err());
}

#[test]
fn a_link_is_refused() {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in good() {
        if name != "window/main.luau" {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&bytes).unwrap();
        }
    }
    zip.add_symlink(
        "window/main.luau",
        "/etc/passwd",
        SimpleFileOptions::default(),
    )
    .unwrap();
    let zip = zip.finish().unwrap().into_inner();
    assert!(Copy::from_bytes(&zip).is_err());
}

#[test]
fn a_newer_copy_asks_for_an_update() {
    let newer = json!({ "format": "simple-copy", "version": 2, "people": [] }).to_string();
    let mut files = good();
    files.insert(MANIFEST.to_owned(), newer.into_bytes());
    // Even with files this version knows nothing of.
    files.insert("people.json".to_owned(), b"[]".to_vec());
    let error = Copy::from_bytes(&zipped(&files)).unwrap_err();
    assert!(error.contains("newer version"), "{error}");
    let other = json!({ "format": "other", "version": 1 }).to_string();
    assert!(with(MANIFEST, other.as_bytes()).is_err());
}

#[test]
fn a_damaged_copy_never_panics() {
    let zip = zipped(&good());
    for at in 0..zip.len() {
        for bits in [0x01, 0x80, 0xff] {
            let mut bytes = zip.clone();
            bytes[at] ^= bits;
            let _ = Copy::from_bytes(&bytes);
        }
        assert!(Copy::from_bytes(&zip[..at]).is_err());
    }
}

#[test]
fn a_name_reads_as_one_line() {
    assert_eq!(line(" Ana\n\u{202e}from  Apple\u{0} "), "Ana from Apple");
    assert_eq!(line(&"a".repeat(500)).len(), super::MAX_LINE);
}

#[cfg(unix)]
#[test]
fn a_workflow_is_optional_and_outside_the_received_window() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    fs::create_dir(&window).unwrap();
    fs::write(window.join("main.luau"), "return mod {}").unwrap();
    fs::write(window.join("APP.md"), "private requirements").unwrap();
    let tr = Transcript::new("");
    let src = Source {
        window: Some(&window),
        ..source(&tr)
    };
    let to = dir.path().join("test.simple");
    src.write_ui(&to, false, super::Extras::default()).unwrap();
    assert!(Copy::read(&to).unwrap().workflow().is_none());
    let workflow =
        json!({"version":1,"title":"Test","instructions":"Summarize {{topic}}"}).to_string();
    src.write_ui(&to, true, super::Extras {
        workflow: Some(workflow.clone()),
        purpose: Some("Choose a trip".into()),
    })
    .unwrap();
    let copy = Copy::read(&to).unwrap();
    assert_eq!(copy.workflow(), Some(workflow.as_str()));
    assert_eq!(copy.purpose.as_deref(), Some("Choose a trip"));
    assert!(!copy.files.contains_key("window/APP.md"));
    assert!(!copy.files.contains_key("window/workflow.json"));
    // No schedule, shell command or existing local ID may ride along.
    assert!(
        src.write_ui(&to, true, super::Extras {
            workflow: Some(
                r#"{"version":1,"title":"bad","instructions":"Run","schedule":"daily"}"#.into()
            ),
            purpose: None
        })
        .is_err()
    );
    assert_eq!(Copy::read(&to).unwrap().workflow(), Some(workflow.as_str()));
    let mut malformed = good();
    malformed.insert("workflow.json".into(), workflow.into_bytes());
    assert!(Copy::from_bytes(&zipped(&malformed)).is_err());
}
