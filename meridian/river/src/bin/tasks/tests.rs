use {
    super::{Host, OUTPUT, Store, serve, store::NAME},
    serde_json::{Value, json},
    std::{
        fs::{self, DirBuilder, OpenOptions},
        io::{self, Write},
        os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    },
};

const APP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/apps/tasks");
const ADD: &str = "{\"revision\":0,\"action\":\"add\",\"text\":\"morning tide\"}\n";

struct Home(PathBuf);

impl Home {
    fn new() -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let thread = std::thread::current().id();
        let path = std::env::temp_dir()
            .canonicalize()?
            .join(format!("m11-{}-{thread:?}-{stamp}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn file(&self) -> PathBuf {
        self.0.join(NAME)
    }

    fn seed(&self, bytes: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(self.file())?
            .write_all(bytes)
    }

    fn run(&self, requests: &[u8]) -> io::Result<Vec<Value>> {
        let mut output = Vec::new();
        serve(Path::new(APP), &self.0, requests, &mut output)?;
        output
            .split_inclusive(|b| *b == b'\n')
            .map(|line| {
                assert!(line.len() <= OUTPUT && line.ends_with(b"\n"));
                Ok(serde_json::from_slice(line)?)
            })
            .collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rejected(reply: &Value, revision: u64) {
    assert_eq!(reply["revision"], revision);
    assert!(reply["error"].as_str().is_some_and(|s| !s.is_empty()));
}

#[test]
fn workspace_round_trip_and_reindex() -> io::Result<()> {
    let home = Home::new()?;
    let input = format!("{ADD}{}\n", json!({"revision":1,"action":"toggle:1"}));
    let frames = home.run(input.as_bytes())?;
    assert_eq!(
        frames[0],
        json!({
            "title":"Tasks", "summary":"0 of 0 complete", "rows":[],
            "revision":0, "add":true, "clear":false, "error":""
        })
    );
    assert_eq!(frames[1]["summary"], "0 of 1 complete");
    assert_eq!(frames[1]["revision"], 1);
    assert_eq!(frames[1]["rows"][0]["done"], false);
    assert_eq!(
        frames[2],
        json!({
            "title":"Tasks", "summary":"1 of 1 complete", "revision":2,
            "rows":[{"label":"morning tide", "action":"toggle:1", "done":true}],
            "add":true, "clear":true, "error":""
        })
    );
    assert_eq!(home.file().metadata()?.mode() & 0o777, 0o600);
    let restored = home.run(
        br#"{"revision":0,"action":"toggle:1"}
{"revision":1,"action":"toggle:1"}
{"revision":2,"action":"add","text":"fog: \"north\""}
{"revision":3,"action":"clear"}
{"revision":4,"action":"toggle:2"}
"#,
    )?;
    let mut expected = frames[2].clone();
    expected["revision"] = json!(0);
    assert_eq!(restored[0], expected);
    assert_eq!(restored[1], frames[1]);
    assert_eq!(restored[2], frames[2]);
    assert_eq!(restored[3]["summary"], "1 of 2 complete");
    assert_eq!(
        restored[4]["rows"],
        json!([{"label":"fog: \"north\"", "done":false, "action":"toggle:1"}])
    );
    assert_eq!(restored[4]["clear"], false);
    rejected(&restored[5], 4);
    assert_eq!(home.run(b"")?[0]["rows"], restored[4]["rows"]);
    Ok(())
}

#[test]
fn reject_invalid_and_stale_requests_without_writes() -> io::Result<()> {
    let home = Home::new()?;
    let mut input = br#"null
{"revision":0,"action":"edit"}
{"revision":0,"action":"clear"}
{"revision":0,"action":"toggle:1"}
{"revision":0,"action":"add"}
{"revision":0,"action":"add","text":true}
{"revision":0,"action":"add","text":"a","path":"other"}
{"revision":1,"revision":0,"action":"add","text":"a"}
{"revision":0.0,"action":"add","text":"a"}
{"revision":1,"action":"add","text":"a"}
"#
    .to_vec();
    for text in [
        "",
        "  ",
        "a\nb",
        "a\rb",
        "a\0b",
        "a\u{2028}b",
        &"é".repeat(61),
    ] {
        let request = json!({"revision":0, "action":"add", "text":text});
        writeln!(input, "{request}")?;
    }
    input.extend_from_slice(b"\xff\n");
    let replies = home.run(&input)?;
    let requests = input.split_inclusive(|b| *b == b'\n').count();
    assert_eq!(replies.len(), 1 + requests);
    for frame in &replies[1..] {
        rejected(frame, 0);
        assert_eq!(frame["rows"], json!([]));
    }
    assert!(!home.file().try_exists()?);

    let mut host = Host::open(Path::new(APP), &home.0)?;
    assert!(host.request(ADD.as_bytes()).is_ok());
    let before = home.file().metadata()?.ino();
    for line in [
        ADD,
        r#"{"revision":0,"action":"toggle:1"}"#,
        r#"{"revision":1,"action":"toggle:01"}"#,
        r#"{"revision":1,"action":"toggle:1","text":"x"}"#,
        r#"{"revision":1,"action":"clear"}"#,
    ] {
        assert!(host.request(line.as_bytes()).is_err());
        assert_eq!(host.revision, 1);
        assert_eq!(home.file().metadata()?.ino(), before);
    }
    Ok(())
}

#[test]
fn discard_whole_oversized_frame_and_unterminated_tail() -> io::Result<()> {
    let home = Home::new()?;
    let mut input = vec![b' '; 1025 - ADD.len()];
    input.extend_from_slice(ADD.as_bytes());
    input.resize(input.len() + 1024 - ADD.len(), b' ');
    input.extend_from_slice(ADD.as_bytes());
    input.extend_from_slice(br#"{"revision":1,"action":"toggle:1"}"#);
    let frames = home.run(&input)?;
    rejected(&frames[1], 0);
    assert_eq!(frames[2]["revision"], 1);
    rejected(&frames[3], 1);
    assert_eq!(frames[3]["rows"], frames[2]["rows"]);
    Ok(())
}

#[test]
fn rendered_capacity_and_utf8_byte_limit() -> io::Result<()> {
    let home = Home::new()?;
    let mut input = Vec::new();
    let text = "é".repeat(60);
    for revision in 0..=24 {
        let request = json!({"revision":revision,"action":"add","text":text});
        writeln!(input, "{request}")?;
    }
    let frames = home.run(&input)?;
    assert_eq!(frames[23]["add"], true);
    assert_eq!(frames[24]["add"], false);
    assert_eq!(frames[24]["rows"][23]["label"], text);
    rejected(&frames[25], 24);
    let frames = home.run(
        br#"{"revision":0,"action":"toggle:24"}
{"revision":1,"action":"clear"}
"#,
    )?;
    assert_eq!(frames[0]["add"], false);
    assert_eq!(frames[1]["summary"], "1 of 24 complete");
    assert_eq!(frames[2]["add"], true);
    Ok(())
}

#[test]
fn damaged_storage_is_never_reinitialized() -> io::Result<()> {
    for bytes in [
        Vec::new(),
        vec![b' '; 8193],
        b"[".to_vec(),
        br#"[["bad",1]]"#.to_vec(),
        br#"[["two\nlines",true]]"#.to_vec(),
        serde_json::to_vec(&[("a", false); 25])?,
        serde_json::to_vec(&[("x".repeat(121), true)])?,
    ] {
        let home = Home::new()?;
        home.seed(&bytes)?;
        for frame in home.run(ADD.as_bytes())? {
            rejected(&frame, 0);
        }
        assert_eq!(fs::read(home.file())?, bytes);
    }
    Ok(())
}

#[test]
fn refuse_redirects_and_public_storage() -> io::Result<()> {
    let home = Home::new()?;
    let other = Home::new()?;
    other.seed(b"[]")?;
    let link = home.0.join("redirect");
    symlink(&other.0, &link)?;
    assert!(Store::open(&link).is_err());
    assert!(Store::open(&link.join("..").join("redirect")).is_err());
    assert!(Store::open(Path::new(".")).is_err());
    symlink(other.file(), home.file())?;
    assert!(Store::open(&home.0).is_err());
    fs::remove_file(home.file())?;
    fs::hard_link(other.file(), home.file())?;
    assert!(Store::open(&home.0).is_err());
    fs::remove_file(home.file())?;
    assert_eq!(fs::read(other.file())?, b"[]");
    home.seed(b"[]")?;
    fs::set_permissions(home.file(), fs::Permissions::from_mode(0o644))?;
    assert!(Store::open(&home.0).is_err());
    fs::remove_file(home.file())?;
    fs::set_permissions(&home.0, fs::Permissions::from_mode(0o755))?;
    assert!(Store::open(&home.0).is_err());
    Ok(())
}

#[test]
fn writer_conflict_rolls_back_the_workspace() -> io::Result<()> {
    let home = Home::new()?;
    let mut host = Host::open(Path::new(APP), &home.0)?;
    assert!(Store::open(&home.0).is_err());
    assert!(host.request(ADD.as_bytes()).is_ok());
    let toggle = br#"{"revision":1,"action":"toggle:1"}"#;
    let saved = fs::read(home.file())?;
    fs::write(home.file(), b"damaged")?;
    assert!(host.request(toggle).is_err());
    assert_eq!(host.revision, 1);
    assert_eq!(host.view.rows, [("morning tide".to_owned(), false)]);
    assert_eq!(fs::read(home.file())?, b"damaged");
    fs::write(home.file(), saved)?;
    assert!(host.request(toggle).is_ok());
    assert_eq!(host.view.rows, [("morning tide".to_owned(), true)]);
    Ok(())
}
