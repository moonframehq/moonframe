//! Run the standalone binary against a disposable chat protocol peer.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    herdr_chat_protocol::{
        Change, ClientMessage, Command, Cursor, ENDPOINT_ENV, EndpointId, Entry, EntryId,
        EntryKind, ServerMessage, Status, Transcript, TurnEnd, TurnSummary, automation::chat_key,
        endpoint_address, read_frame, write_frame,
    },
    serde_json::{Value, json},
    sheprd_client::private_endpoint::Listener,
    std::{fs, os::unix::fs::PermissionsExt, process::Command as Process},
};

#[test]
fn workflow_cli() -> std::io::Result<()> {
    if std::env::var_os("MOONFRAME_WORKFLOW_PEER").is_some() {
        serve();
        return Ok(());
    }
    let dir = tempfile::tempdir_in("/tmp")?;
    let path = dir.path();
    // A dash-based compiler wrapper can drop hyphenated variables. Prefer
    // Cargo's runtime path and keep its build-time path for direct test runs.
    let exe = std::env::var_os("CARGO_BIN_EXE_moonframe-workflow")
        .or_else(|| option_env!("CARGO_BIN_EXE_moonframe-workflow").map(Into::into))
        .ok_or_else(|| {
            std::io::Error::other("Run this test with cargo test -p moonframe-chat --test workflow")
        })?;
    let runner = path.join("runner");
    if fs::hard_link(&exe, &runner).is_err() {
        fs::copy(exe, &runner)?;
    }
    let helper = path.join("sheprd-acp");
    fs::write(
        &helper,
        "#!/bin/sh\nexport TEST_WORKFLOW_ARGS=\"$*\"\nexec \"$MOONFRAME_WORKFLOW_PEER\" --exact workflow_cli\n",
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    let goose = path.join("goose");
    fs::write(
        &goose,
        "#!/bin/sh\n[ \"$1\" = acp ] && [ \"$2\" = --help ] && echo 'goose acp'\n",
    )
    .unwrap();
    fs::set_permissions(&goose, fs::Permissions::from_mode(0o700)).unwrap();
    let spec = json!({"version":1,"title":"Report","instructions":"Read {{topic}}","agent":"claude","fields":["summary"],"retries":1});
    fs::write(path.join("test.json"), spec.to_string()).unwrap();
    let run = |flags: &[&str]| {
        let out = Process::new(&runner)
            .env("HOME", path)
            .env("XDG_STATE_HOME", path)
            .env("PATH", path)
            .env("MOONFRAME_WORKFLOW_PEER", std::env::current_exe().unwrap())
            .current_dir(path)
            .args(["run", "--file", "test.json", "--timeout", "5"])
            .args(flags)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.success(), v["ok"] == true, "{v}");
        v
    };
    assert_eq!(run(&[])["ok"], false);
    let dry = run(&["--param", "topic=work", "--dry-run"]);
    assert!(dry["prompt"].as_str().unwrap().contains("Read work"));
    assert!(!path.join("asked").exists());
    let result = run(&["--param", "topic=work"]);
    assert_eq!(result["output"]["summary"], "ready", "{result}");
    assert_eq!(result["attempts"], 2);
    assert!(path.join("asked").exists());
    let result = run(&["--param", "topic=work", "--agent", "goose"]);
    assert_eq!(result["output"]["summary"], "ready", "{result}");
    assert_eq!(result["agent"], "goose");
    Ok(())
}

fn serve() {
    let endpoint: EndpointId = std::env::var(ENDPOINT_ENV).unwrap().parse().unwrap();
    let listener = Listener::bind(&endpoint_address(&endpoint).unwrap()).unwrap();
    let (mut reader, mut writer, _closer) = listener.accept().unwrap().split().unwrap();
    let args = std::env::var("TEST_WORKFLOW_ARGS").unwrap();
    let mut tr = if args.contains("--name Goose -- ") {
        assert!(args.ends_with("/goose acp"));
        assert_eq!(std::env::var("GOOSE_MODE").unwrap(), "approve");
        Transcript::new("Goose")
    } else {
        assert!(args.ends_with("--choose claude -- --permission-mode default"));
        Transcript::new("Claude")
    };
    tr.status = Status::Idle;
    tr.session = Some(serde_json::from_value(json!({"id":"test","cwd":"/tmp"})).unwrap());
    let mut cursor = Cursor::new_epoch();
    assert!(matches!(
        read_frame::<_, ClientMessage>(&mut reader).unwrap(),
        Some(ClientMessage::Hello { .. })
    ));
    write_frame(&mut writer, &ServerMessage::Snapshot {
        cursor,
        transcript: Box::new(tr.clone()),
    })
    .unwrap();
    for response in ["{}", r#"{"summary":"ready"}"#] {
        let Some(ClientMessage::Command {
            id,
            command:
                Command::BoundPrompt {
                    key,
                    text,
                    idle_only,
                    endpoint: target,
                    ..
                },
        }) = read_frame(&mut reader).unwrap()
        else {
            panic!("unbound workflow")
        };
        assert!(idle_only && target == endpoint);
        assert_eq!(Some(key), chat_key(&endpoint, &tr));
        if response == "{}" {
            assert!(text.contains("Read work"));
            fs::write("asked", "").unwrap();
        } else {
            assert!(text.contains("Reformat") && !text.contains("Read work"));
        }
        for kind in [
            EntryKind::User {
                text,
                files: 0,
                note: None,
                guest: None,
            },
            EntryKind::Agent {
                text: response.into(),
            },
            EntryKind::Turn(TurnSummary {
                end: TurnEnd::Done,
                duration_ms: 1,
                ended_ms: None,
                patch: None,
                tokens: None,
            }),
        ] {
            let change = Change::Push {
                entry: Entry {
                    id: EntryId(tr.entries.len() as u64 + 1),
                    kind,
                },
            };
            tr.apply(&change).unwrap();
            cursor.seq += 1;
            write_frame(&mut writer, &ServerMessage::Change { change, cursor }).unwrap();
        }
        write_frame(&mut writer, &ServerMessage::Ack { id, rejected: None }).unwrap();
    }
}
