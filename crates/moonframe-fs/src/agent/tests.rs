#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{grant, *},
    crate::dir::Entry,
    serde_json::{Value, json},
    std::{
        io::Cursor,
        time::{Duration, UNIX_EPOCH},
    },
};

fn entry(name: &str, dir: bool, size: u64, secs: u64, hidden: bool) -> Entry {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_owned())
        .filter(|_| !dir);
    Entry {
        id: 0,
        born: 0,
        #[cfg(all(feature = "desktop", unix))]
        stamp: None,
        provisional: false,
        name: name.into(),
        folded: name.to_lowercase(),
        path: format!("/x/{name}"),
        dir,
        package: false,
        symlink: false,
        hidden,
        kind: if dir {
            "Folder".into()
        } else {
            extension.clone().unwrap_or_default()
        },
        extension,
        size: (!dir).then_some(size),
        modified: Some(UNIX_EPOCH + Duration::from_secs(secs)),
    }
}

fn input(show_hidden: bool) -> Input {
    let a = vec![
        entry("a.png", false, 100, 10, false),
        entry("b.png", false, 300, 20, false),
        entry("c.txt", false, 5, 30, false),
        entry("sub", true, 0, 40, false),
        entry(".secret", false, 9, 50, true),
    ];
    let b = vec![
        entry("a.png", false, 100, 10, false),
        entry("b.png", false, 301, 20, false),
        entry("d.txt", false, 1, 5, false),
    ];
    Input {
        active: "/a".into(),
        show_hidden,
        dirs: vec![
            DirInput {
                path: "/a".into(),
                entries: Some(Arc::new(a)),
                error: None,
            },
            DirInput {
                path: "/b".into(),
                entries: Some(Arc::new(b)),
                error: None,
            },
            DirInput {
                path: "/c".into(),
                entries: None,
                error: None,
            },
        ],
    }
}

