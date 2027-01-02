use super::*;

#[test]
fn simple_owns_its_profile_and_requires_explicit_probes() {
    let input = pipe::request(&json!({
        "ticket":"local", "op":"save", "revision":0, "profile":"sheprd", "version":99,
        "draft":{"kind":"custom","endpoint":"http://localhost:8080/v1","models":{}}
    }))
    .unwrap();
    let line = json!(input);
    assert_eq!(
        line,
        json!({
            "op":"save","revision":0,"version":1,"profile":"simple",
            "draft":{"kind":"custom","endpoint":"http://localhost:8080/v1","models":[],"id":null,"alias":""}
        })
    );
    assert!(
        pipe::request(&json!({"op":"detect","id":"p","billable":false,"revision":1})).is_none()
    );
    assert!(
        pipe::request(&json!({"op":"oauth_manual","revision":1,"draft":{"kind":"custom"}}))
            .is_none()
    );
    assert!(pipe::request(&json!({"op":"callback","input":"orphan"})).is_none());
    assert!(crate::offers::settings(&json!({}), "moltis", &[]).is_err());
    assert!(
        pipe::request(&json!({"op":"save","revision":1,"draft":{"endpoint":"https://user@host"}}))
            .is_none()
    );
    assert!(pipe::request(&json!({"op":"other"})).is_none());
}

#[cfg(unix)]
mod local {
    use {
        super::*,
        crate::{
            offers,
            tests::{host, message, published, replies},
        },
        moonframe_providers::Native,
        std::{
            fs,
            io::{Read, Write},
            net::TcpListener,
            os::unix::fs::PermissionsExt,
            path::{Path, PathBuf},
            time::{Duration, Instant},
        },
    };

    fn helper(folder: &Path, source: &str) -> PathBuf {
        let program = folder.join("sheprd-acp");
        fs::write(&program, source).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        program
    }

