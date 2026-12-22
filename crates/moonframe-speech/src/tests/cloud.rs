//! `cloud` for an app's own Rust: an account as an engine, and the requests
//! it sends without one.

use {
    super::{remote_providers::server, *},
    crate::{
        CloudEngine, CloudError, cloud,
        voice::{
            ApiKey,
            stt::{TranscriptionAccount, TranscriptionOptions, TranscriptionProvider},
            tts::{SpeechAccount, SpeechAnswer, SpeechProvider},
            url::Url,
        },
    },
};

fn local(url: &str) -> TranscriptionAccount {
    TranscriptionAccount::new(TranscriptionProvider::Compatible, "").with_address(url)
}

#[test]
fn an_account_is_an_engine_the_app_registers() {
    let (url, got) = server("200 OK", r#"{"text":" hi "}"#);
    let engine = CloudEngine::new(local(&url)).with_prompt("Moonframe");
    assert_eq!(engine.status(), Ok(()));
    // On this machine over plain http: the voice stays here.
    assert!(!engine.remote());
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), speech_sound().wav()).unwrap();
    assert_eq!(
        engine.transcribe(file.path(), &Cancel::default()).unwrap(),
        "hi"
    );
    let got = got.recv().unwrap();
    assert!(got.head.starts_with("POST /v1/audio/transcriptions "));
    assert!(String::from_utf8_lossy(&got.body).contains("\r\n\r\nMoonframe\r\n"));
    let host = HostEngine::new("cloud", "Cloud", engine);
    assert_eq!(host.name(), "cloud");
}

#[test]
fn an_engine_says_what_is_wrong_with_its_account() {
    let keyless = CloudEngine::new(TranscriptionAccount::new(TranscriptionProvider::Groq, ""));
    assert!(keyless.status().unwrap_err().contains("Groq"));
    assert!(keyless.remote());
    let realtime = CloudEngine::new(
        TranscriptionAccount::new(TranscriptionProvider::OpenAI, "k").with_model("gpt-realtime-2"),
    );
    assert!(realtime.status().unwrap_err().contains("real time"));
    let missing = CloudEngine::new(local("http://127.0.0.1:9/v1"));
    assert!(
        missing
            .transcribe(Path::new("/nonexistent/take.wav"), &Cancel::default())
            .unwrap_err()
            .starts_with("Could not read the take")
    );
}

#[test]
fn a_cancelled_request_never_starts() {
    let cancel = Cancel::default();
    cancel.set();
    let result = cloud::transcribe(
        &local("http://127.0.0.1:9/v1"),
        &speech_sound().wav(),
        &TranscriptionOptions::default(),
        &cancel,
    );
    assert!(matches!(result, Err(CloudError::Cancelled)));
    assert!(matches!(
        cloud::transcribe(
            &TranscriptionAccount::new(TranscriptionProvider::OpenAI, ""),
            b"",
            &TranscriptionOptions::default(),
            &Cancel::default(),
        ),
        Err(CloudError::Voice(_))
    ));
}

#[test]
fn speech_and_listings_come_back_from_a_custom_service() {
    let (url, got) = server("200 OK", "RIFFfake");
    let account = SpeechAccount::new(SpeechProvider::Custom, "").with_address(url.as_str());
    let (answer, bytes) = cloud::speak(&account, "Hello.", &Cancel::default()).unwrap();
    assert_eq!(answer, SpeechAnswer::Wav);
    assert_eq!(bytes, b"RIFFfake");
    let got = got.recv().unwrap();
    assert!(got.head.starts_with("POST /v1/audio/speech "));
    let body: Value = serde_json::from_slice(&got.body).unwrap();
    assert_eq!(body["input"], "Hello.");

    let (url, got) = server("200 OK", r#"{"data":[{"id":"kokoro"},{"id":"whisper-1"}]}"#);
    let base = Url::parse(&url).unwrap();
    let models = cloud::models(&base, &ApiKey::new("k"), &Cancel::default()).unwrap();
    assert!(models[0].speech && models[1].transcribe);
    let got = got.recv().unwrap();
    assert!(got.head.starts_with("GET /v1/models "));
    assert!(got.head.contains("Bearer k"));

    let (url, got) = server("200 OK", r#"{"voices":["af_bella"]}"#);
    let base = Url::parse(&url).unwrap();
    let voices = cloud::voices(
        &base,
        &ApiKey::default(),
        Some("kokoro"),
        &Cancel::default(),
    )
    .unwrap();
    assert_eq!(voices[0].voice_id, "af_bella");
    assert!(
        got.recv()
            .unwrap()
            .head
            .starts_with("GET /v1/audio/voices?model=kokoro ")
    );

    let (url, _got) = server("401 Unauthorized", r#"{"error":{"message":"no key"}}"#);
    let base = Url::parse(&url).unwrap();
    let refused = cloud::models(&base, &ApiKey::default(), &Cancel::default()).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "The speech service refused (401): no key"
    );
}
