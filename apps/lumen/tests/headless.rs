#![cfg(all(feature = "fixture", feature = "headless"))]

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Output, Stdio},
};

use serde_json::Value;

fn cli() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lm"));
    command.env_clear().env("OPENAI_MODEL", "gpt-5.4");
    command
}

fn run(args: &[&str], stdin: &str, turns: &str) -> Output {
    let mut mock = Command::new(
        std::path::Path::new(env!("CARGO_BIN_EXE_lm"))
            .with_file_name(format!("lm-mock{}", std::env::consts::EXE_SUFFIX)),
    )
    .args(["lumen", turns, "--burst"])
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    let url = BufReader::new(mock.stdout.take().unwrap())
        .lines()
        .next()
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
        .unwrap();
    let output = lm.wait_with_output().unwrap();
    if !output.status.success() {
        let _ = mock.kill();
    }
    let status = mock.wait().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(status.success());
    output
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
        let output = cli().args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}