    fn until(mut ready: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(6);
        while !ready() {
            assert!(Instant::now() < until, "the fixture did not answer");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn only_the_guarded_page_can_send_a_key_and_a_save_updates_the_picker() {
        moonframe_providers::set_profile("simple");
        let dir = tempfile::tempdir().unwrap();
        let program = helper(
            dir.path(),
            r#"#!/bin/sh
set -eu
if [ "$1" = agents ]; then
    test "$SHEPRD_PROVIDER_PROFILE" = simple
    test "$2" = --json
    if [ -f "$0.saved" ]; then
        echo '{"agents":[{"agent":"moltis","options":[{"id":"model","name":"Model","category":"model","kind":{"type":"select","current":"right","choices":[{"id":"left","name":"A · same"},{"id":"right","name":"B · same"}]}}]}]}'
    else
        echo '{"agents":[{"agent":"moltis"}]}'
    fi
    exit 0
fi
test "$*" = "providers --json"
IFS= read -r input
case "$input" in *'"profile":"simple"'*) ;; *) exit 2;; esac
case "$input" in *'"key":"fixture-only"'*) ;; *) exit 2;; esac
echo '{"event":"progress","version":1,"message":"Listing models"}'
echo "fixture-only" >&2
echo ok > "$0.saved"
echo '{"event":"result","version":1,"snapshot":{"revision":1,"providers":[],"catalog":[],"profile":"simple"}}'
"#,
        );
        let options = json!({"models":"settings-models","starters":["shell"],"program":program, "store":dir.path().join("store.json")});
        let (host, seen) = host(&options.to_string(), dir.path());
        let mut chats = Chats::default();
        chats.isolated = true;
        chats.start(&host).unwrap();
        until(|| {
            chats.tick(&host);
            published(&seen)["controls"]["moltis"]["name"] == "Lumen"
        });
        let save = message(
            r#"{"models":{"op":"save","ticket":"one","revision":0,"draft":{"alias":"A","key":"fixture-only","kind":"custom","endpoint":"http://localhost/v1"}}}"#,
        );
        for caller in [
            "shell",
            "window-1/simple-models#page",
            "settings-models",
            "settings-models/simple-models#other",
        ] {
            chats.receive(&host, caller, save.clone());
            assert!(chats.models.jobs.is_empty());
        }
        chats.receive(&host, PAGE, save);
        until(|| {
            chats.tick(&host);
            published(&seen)["controls"]["moltis"]["model"]["current"] == "right"
        });
        let answers = replies(&seen);
        assert_eq!(answers[0]["event"], "progress");
        assert_eq!(answers[1]["event"], "result");
        assert!(answers.iter().all(|event| event["ticket"] == "one"));
        assert!(!format!("{answers:?}").contains("fixture-only"));
        let state = published(&seen);
        assert!(!state.to_string().contains("fixture-only"));
        assert_eq!(
            state["controls"]["moltis"]["model"]["current_name"],
            "B · same"
        );
        let state = lock(&chats.state);
        let settings = offers::settings(
            &json!({"settings":{"model":"left"}}),
            "moltis",
            &state.offers,
        )
        .unwrap()
        .unwrap();
        assert_eq!(settings.pin.as_deref(), Some("left"));
        assert!(
            offers::settings(
                &json!({"settings":{"model":"deleted"}}),
                "moltis",
                &state.offers
            )
            .is_err()
        );
    }

    #[test]
    fn cancellation_interrupts_a_helper_waiting_for_login() {
        let dir = tempfile::tempdir().unwrap();
        let program = helper(
            dir.path(),
            r#"#!/bin/sh
echo '{"version":1,"event":"login","url":"https://example.invalid","code":"TEMP","expires_in":30}'
exec /bin/sleep 30
"#,
        );
        for op in ["oauth", "oauth_manual"] {
            let input =
                pipe::request(&json!({"op":op,"revision":0,"draft":{"kind":"openai-codex"}}))
                    .unwrap();
            let (_tx, rx) = mpsc::channel();
            let (event, seen) = mpsc::channel();
            let control = pipe::Control::default();
            let start = Instant::now();
            pipe::run(
                pipe::Destination::Local(&program),
                &input,
                &control,
                &rx,
                |answer| {
                    assert_eq!(control.callback("fixture"), op == "oauth_manual");
                    assert!(!control.callback("fixture"));
                    event.send(answer).unwrap();
                    control.cancelled.store(true, Ordering::Release);
                },
            );
            assert_eq!(seen.try_recv().unwrap()["event"], "login");
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn callback_belongs_to_one_live_manual_login() {
        moonframe_providers::set_profile("simple");
        let dir = tempfile::tempdir().unwrap();
        let program = helper(
            dir.path(),
            r#"#!/bin/sh
set -eu
if [ "$1" = agents ]; then
    echo '{"agents":[{"agent":"moltis"}]}'
    exit 0
fi
test "$*" = 'providers --json'
IFS= read -r input
case "$input" in *'"op":"oauth_manual"'*) ;; *) exit 2;; esac
echo '{"version":1,"event":"login","code":"","url":"https://example.invalid/session","expires_in":15}'
IFS= read -r line
test "$line" = '{"op":"callback","input":"http://localhost/callback?code=fixture"}'
echo '{"version":1,"event":"result","snapshot":{"revision":1,"profile":"simple","providers":[],"catalog":[],"token":"hidden"}}'
"#,
        );
        let options = json!({"models":"settings-models","program":program,"store":dir.path().join("store.json")});
        let (host, seen) = host(&options.to_string(), dir.path());
        let mut chats = Chats::default();
        chats.isolated = true;
        chats.start(&host).unwrap();
        until(|| {
            chats.tick(&host);
            published(&seen)["controls"]["moltis"].is_object()
        });
        let callback = |ticket: &str, url: &str| {
            message(&json!({"models":{"op":"callback","ticket":ticket,"input":url}}).to_string())
        };
        chats.receive(&host, PAGE, callback("a", "wrong"));
        assert!(chats.models.jobs.is_empty());
        let manual = json!({"models":{
            "op":"oauth_manual","revision":0,"ticket":"a","draft":{"kind":"openai-codex"}
        }});
        chats.receive(&host, PAGE, message(&manual.to_string()));
        until(|| replies(&seen).iter().any(|event| event["event"] == "login"));
        chats.receive(&host, PAGE, callback("stale", "wrong"));
        chats.receive(&host, "shell", callback("a", "wrong"));
        chats.receive(
            &host,
            PAGE,
            callback("a", "http://localhost/callback?code=fixture"),
        );
        chats.receive(&host, PAGE, callback("a", "duplicate"));
        until(|| {
            replies(&seen)
                .iter()
                .any(|event| event["event"] == "result")
        });
        assert!(!format!("{:?}", replies(&seen)).contains("hidden"));
        let state = published(&seen).to_string();
        assert!(!state.contains("fixture") && !state.contains("example.invalid"));
    }

    /// Also exercises the actual control binary when a feature-enabled
    /// build is available. Only a loopback service and a new profile.
    #[test]
    #[ignore = "set MOONFRAME_TEST_PROVIDER_HELPER to a local sheprd-acp built with lumen"]
    fn compatible_endpoint_with_real_helper() {
        let dir = tempfile::tempdir().unwrap();
        let program = helper(
            dir.path(),
            r#"#!/bin/sh
set -eu
export HOME="${0%/*}" XDG_CONFIG_HOME="${0%/*}/config" XDG_STATE_HOME="${0%/*}/state"
unset HTTP_PROXY HTTPS_PROXY ALL_PROXY http_proxy https_proxy all_proxy
exec "$MOONFRAME_TEST_PROVIDER_HELPER" "$@"
"#,
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).unwrap();
            assert!(buf[..n].starts_with(b"GET /v1/models "));
            let body = r#"{"data":[{"id":"fixture-a"},{"id":"fixture-b"}]}"#;
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        });
        let run = |request: Value| {
            let (_tx, rx) = mpsc::channel();
            let (out, events) = mpsc::channel();
            pipe::run(
                pipe::Destination::Local(&program),
                &pipe::request(&request).unwrap(),
                &pipe::Control::default(),
                &rx,
                move |event| out.send(event).unwrap(),
            );
            let event = events.into_iter().last().unwrap();
            assert_eq!(event["event"], "result", "{event}");
            event["snapshot"].clone()
        };
        let empty = run(json!({"op":"snapshot"}));
        assert_eq!(empty["revision"], 0);
        let saved = run(
            json!({"op":"save","revision":0,"draft":{"kind":"custom","alias":"Fixture","endpoint":endpoint}}),
        );
        server.join().unwrap();
        let choice = &saved["providers"][0]["models"][1]["choice"];
        assert!(choice.is_string());
        let picked = run(json!({"op":"select","choice":choice,"revision":saved["revision"]}));
        assert_eq!(picked["default_choice"], *choice);
        assert_eq!(run(json!({"op":"snapshot"})), picked);
        if picked["supports_routing"] != true {
            eprintln!("Legacy helper without routing support");
            return;
        }
        let fallback = &picked["providers"][0]["models"][0]["choice"];
        let tuned = run(json!({
            "op":"tune", "revision":picked["revision"], "choice":choice, "confirmed":true,
            "tuning":{"wire_api":"responses","stream_transport":"auto","fallbacks":[fallback]}
        }));
        let applied = &tuned["providers"][0]["models"][1]["tuning"];
        assert_eq!(applied["stream_transport"], "auto");
        assert_eq!(applied["fallbacks"], json!([fallback]));
        assert_eq!(run(json!({"op":"snapshot"})), tuned);
        let configured = if tuned["auxiliary"].is_object() {
            let preference = run(json!({
                "op":"auxiliary","role":"vision","revision":tuned["revision"],
                "choice":fallback,"confirmed":true,"consent":true
            }));
            assert_eq!(preference["auxiliary"]["vision"], *fallback);
            assert_eq!(preference["default_choice"], *choice);
            assert_eq!(preference["providers"][0]["models"][1]["tuning"], *applied);
            assert_eq!(run(json!({"op":"snapshot"})), preference);
            preference
        } else {
            tuned
        };
        let disabled = run(json!({
            "op":"model", "revision":configured["revision"], "choice":fallback, "enabled":false, "favorite":false
        }));
        assert!(disabled["auxiliary"]["vision"].is_null());
        assert!(
            disabled["providers"][0]["models"][1]["tuning"]
                .get("fallbacks")
                .is_none()
        );
    }
}

