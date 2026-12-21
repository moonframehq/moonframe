use {
    super::*,
    serde_json::{Value, json},
    std::{
        fs::{self, DirBuilder, OpenOptions},
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    },
};

struct Home(PathBuf);

impl Home {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().canonicalize()?.join(format!(
            "meridian-persistence-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn file(&self) -> PathBuf {
        self.0.join(".meridian-tasks.json")
    }

    fn open(&self, id: &str) -> io::Result<Host> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps").join(id);
        Host::persistent(&root, &self.0, id)
    }

    fn seed(&self, bytes: &[u8]) -> io::Result<()> {
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(self.file())?
            .write_all(bytes)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn frame(host: &Host, ok: bool) -> io::Result<Value> {
    let mut bytes = Vec::new();
    host.scene.reply(&mut bytes, ok)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn send(host: &mut Host, request: Value) -> io::Result<Value> {
    let ok = host.request(&serde_json::to_vec(&request)?).is_some();
    frame(host, ok)
}

fn edit(host: &mut Host, value: &str) -> io::Result<Value> {
    let revision = host.revision;
    send(
        host,
        json!({"event":"change","revision":revision,"target":"input:task","value":value}),
    )
}

fn submit(host: &mut Host) -> io::Result<Value> {
    let revision = host.revision;
    send(
        host,
        json!({"event":"submit","revision":revision,"target":"input:task"}),
    )
}

fn target(frame: &Value, kind: &str) -> io::Result<String> {
    frame["children"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["kind"] == kind))
        .and_then(|n| n["target"].as_str())
        .map(str::to_owned)
        .ok_or(io::ErrorKind::InvalidData.into())
}

#[test]
fn legacy_tasks_reopen_and_drafts_never_reach_disk() -> io::Result<()> {
    let home = Home::new()?;
    let initial = br#"[["North",true]]"#;
    home.seed(initial)?;
    let mut host = home.open("tasks")?;
    let restored = frame(&host, true)?;
    assert_eq!(restored["state"], "restored");
    assert!(edit(&mut host, "North")?["state"].is_null());
    assert_eq!(fs::read(home.file())?, initial);
    let added = submit(&mut host)?;
    assert_eq!(added["state"], "saved");
    let stale = send(
        &mut host,
        json!({"event":"submit","revision":1,"target":"input:task"}),
    )?;
    assert!(stale["state"].is_null());
    assert_ne!(stale["error"], "");
    let first = target(&added["children"][3], "checkbox")?;
    let toggled = send(
        &mut host,
        json!({"event":"click","revision":2,"target":first}),
    )?;
    assert_eq!(toggled["state"], "saved");
    edit(&mut host, "do not persist")?;
    drop(host);
    assert_eq!(
        fs::read(home.file())?,
        br#"[["North",false],["North",false]]"#
    );
    let scene = frame(&home.open("tasks")?, true)?;
    assert_eq!(scene["children"], toggled["children"]);
    Ok(())
}

#[test]
fn queued_clear_survives_adding_a_row() -> io::Result<()> {
    let home = Home::new()?;
    home.seed(br#"[["First",true]]"#)?;
    let mut host = home.open("tasks")?;
    let before = edit(&mut host, "Next")?;
    let clear = before["children"]
        .as_array()
        .and_then(|children| {
            children
                .iter()
                .find(|item| item["label"] == "Clear completed")
        })
        .ok_or(io::ErrorKind::InvalidData)?;
    assert_eq!(clear["disabled"], false);
    let after = submit(&mut host)?;
    let cleared = send(
        &mut host,
        json!({
            "event": "click", "target": clear["target"], "revision": after["revision"],
        }),
    )?;
    assert_eq!(cleared["state"], "saved");
    assert_eq!(fs::read(home.file())?, br#"[["Next",false]]"#);
    Ok(())
}

#[test]
fn simultaneous_writers_are_isolated_and_read_only_windows_cannot_dispatch() -> io::Result<()> {
    let home = Home::new()?;
    let mut tasks = home.open("tasks")?;
    let mut tally = home.open("tally")?;
    let mut second = home.open("tasks")?;
    assert_eq!(frame(&second, true)?["state"], "unavailable");
    assert_ne!(edit(&mut second, "blocked")?["error"], "");
    edit(&mut tasks, "Go")?;
    assert_eq!(submit(&mut tasks)?["state"], "saved");
    assert_eq!(frame(&tally, true)?["state"], Value::Null);
    assert_eq!(frame(&home.open("tally")?, true)?["state"], "unavailable");
    assert_eq!(tally.revision, 0);
    assert!(tally.request(b"{}").is_none());
    Ok(())
}

#[test]
fn storage_failure_never_publishes_candidate_or_acknowledges_save() -> io::Result<()> {
    let home = Home::new()?;
    let mut tasks = home.open("tasks")?;
    let last = edit(&mut tasks, "Keep draft")?;
    home.seed(b"unexpected")?;
    let rejected = submit(&mut tasks)?;
    assert_eq!(rejected["children"], last["children"]);
    assert_eq!(rejected["revision"], last["revision"]);
    assert_ne!(rejected["error"], "");
    assert!(rejected["state"].is_null());
    assert_ne!(edit(&mut tasks, "stale")?["error"], "");
    drop(tasks);
    assert_eq!(frame(&home.open("tasks")?, true)?["state"], "unavailable");
    assert_eq!(fs::read(home.file())?, b"unexpected");
    Ok(())
}