fn ask(dir: &std::path::Path, token: &str, calls: &[Value]) -> Vec<Value> {
    let mut text = String::new();
    for c in calls {
        text.push_str(&format!("{c}\n"));
    }
    let mut out = Vec::new();
    serve(dir, token, Cursor::new(text), &mut out).unwrap_or_default();
    String::from_utf8(out)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn tool(id: u64, name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
}

fn shared() -> (tempfile::TempDir, String) {
    let tmp = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
    let dir = tmp.path().join("app");
    grant::private_dir(&dir).unwrap_or_default();
    grant::write_private(
        &grant::snapshot_path(&dir),
        &Snapshot::build(&input(false)).encode(),
    )
    .unwrap_or_default();
    let token = grant::mint(&dir).unwrap_or_default();
    (tmp, token)
}

fn result(r: &Value) -> &Value {
    &r["result"]["structuredContent"]
}

#[test]
fn snapshot_round_trips_and_hides_hidden() {
    let snap = Snapshot::build(&input(false));
    assert_eq!(Snapshot::decode(&snap.encode()).as_ref(), Some(&snap));
    assert!(snap.folders[0].items.iter().all(|i| !i.hidden));
    assert!(snap.folders[2].loading);
    let shown = Snapshot::build(&input(true));
    assert!(shown.folders[0].items.iter().any(|i| i.name == ".secret"));
}

#[test]
fn protocol_lists_tools_and_pages() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let r = ask(&dir, &token, &[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        tool(
            3,
            "cabinet_list",
            json!({"limit": 2, "sort": "size", "descending": true}),
        ),
        tool(
            4,
            "cabinet_list",
            json!({"limit": 2, "offset": 2, "sort": "size", "descending": true}),
        ),
    ]);
    assert_eq!(r.len(), 4, "a notification gets no reply");
    assert_eq!(r[0]["result"]["serverInfo"]["name"], "moonframe-cabinet");
    let names: Vec<_> = r[1]["result"]["tools"]
        .as_array()
        .map(|t| t.iter().filter_map(|t| t["name"].as_str()).collect())
        .unwrap_or_default();
    assert!(names.iter().all(|n| n.starts_with("cabinet_")) && names.len() == 5);
    assert_eq!(result(&r[2])["total"], 4);
    assert_eq!(result(&r[2])["items"][0]["name"], "b.png");
    assert_eq!(result(&r[2])["next_offset"], 2);
    assert_eq!(result(&r[3])["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(result(&r[3])["next_offset"], Value::Null);
}

#[test]
fn filters_summary_select_and_compare() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let r = ask(&dir, &token, &[
        tool(
            1,
            "cabinet_list",
            json!({"filter": {"extensions": ["PNG"], "min_size": 200}}),
        ),
        tool(2, "cabinet_summary", json!({})),
        tool(
            3,
            "cabinet_select",
            json!({"names": ["a.png", "zzz"], "filter": {"type": "file"}}),
        ),
        tool(4, "cabinet_compare", json!({"a": "/a", "b": "/b"})),
        tool(
            5,
            "cabinet_compare",
            json!({"a": "/a", "b": "/b", "section": "changed", "ignore_modified": true}),
        ),
        tool(6, "cabinet_folders", json!({})),
    ]);
    assert_eq!(result(&r[0])["total"], 1);
    assert_eq!(result(&r[1])["total_bytes"], 405);
    assert_eq!(result(&r[1])["dirs"], 1);
    assert_eq!(result(&r[1])["largest"][0]["name"], "b.png");
    assert_eq!(result(&r[2])["selection"]["count"], 1);
    assert_eq!(result(&r[2])["missing_names"], json!(["zzz"]));
    let c = result(&r[3]);
    assert_eq!(c["counts"]["only_in_a"], 2);
    assert_eq!(c["counts"]["only_in_b"], 1);
    assert_eq!(c["counts"]["changed"], 1);
    assert_eq!(c["changed"][0]["other"]["size"], 301);
    assert_eq!(result(&r[4])["changed"][0]["name"], "b.png");
    assert!(result(&r[4]).get("same").is_none());
    assert_eq!(result(&r[5])["folders"][2]["loading"], true);
}

#[test]
fn rejects_what_is_not_a_shown_folder_or_a_bad_request() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let r = ask(&dir, &token, &[
        tool(1, "cabinet_list", json!({"folder": "/etc"})),
        tool(2, "cabinet_list", json!({"folder": "/a/../../etc"})),
        tool(3, "cabinet_list", json!({"filter": {"shell": "ls"}})),
        tool(4, "cabinet_list", json!({"limit": -1})),
        tool(5, "cabinet_select", json!({})),
        tool(6, "run_shell", json!({})),
        json!({"jsonrpc":"2.0","id":7,"method":"resources/read"}),
    ]);
    for (i, reply) in r.iter().take(6).enumerate() {
        assert_eq!(reply["result"]["isError"], true, "call {}", i + 1);
    }
    assert_eq!(r[6]["error"]["code"], -32601);
}

#[test]
fn limit_is_capped() {
    let (tmp, token) = shared();
    let r = ask(&tmp.path().join("app"), &token, &[tool(
        1,
        "cabinet_list",
        json!({"limit": 100000}),
    )]);
    assert_eq!(result(&r[0])["items"].as_array().map(Vec::len), Some(4));
    assert_eq!(
        query::page(&json!({"limit": 100000})).map(|p| p.1),
        Ok(query::MOST_LIMIT)
    );
}

#[test]
fn bad_tokens_and_revoked_tokens_see_nothing() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let call = [tool(1, "cabinet_folders", json!({}))];
    for bad in ["", "../sessions", &"0".repeat(32), &token.to_uppercase()] {
        let r = ask(&dir, bad, &call);
        assert_eq!(r[0]["result"]["isError"], true, "token {bad:?}");
        assert!(!r[0].to_string().contains("/a"));
    }
    grant::revoke(&dir, &token);
    let r = ask(&dir, &token, &call);
    assert_eq!(r[0]["result"]["isError"], true);
}

