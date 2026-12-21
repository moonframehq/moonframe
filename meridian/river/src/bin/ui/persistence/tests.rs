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

    fn tally(&self) -> PathBuf {
        self.0.join(".meridian-tally/.meridian-tally.json")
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

fn click(host: &mut Host, target: &str, count: u64) -> io::Result<Value> {
    let mut request = json!({"event":"click","revision":host.revision,"target":target});
    if count != 1 {
        request["repeat"] = json!(count);
    }
    send(host, request)
}

fn total(reply: &Value, expected: i64) {
    assert_eq!(reply["error"], "");
    assert_eq!(
        reply["children"][0]["children"][1]["text"],
        expected.to_string()
    );
}

const ADD: &str = "button/1/0";
const SUBTRACT: &str = "button/1/1";
const UNDO: &str = "button/5/0";

#[test]
fn tally_bursts_keep_every_undo_step_and_restore_only_count_and_step() -> io::Result<()> {
    let home = Home::new()?;
    let mut host = home.open("tally")?;
    assert_eq!(click(&mut host, "button/3/1", 1)?["state"], "saved");
    let initial = frame(&host, true)?;
    let buttons = &initial["children"][1]["children"];
    assert_eq!(buttons[0]["repeatable"], true);
    assert!(buttons[1].get("repeatable").is_none());
    let added = click(&mut host, ADD, 32)?;
    assert_eq!(added["children"][1]["children"][1]["repeatable"], true);
    assert_eq!(added["revision"], 2);
    assert_eq!(added["state"], "saved");
    total(&added, 160);
    let app = host.app.as_ref().ok_or(io::ErrorKind::InvalidData)?;
    let Some(Data::List(history)) = app.shell().state_field("history") else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let expected = (0..32).map(|i| Some(i * 5));
    assert!(history.iter().map(Data::as_i64).eq(expected));
    assert_eq!(fs::read(home.tally())?, br#"{"count":160,"step":5}"#);
    let subtracted = click(&mut host, SUBTRACT, 2)?;
    assert_eq!(subtracted["revision"], 3);
    assert_eq!(subtracted["state"], "saved");
    total(&subtracted, 150);
    for expected in [155, 160, 155, 150] {
        total(&click(&mut host, UNDO, 1)?, expected);
    }
    drop(host);
    let mut reopened = home.open("tally")?;
    let restored = frame(&reopened, true)?;
    assert_eq!(restored["state"], "restored");
    total(&restored, 150);
    assert_ne!(click(&mut reopened, UNDO, 1)?["error"], "");
    total(&click(&mut reopened, ADD, 2)?, 160);
    Ok(())
}

#[test]
fn tally_stops_at_both_limits_and_rejects_initially_disabled_buttons() -> io::Result<()> {
    let cases = [(999_978, ADD, 999_998, 999_988), (23, SUBTRACT, 3, 13)];
    for (start, target, end, previous) in cases {
        let home = Home::new()?;
        Storage::open(&home.0, "tally")?.save(&Checkpoint::Tally {
            count: start,
            step: 10,
        })?;
        let mut host = home.open("tally")?;
        let saved = click(&mut host, target, 32)?;
        total(&saved, end);
        assert_eq!(saved["revision"], 1);
        assert_eq!(saved["state"], "saved");
        let rejected = click(&mut host, target, 2)?;
        assert_eq!(rejected, frame(&host, false)?);
        assert_eq!(rejected["revision"], 1);
        assert!(rejected["state"].is_null());
        total(&click(&mut host, UNDO, 1)?, previous);
        total(&click(&mut host, UNDO, 1)?, start);
        assert_ne!(click(&mut host, UNDO, 1)?["error"], "");
    }
    Ok(())
}

#[test]
fn malformed_stale_and_unsupported_repeats_leave_tally_usable() -> io::Result<()> {
    let home = Home::new()?;
    let mut host = home.open("tally")?;
    total(&click(&mut host, ADD, 1)?, 1);
    let unchanged = frame(&host, false)?;
    let counts = json!([null, false, -1, 0, 1, 2.0, "2", 33, [], {}]);
    for count in counts.as_array().ok_or(io::ErrorKind::InvalidData)? {
        let bad = json!({"event":"click","target":ADD,"revision":1,"repeat":count});
        assert_eq!(send(&mut host, bad)?, unchanged);
    }
    for target in [UNDO, "button/5/1", "button/3/2", "add", "button/9"] {
        assert_eq!(click(&mut host, target, 2)?, unchanged);
    }
    for request in [
        r#"{"event":"click","target":"button/1/0","revision":0,"repeat":2}"#,
        r#"{"event":"click","target":"button/1/0","revision":1,"repeat":2,"msg":"add"}"#,
        r#"{"event":"click","target":"button/1/0","revision":1,"repeat":2,"repe\u0061t":3}"#,
        r#"{"event":"click","target":"button/1/0","revision":1,"times":2}"#,
    ] {
        assert!(host.request(request.as_bytes()).is_none());
        assert_eq!(frame(&host, false)?, unchanged);
    }
    assert_eq!(fs::read(home.tally())?, br#"{"count":1,"step":1}"#);
    total(&click(&mut host, UNDO, 1)?, 0);
    Ok(())
}

#[test]
fn repeats_require_persistent_tally_and_local_string_actions() -> io::Result<()> {
    let home = Home::new()?;
    let tally = home.open("tally")?;
    let mut locked = home.open("tally")?;
    assert_eq!(frame(&locked, true)?["state"], "unavailable");
    assert_ne!(click(&mut locked, ADD, 2)?["error"], "");
    let persistence = tally
        .persistence
        .as_ref()
        .ok_or(io::ErrorKind::InvalidData)?;
    assert!(!persistence.repeatable(&Action::Send {
        to: None,
        msg: Data::map([("action", Data::String("add".into()))]),
    }));
    assert!(!home.tally().try_exists()?);

    let mut transient = Host::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/tally"))?;
    let before = frame(&transient, false)?;
    assert_eq!(click(&mut transient, ADD, 2)?, before);
    total(&click(&mut transient, ADD, 1)?, 1);

    let mut tasks = home.open("tasks")?;
    edit(&mut tasks, "Keep")?;
    let before = frame(&tasks, false)?;
    assert_eq!(click(&mut tasks, "button/2", 2)?, before);
    for event in ["change", "submit"] {
        let request = json!({"event":event,"target":"input:task","revision":1,"repeat":2});
        assert_eq!(send(&mut tasks, request)?, before);
    }
    assert!(!home.file().try_exists()?);
    assert_eq!(submit(&mut tasks)?["state"], "saved");
    Ok(())
}

#[test]
fn failed_burst_save_retires_vm_without_publishing_a_prefix() -> io::Result<()> {
    let home = Home::new()?;
    let mut host = home.open("tally")?;
    let before = frame(&host, false)?;
    fs::write(home.tally(), b"unexpected")?;
    assert_eq!(click(&mut host, ADD, 32)?, before);
    assert!(host.app.is_none());
    assert_eq!(fs::read(home.tally())?, b"unexpected");
    Ok(())
}

#[test]
fn changed_route_or_invalid_projection_aborts_before_any_save() -> io::Result<()> {
    let changed = r#"ui.button { "Subtract", msg = "subtract" }"#;
    for replacement in [changed, "ui.spacer()"] {
        let home = Home::new()?;
        let source = r#"
            return mod {
                init = function() return { count = 0, step = 1 } end,
                update = function(s) s.count += 1 end,
                view = function(s)
                    return ui.panel {
                        title = "Tally",
                        if s.count == 0 then ui.button { "Add", msg = "add" } else REPLACEMENT,
                    }
                end,
            }
        "#;
        let source = source.replace("REPLACEMENT", replacement);
        fs::write(home.0.join("main.luau"), source)?;
        let mut host = Host::persistent(&home.0, &home.0, "tally")?;
        let before = frame(&host, false)?;
        assert_eq!(click(&mut host, "button/0", 2)?, before);
        assert!(host.app.is_none());
        assert!(!home.tally().try_exists()?);
    }
    Ok(())
}
