//! The remote engine with each service `moonframe_voice_core` knows: what
//! its settings may say, and the request each sends, against a server on
//! this machine standing in for the service.

use {super::*, std::io::Write as _};

/// A variable cargo sets for every test run, standing in for a key.
const KEY_ENV: &str = "CARGO_PKG_NAME";

fn key() -> String {
    std::env::var(KEY_ENV).unwrap()
}

/// What the server read: the request line and headers, and the body.
pub(super) struct Got {
    pub(super) head: String,
    pub(super) body: Vec<u8>,
}

/// Answers one request with `status` and `body`, after reading all of it.
pub(super) fn server(status: &str, body: &str) -> (String, mpsc::Receiver<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let (got, request) = mpsc::channel();
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let head_end = loop {
            if let Some(end) = bytes.windows(4).position(|end| end == b"\r\n\r\n") {
                break end + 4;
            }
            let read = stream.read(&mut chunk).unwrap();
            assert_ne!(read, 0);
            bytes.extend_from_slice(&chunk[..read]);
        };
        let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
        let length: usize = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while bytes.len() < head_end + length {
            let read = stream.read(&mut chunk).unwrap();
            assert_ne!(read, 0);
            bytes.extend_from_slice(&chunk[..read]);
        }
        stream.write_all(answer.as_bytes()).unwrap();
        let _ = got.send(Got {
            head,
            body: bytes[head_end..].to_vec(),
        });
    });
    (url, request)
}

fn engines(engines: Value) -> Engines {
    Engines::read(&from_json(&json!({ "engines": engines })).unwrap())
}

fn engine(settings: Value) -> Engine {
    let engines = engines(json!({ "cloud": settings }));
    assert!(engines.problems.is_empty(), "{:?}", engines.problems);
    engines.named("cloud").unwrap().clone()
}

/// The engine's text for a second of speech, and the request it sent.
fn hear(settings: Value, status: &str, answer: &str) -> (Result<String, String>, Got) {
    let (url, request) = server(status, answer);
    let mut settings = settings;
    settings["url"] = json!(url);
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), speech_sound().wav()).unwrap();
    let text = engine(settings).transcribe(file.path(), &Cancel::default());
    (text, request.recv_timeout(Duration::from_secs(5)).unwrap())
}

fn has_header(head: &str, name: &str, value: &str) -> bool {
    head.lines().any(|line| {
        line.split_once(':')
            .is_some_and(|(key, found)| key.eq_ignore_ascii_case(name) && found.trim() == value)
    })
}

#[test]
fn settings_name_a_provider_and_fill_in_its_model() {
    let groq = engine(json!({ "kind": "remote", "provider": "groq", "key_env": "GROQ_API_KEY" }));
    assert!(groq.publish(None)["remote"].as_bool().unwrap());
    let found = engines(json!({
        "unknown": { "kind": "remote", "provider": "psychic", "key_env": "K" },
        "keyless": { "kind": "remote", "provider": "deepgram" },
        "realtime": { "kind": "remote", "provider": "openai", "model": "gpt-realtime-2", "key_env": "K" },
        "language": { "kind": "remote", "provider": "openai", "language": "en US", "key_env": "K" },
        "model": { "kind": "remote", "provider": "openai", "model": "a&b", "key_env": "K" },
        "no-model": { "kind": "remote", "url": "https://a.example/v1" },
        "no-url": { "kind": "remote", "provider": "compatible", "model": "m" },
        "lan": { "kind": "remote", "provider": "openai", "url": "http://192.168.1.2/v1", "key_env": "K" },
        "fine": { "kind": "remote", "provider": "Google", "key_env": "K", "language": "fr-FR" },
    }));
    let names: Vec<&str> = found
        .all
        .iter()
        .map(|engine| engine.name.as_str())
        .collect();
    assert_eq!(names, ["fine"]);
    let problems = found.problems.join("\n");
    for expected in [
        "unknown provider `psychic`",
        "needs a `key_env`: Deepgram takes a key",
        "streams in real time",
        "`language` must be a code",
        "`model` must be a model's name",
        "needs a `model`",
        "needs a `url`",
        "`url` must be https, or http on this machine",
    ] {
        assert!(problems.contains(expected), "{expected} not in {problems}");
    }
}

#[test]
fn a_missing_key_says_which_variable_to_set() {
    let engine = engine(json!({
        "kind": "remote", "provider": "mistral", "key_env": "MOONFRAME_TEST_NEVER_SET_KEY",
    }));
    assert_eq!(
        engine.check().reason.as_deref(),
        Some("Set MOONFRAME_TEST_NEVER_SET_KEY to use this engine")
    );
}