#[test]
fn ending_a_session_revokes_its_token_and_only_its_own() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let other = grant::mint(&dir).unwrap_or_default();
    ask(&dir, &token, &[]);
    assert!(!grant::check(&dir, &token));
    assert!(grant::check(&dir, &other));
}

#[test]
fn oversized_and_garbled_lines_are_answered_without_dying() {
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let mut text = "x".repeat((1 << 20) + 10);
    text.push('\n');
    text.push_str("not json\n");
    text.push_str(&format!("{}\n", tool(1, "cabinet_folders", json!({}))));
    let mut out = Vec::new();
    serve(&dir, &token, Cursor::new(text), &mut out).unwrap_or_default();
    let lines: Vec<Value> = String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert_eq!(lines[0]["error"]["code"], -32600);
    assert_eq!(lines[1]["error"]["code"], -32700);
    assert!(lines[2]["result"]["structuredContent"].is_object());
}

#[test]
fn opt_in_is_off_and_turning_off_revokes() {
    let tmp = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
    let dir = tmp.path().join("app-1");
    let mut share = Share::default();
    assert!(!share.enabled());
    share.publish(input(false)); // no-op, writes nothing
    assert!(!dir.exists());
    share.set_enabled_in(true, dir.clone());
    assert!(share.enabled());
    share.publish(input(false));
    let snap = grant::snapshot_path(&dir);
    for _ in 0..200 {
        if snap.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(snap.exists());
    let token = grant::mint(&dir).unwrap_or_default();
    let r = ask(&dir, &token, &[tool(1, "cabinet_folders", json!({}))]);
    // `ask` ended the session; mint again to test the share's revoke.
    assert!(result(&r[0])["folders"].is_array());
    let token = grant::mint(&dir).unwrap_or_default();
    share.set_enabled(false);
    assert!(!snap.exists());
    assert!(!grant::check(&dir, &token));
    assert!(!share.enabled());
    share.publish(input(false));
    assert!(!snap.exists());
}

#[cfg(unix)]
#[test]
fn files_and_folders_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, token) = shared();
    let dir = tmp.path().join("app");
    let mode = |p: &std::path::Path| {
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0)
    };
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&grant::snapshot_path(&dir)), 0o600);
    assert_eq!(mode(&grant::sessions(&dir).join(token)), 0o600);
}

#[test]
#[ignore = "benchmark: cargo test -p moonframe-fs --release agent -- --ignored --nocapture"]
fn bench_queries_on_a_large_folder() {
    let entries: Vec<Entry> = (0..20_000)
        .map(|i| {
            entry(
                &format!("file{i}.{}", ["png", "txt", "rs"][i % 3]),
                false,
                i as u64 * 7,
                i as u64,
                false,
            )
        })
        .collect();
    let input = Input {
        active: "/big".into(),
        show_hidden: false,
        dirs: vec![DirInput {
            path: "/big".into(),
            entries: Some(Arc::new(entries)),
            error: None,
        }],
    };
    let t = std::time::Instant::now();
    let snap = Snapshot::build(&input);
    let bytes = snap.encode();
    println!("build+encode 20k: {:?}, {} bytes", t.elapsed(), bytes.len());
    let t = std::time::Instant::now();
    let snap = Snapshot::decode(&bytes);
    println!("decode 20k: {:?}", t.elapsed());
    let Some(snap) = snap else {
        return;
    };
    let t = std::time::Instant::now();
    let _ = query::list(
        &snap,
        &json!({"sort": "size", "descending": true, "filter": {"extensions": ["png"]}}),
    );
    println!("list: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let _ = query::summary(&snap, &json!({}));
    println!("summary: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let _ = query::compare(&snap, &json!({"a": "/big", "b": "/big"}));
    println!("compare: {:?}", t.elapsed());
}