#[cfg(unix)]
mod ssh;
#[cfg(unix)]
mod stream;

#[test]
fn fallback_requests_require_explicit_consent_and_pin_order() {
    let mut msg = json!({"ticket":"one","op":"tune","revision":4,"choice":"primary",
        "tuning":{"stream_transport":"sse","fallbacks":["other-b","other-a"]}});
    assert!(pipe::request(&msg).is_none());
    msg["confirmed"] = json!(true);
    let line = json!(pipe::request(&msg).unwrap());
    assert!(line.get("confirmed").is_none());
    assert_eq!(line["tuning"]["fallbacks"], msg["tuning"]["fallbacks"]);
    for invalid in [
        json!(["other-a", "other-a"]),
        json!(["primary"]),
        json!([""]),
    ] {
        msg["tuning"]["fallbacks"] = invalid;
        assert!(pipe::request(&msg).is_none());
    }
    msg["tuning"] = json!({"tool_mode":"off"});
    let legacy = json!(pipe::request(&msg).unwrap());
    assert!(legacy["tuning"].get("fallbacks").is_none());
    assert!(legacy["tuning"].get("stream_transport").is_none());
    for transport in ["auto", "websocket"] {
        msg["tuning"] = json!({"stream_transport":transport});
        assert!(pipe::request(&msg).is_none());
        msg["tuning"]["wire_api"] = json!("responses");
        assert!(pipe::request(&msg).is_some());
    }
}

