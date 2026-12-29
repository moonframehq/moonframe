//! Against small servers on this computer that answer as the real ones do.

use {
    super::*,
    crate::talk::{choices::Choices, voices::Manner},
    std::{
        io::{BufRead as _, BufReader, Read as _, Write as _},
        net::TcpListener,
    },
};

/// Answers `(status, body)` to each request, by its line and body, until the
/// test's process ends; its port.
pub(in super::super) fn serve(
    answer: impl Fn(&str, &[u8]) -> (u16, Vec<u8>) + Send + 'static,
) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let line = line.to_lowercase();
                if let Some(value) = line.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (status, answer) = answer(first.trim(), &body);
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                answer.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&answer);
        }
    });
    port
}

fn tone() -> Vec<u8> {
    Wav::new(16_000, vec![9_000; 1_600]).to_bytes()
}

fn names(server: &Server) -> (Vec<String>, Vec<String>) {
    let engines = server.engines();
    (
        engines.iter().map(|one| one.name().to_owned()).collect(),
        server.voices().into_iter().map(|one| one.title).collect(),
    )
}

#[test]
fn a_server_with_openais_requests_brings_what_it_lists() {
    let port = serve(|request, body| match request.split(' ').nth(1).unwrap() {
        "/v1/models" => (
            200,
            br#"{"data":[{"id":"Systran/faster-whisper-small"},{"id":"kokoro"},{"id":"llama"}]}"#
                .to_vec(),
        ),
        "/v1/audio/voices?model=kokoro" => (200, br#"{"voices":["af_sky","am_adam"]}"#.to_vec()),
        "/v1/audio/speech" => {
            let asked: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(
                (&asked["model"], &asked["voice"]),
                (&json!("kokoro"), &json!("am_adam"))
            );
            (200, tone())
        },
        "/v1/audio/transcriptions" => (200, br#"{"text":" Hello. "}"#.to_vec()),
        _ => (404, Vec::new()),
    });
    let server = Server::find(&format!("localhost:{port}/"), None).unwrap();
    assert!(server.is(&format!("http://localhost:{port}/v1")));
    let (hears, reads) = names(&server);
    let engine = format!("http://localhost:{port}/v1 Systran/faster-whisper-small");
    assert_eq!(hears, std::slice::from_ref(&engine));
    assert_eq!(reads, [format!("kokoro (localhost:{port})")]);
    assert!(server.has(&engine) && !server.has("local"));

    let voice = server.voices().remove(0);
    assert!(!voice.remote);
    let ids: Vec<&str> = voice.choices.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["af_sky", "am_adam"]);
    let manner = Manner {
        voice: "am_adam".into(),
        language: "en".into(),
        speed: 1.0,
    };
    let mut heard = 0;
    voice
        .speaker
        .say("Hi.", &manner, &Cancel::default(), &mut |samples, rate| {
            assert_eq!(rate, 16_000);
            heard += samples.len();
        })
        .unwrap();
    assert_eq!(heard, 1_600);

    let take = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(take.path(), tone()).unwrap();
    let hears = Hears {
        model: server.hears[0].clone(),
        server: server.clone(),
    };
    let said = hears.transcribe(take.path(), &Cancel::default());
    assert_eq!(said.unwrap().trim(), "Hello.");
    assert!(!hears.remote());

    // Kept and read back whole.
    let kept: Server = serde_json::from_value(serde_json::to_value(&server).unwrap()).unwrap();
    assert_eq!(kept, server);
}

#[test]
fn a_coqui_server_brings_its_voices_and_hears_the_language() {
    let port = serve(|request, body| match request.split(' ').nth(1).unwrap() {
        "/voices" => (
            200,
            b"Claribel Dervla multilingual u\nAna Florence multilingual u\n".to_vec(),
        ),
        "/api/tts" => {
            let asked = String::from_utf8_lossy(body);
            assert_eq!(
                asked,
                "text=Salut+%26+merci.&speaker_id=Ana+Florence&language_id=fr"
            );
            (200, tone())
        },
        _ => (404, b"<!doctype html>".to_vec()),
    });
    let found = Server::on(&[port]);
    let [server] = found.as_slice() else {
        panic!("{found:?}");
    };
    let voice = server.voices().remove(0);
    assert_eq!(voice.title, format!("Coqui (localhost:{port})"));
    assert_eq!(voice.choices[0].0, "Claribel Dervla");
    let manner = Manner {
        voice: "Ana Florence".into(),
        language: "fr".into(),
        speed: 1.0,
    };
    let read = voice.speaker.say(
        "Salut & merci.",
        &manner,
        &Cancel::default(),
        &mut |samples, _| assert!(!samples.is_empty()),
    );
    read.unwrap();
}

#[test]
fn a_server_that_lists_nothing_is_tried_with_silence() {
    let port = serve(|request, _| match request {
        "POST /v1/audio/transcriptions HTTP/1.1" => (200, br#"{"text":""}"#.to_vec()),
        _ => (404, b"File Not Found".to_vec()),
    });
    let server = Server::find(&format!("http://127.0.0.1:{port}"), None).unwrap();
    assert_eq!(server.hears, [UNNAMED]);
}

#[test]
fn what_is_no_speech_server_says_why() {
    let chat = serve(|request, _| match request {
        "GET /v1/models HTTP/1.1" => (200, br#"{"data":[{"id":"llama"},{"id":"qwen"}]}"#.to_vec()),
        _ => (404, b"<html><body>Not here</body></html>".to_vec()),
    });
    let problem = |address: &str| Server::find(address, None).unwrap_err();
    assert_eq!(
        problem(&format!("localhost:{chat}")),
        "None of its 2 models hears or reads"
    );
    let locked = serve(|_, _| (401, Vec::new()));
    assert!(problem(&format!("localhost:{locked}")).contains("key"));
    // Nobody listens on a port just given back.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    assert!(problem(&format!("localhost:{port}")).starts_with("Nothing answers"));
    assert!(problem("http://example.com").contains("https"));
    assert!(problem(" ").contains("address"));
    assert!(Server::find("localhost:1", Some("not a name")).is_err());
    assert_eq!(
        base("example.com/v1").unwrap().as_str(),
        "https://example.com/v1"
    );
}

#[test]
fn only_a_key_made_for_it_goes_to_a_server() {
    for name in ["HOME", "OPENAI_API_KEY", "voice_key", "VOICE_A B"] {
        let refused = Server::find("https://example.com", Some(name)).unwrap_err();
        assert!(refused.contains("VOICE_"), "{name}: {refused}");
    }
    assert_eq!(keyed(Some("VOICE_KEY")).variable(), Some("VOICE_KEY"));
    assert_eq!(keyed(Some("OPENAI_API_KEY")).variable(), None);
}

pub(in super::super) fn keyed(name: Option<&str>) -> Server {
    let base = Url::parse("https://example.com/v1").unwrap();
    Server {
        key_env: name.map(str::to_owned),
        ..Server::new(&base, Kind::OpenAi, Vec::new())
    }
}

#[test]
fn what_was_picked_goes_with_the_model_a_server_no_longer_has() {
    let server = |hears: &str, reads: &str| Server {
        hears: vec![hears.to_owned()],
        reads: vec![Reads {
            model: reads.to_owned(),
            voices: Vec::new(),
        }],
        ..keyed(None)
    };
    let known = Choices {
        listen: Some("https://example.com/v1 whisper".to_owned()),
        speak: Some("https://example.com/v1 kokoro".to_owned()),
        ..Choices::default()
    }
    .with_servers(vec![server("whisper", "kokoro")]);
    let picked = |hears: &str, reads: &str| {
        let next = known.with_servers(vec![server(hears, reads)]);
        (next.listen.is_some(), next.speak.is_some())
    };
    assert_eq!(picked("whisper", "kokoro"), (true, true));
    assert_eq!(picked("voxtral", "kokoro"), (false, true));
    // It has one of that name, which now does the other thing.
    assert_eq!(picked("whisper", "whisper"), (true, false));
    assert_eq!(picked("kokoro", "kokoro"), (false, true));
    let local = Choices {
        listen: Some("local".to_owned()),
        ..Choices::default()
    };
    let next = local.with_servers(vec![server("whisper", "kokoro")]);
    assert_eq!(next.listen.as_deref(), Some("local"));
}

#[test]
fn a_server_found_again_keeps_its_key() {
    let known = Choices::default().with_servers(vec![keyed(Some("VOICE_OLD"))]);
    let again = |name| known.with_servers(vec![keyed(name)]).servers;
    assert_eq!(again(None), [keyed(Some("VOICE_OLD"))]);
    assert_eq!(again(Some("VOICE_NEW")), [keyed(Some("VOICE_NEW"))]);
}
