#![cfg(all(feature = "fixture", feature = "headless"))]

use std::{
    io::BufRead,
    process::{Output, Stdio},
    time::Duration,
};

use {
    serde_json::Value,
    tokio::{
        io::{AsyncWriteExt, BufReader},
        process::Command,
    },
};

fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), future)
                .await
                .expect("CLI or fixture timed out")
        })
}

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lm"));
    command
        .kill_on_drop(true)
        // An inherited pipe that stays open would block the prompt reader.
        .stdin(Stdio::null())
        .env_clear()
        .env("OPENAI_MODEL", "gpt-5.4");
    command
}

fn run(args: &[&str], stdin: &str, turns: &str) -> Output {
    replay(args, stdin, turns, "--burst")
}

fn replay(args: &[&str], stdin: &str, turns: &str, mode: &str) -> Output {
    bounded(async {
        use tokio::io::AsyncBufReadExt;
        let mut mock = Command::new(
            std::path::Path::new(env!("CARGO_BIN_EXE_lm"))
                .with_file_name(format!("lm-mock{}", std::env::consts::EXE_SUFFIX)),
        )
        .kill_on_drop(true)
        .args(["lumen", turns, mode])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
        let url = BufReader::new(mock.stdout.take().unwrap())
            .lines()
            .next_line()
            .await
            .unwrap()
            .unwrap();
        let mut lm = cli()
            .args(args)
            .env("OPENAI_BASE_URL", url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        lm.stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .await
            .unwrap();
        let output = lm.wait_with_output().await.unwrap();
        if !output.status.success() {
            let _ = mock.kill().await;
        }
        let status = mock.wait().await.unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(status.success());
        output
    })
}

#[test]
fn one_shot_works_from_a_pipe_or_argument() {
    let expected =
        "ADGJMPSV checked. The input is valid.\n\nBEHKNQTW confirmed. The review is complete.";
    let plain = run(&["-p"], "Review example 001", "1");
    assert_eq!(plain.stdout, format!("{expected}\n").as_bytes());
    let output = run(&["-p", "--json", "Review example 001"], "", "1");
    let events: Vec<Value> = output
        .stdout
        .as_slice()
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(events[0]["type"], "delta");
    assert_eq!(events.last().unwrap()["text"], expected);
}

#[test]
fn session_replays_history_and_finishes_each_stream_before_eof() {
    let output = run(
        &["--headless"],
        "{\"prompt\":\"Review example 001\"}\n{\"prompt\":\"Review example 002\"}\n",
        "2",
    );
    let mut pending = String::new();
    let mut events = output.stdout.as_slice().lines();
    assert_eq!(events.next().unwrap().unwrap(), r#"{"type":"ready"}"#);
    let mut turns = 0;
    for line in events {
        let event: Value = serde_json::from_str(&line.unwrap()).unwrap();
        match event["type"].as_str().unwrap() {
            "delta" => pending.push_str(event["text"].as_str().unwrap()),
            "done" => {
                assert!(!pending.is_empty());
                assert_eq!(pending, event["text"]);
                pending.clear();
                turns += 1;
            },
            _ => panic!("unexpected event"),
        }
    }
    assert_eq!(turns, 2);
    assert!(pending.is_empty());
}

#[test]
fn refuses_missing_credentials_invalid_input_and_remote_plaintext() {
    for args in [
        &["-p", "hello"][..],
        &["-p", "--base-url", "http://example.com/v1", "hello"],
        &["-p", "--base-url", "http://127.0.0.1/v1", "  "],
        &["-p", "--model"],
    ] {
        let output = bounded(async { cli().args(args).output().await.unwrap() });
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn read_tool_reaches_the_provider_and_continues_the_same_session() {
    let dir = tempfile::tempdir().unwrap();
    for n in 1..=2 {
        std::fs::write(
            dir.path().join(format!("sample-{n:03}.txt")),
            format!("LUMEN_FILE_{n:03}_VERIFIED"),
        )
        .unwrap();
    }
    let result = replay(
        &["--headless", "--workspace", dir.path().to_str().unwrap()],
        r#"{"prompt":"Review example 001"}
{"prompt":"Review example 002"}
"#,
        "2",
        "--read-file",
    );
    let events: Vec<Value> = result
        .stdout
        .as_slice()
        .lines()
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    let tools: Vec<_> = events.iter().filter(|e| e["type"] == "tool").collect();
    assert_eq!(tools.len(), 2);
    for (i, event) in tools.into_iter().enumerate() {
        assert_eq!(event["success"], true);
        assert_eq!(event["name"], "read_file");
        assert_eq!(event["path"], format!("sample-{:03}.txt", i + 1));
    }
    assert_eq!(events.last().unwrap()["type"], "done");
    assert!(
        !String::from_utf8(result.stdout)
            .unwrap()
            .contains("LUMEN_FILE_")
    );
}

#[test]
fn rejects_create_permission_without_a_directory() {
    let result = bounded(async {
        cli()
            .args(["--headless", "--allow-create"])
            .output()
            .await
            .unwrap()
    });
    assert!(!result.status.success());
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("requires --workspace")
    );
}