#[test]
fn local_management_requires_consent_and_never_accepts_paths() {
    for mut action in [
        json!({"kind":"search","backend":"GGUF","query":"fixture"}),
        json!({"kind":"download","backend":"GGUF","id":"fixture","filename":"fixture.gguf"}),
        json!({"kind":"remove","id":"fixture"}),
    ] {
        let request =
            |action: &Value| pipe::request(&json!({"op":"local","revision":5,"action":action}));
        assert!(request(&action).is_none());
        action["consent"] = json!(false);
        assert!(request(&action).is_none());
        action["consent"] = json!(true);
        let wire = json!(request(&action).unwrap());
        assert_eq!(wire["profile"], "simple");
        assert_eq!(wire["action"]["consent"], true);
        action["path"] = json!("/tmp/other");
        assert!(request(&action).is_none());
    }
    for action in [
        json!({"kind":"status"}),
        json!({"kind":"load","id":"a"}),
        json!({"kind":"unload","id":"a"}),
        json!({"kind":"settings","id":"a","gpu_layers":4,"idle_timeout_secs":0}),
    ] {
        let request = pipe::request(&json!({"op":"local","revision":2,"action":action})).unwrap();
        assert_eq!(json!(request)["action"], action);
    }
}

#[test]
fn import_and_auxiliary_review_is_explicit_and_only_private_wire_fields_leave_simple() {
    let mut import = json!({"op":"import","revision":3,"kind":"openai-codex","alias":"Dev",
        "source":"codex-cli","audience":"https://service.example.invalid","consent":true});
    assert!(pipe::request(&import).is_none());
    import["confirmed"] = json!(true);
    let line = json!(pipe::request(&import).unwrap());
    assert_eq!(line["profile"], "simple");
    assert_eq!(line["audience"], import["audience"]);
    assert!(line.get("confirmed").is_none());
    for (key, value) in [
        ("consent", json!(false)),
        ("audience", json!("http://localhost")),
        ("key", json!("fake")),
        ("draft", json!({})),
    ] {
        let mut invalid = import.clone();
        invalid[key] = value;
        assert!(pipe::request(&invalid).is_none());
    }
    let mut aux = json!({"op":"auxiliary","revision":3,"role":"vision","choice":"opaque-id","consent":true, "remote":{"id":"computer"}});
    assert!(pipe::request(&aux).is_none());
    aux["confirmed"] = json!(true);
    let line = json!(pipe::request(&aux).unwrap());
    assert!(line.get("remote").is_none());
    assert_eq!(line["choice"], "opaque-id");
    aux["consent"] = json!(false);
    assert!(pipe::request(&aux).is_none());
    aux.as_object_mut().unwrap().remove("choice");
    assert_eq!(json!(pipe::request(&aux).unwrap())["choice"], Value::Null);
    aux["role"] = json!("unknown");
    assert!(pipe::request(&aux).is_none());
}