#[test]
fn deepgram_gets_the_bare_take_with_its_options_in_the_query() {
    let (text, got) = hear(
        json!({ "kind": "remote", "provider": "deepgram", "key_env": KEY_ENV, "language": "en" }),
        "200 OK",
        r#"{"results":{"channels":[{"alternatives":[{"transcript":" hello there "}]}]}}"#,
    );
    assert_eq!(text.unwrap(), "hello there");
    assert!(
        got.head
            .starts_with("POST /v1/listen?model=nova-3&smart_format=true&language=en "),
        "{}",
        got.head
    );
    assert!(has_header(
        &got.head,
        "authorization",
        &format!("Token {}", key())
    ));
    assert!(has_header(&got.head, "content-type", "audio/wav"));
    assert_eq!(got.body, speech_sound().wav());
}

#[test]
fn elevenlabs_gets_its_form_and_key_header() {
    let (text, got) = hear(
        json!({ "kind": "remote", "provider": "elevenlabs", "key_env": KEY_ENV, "language": "fr" }),
        "200 OK",
        r#"{"text":"salut","language_code":"fr"}"#,
    );
    assert_eq!(text.unwrap(), "salut");
    assert!(got.head.starts_with("POST /v1/speech-to-text "));
    assert!(has_header(&got.head, "xi-api-key", &key()));
    let form = String::from_utf8_lossy(&got.body);
    assert!(form.contains("name=\"model_id\"\r\n\r\nscribe_v2\r\n"));
    assert!(form.contains("name=\"language_code\"\r\n\r\nfr\r\n"));
}

#[test]
fn google_gets_the_samples_as_json_and_joins_its_results() {
    let (text, got) = hear(
        json!({ "kind": "remote", "provider": "google", "key_env": KEY_ENV }),
        "200 OK",
        r#"{"results":[{"alternatives":[{"transcript":"one"}]},{"alternatives":[{"transcript":"two"}]}]}"#,
    );
    assert_eq!(text.unwrap(), "one two");
    assert!(got.head.starts_with("POST /v1/speech:recognize "));
    assert!(has_header(&got.head, "x-goog-api-key", &key()));
    let json: Value = serde_json::from_slice(&got.body).unwrap();
    assert_eq!(json["config"]["languageCode"], "en-US");
    assert_eq!(json["config"]["sampleRateHertz"], 16_000);
}

#[test]
fn a_prompt_goes_to_the_services_that_take_one() {
    let (text, got) = hear(
        json!({ "kind": "remote", "model": "tiny", "prompt": "Moonframe, Luau" }),
        "200 OK",
        r#"{"text":"ok"}"#,
    );
    assert_eq!(text.unwrap(), "ok");
    assert!(got.head.starts_with("POST /v1/audio/transcriptions "));
    // A server of the user's own named no key: none is sent.
    assert!(!got.head.to_ascii_lowercase().contains("authorization"));
    let form = String::from_utf8_lossy(&got.body);
    assert!(form.contains("name=\"prompt\"\r\n\r\nMoonframe, Luau\r\n"));
    let (_, got) = hear(
        json!({ "kind": "remote", "provider": "mistral", "key_env": KEY_ENV, "prompt": "Luau" }),
        "200 OK",
        r#"{"text":"ok"}"#,
    );
    assert!(!String::from_utf8_lossy(&got.body).contains("name=\"prompt\""));
}

#[test]
fn a_refusal_shows_the_services_words_in_its_own_shape() {
    let (text, _) = hear(
        json!({ "kind": "remote", "provider": "deepgram", "key_env": KEY_ENV }),
        "401 Unauthorized",
        r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#,
    );
    assert_eq!(
        text.unwrap_err(),
        "The speech service refused (401): Invalid credentials."
    );
    let (text, _) = hear(
        json!({ "kind": "remote", "provider": "elevenlabs", "key_env": KEY_ENV }),
        "500 Internal Server Error",
        "oops",
    );
    assert_eq!(text.unwrap_err(), "The speech service refused (500)");
}

#[test]
fn an_answer_without_text_says_so() {
    let (text, _) = hear(
        json!({ "kind": "remote", "provider": "groq", "key_env": KEY_ENV }),
        "200 OK",
        r#"{"words":[]}"#,
    );
    assert_eq!(text.unwrap_err(), "The speech service sent no text");
}
