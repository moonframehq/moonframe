use {
    crate::{
        ApiKey, Method,
        discover::{
            FoundModel, MAX_VOICES, classify, models_request, parse_models, parse_voices,
            voices_request,
        },
    },
    serde_json::json,
};

fn base() -> url::Url {
    url::Url::parse("http://localhost:8000/v1/").unwrap()
}

#[test]
fn listings_are_asked_at_the_base_with_a_key_when_there_is_one() {
    let models = models_request(&base(), &ApiKey::new("k"));
    assert_eq!(models.method, Method::Get);
    assert_eq!(models.url, "http://localhost:8000/v1/models");
    assert_eq!(models.header_value("Authorization"), Some("Bearer k"));
    let voices = voices_request(&base(), &ApiKey::default(), Some(" kokoro "));
    assert_eq!(
        voices.url,
        "http://localhost:8000/v1/audio/voices?model=kokoro"
    );
    assert!(voices.headers.is_empty());
    let all = voices_request(&base(), &ApiKey::default(), Some(""));
    assert_eq!(all.url, "http://localhost:8000/v1/audio/voices");
}

#[test]
fn a_model_is_classified_by_its_metadata_or_its_name() {
    let found = |value| classify(&value).unwrap();
    assert_eq!(found(json!({ "id": "kokoro" })), FoundModel {
        id: "kokoro".into(),
        speech: true,
        transcribe: false
    });
    assert!(found(json!({ "id": "whisper-large-v3" })).transcribe);
    assert!(found(json!({ "id": "tts-1" })).speech);
    assert!(found(json!({ "id": "mistralai/Voxtral-Mini-3B-2507" })).transcribe);
    let speaks = found(json!({ "id": "mistralai/Voxtral-4B-TTS-2603" }));
    assert!(speaks.speech && !speaks.transcribe);
    assert!(found(json!({ "id": "Systran/faster-whisper" })).transcribe);
    let tagged = found(
        json!({ "id": "m1", "capabilities": { "task": ["Automatic Speech Recognition", "asr"] } }),
    );
    assert!(tagged.transcribe && !tagged.speech);
    let both = found(json!({ "id": "omni", "tasks": ["text-to-speech", "speech-to-text"] }));
    assert!(both.speech && both.transcribe);
    let neither = found(json!({ "id": "llama-3", "owned_by": "meta", "created": 1 }));
    assert!(!neither.speech && !neither.transcribe);
    assert!(classify(&json!({ "name": "no id" })).is_none());
    assert!(classify(&json!({ "id": "" })).is_none());
    assert!(classify(&json!("bare")).is_none());
}

#[test]
fn a_models_page_lists_its_data() {
    let models =
        parse_models(br#"{"object":"list","data":[{"id":"tts-1"},{"id":"whisper-1"},{"x":1}]}"#)
            .unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["tts-1", "whisper-1"]);
    assert!(parse_models(b"{}").unwrap().is_empty());
    assert!(parse_models(b"oops").is_err());
}

#[test]
fn voices_are_read_in_every_shape_once_each() {
    let voices = parse_voices(
        br#"{
            "data": ["af_bella", {"id": "am_adam", "name": "Adam"}, ""],
            "voices": [{"voice_id": "af_bella"}, {"voice_id": "bf_emma", "name": "Emma"}, {"id": ""}, 3]
        }"#,
    );
    let pairs: Vec<(&str, &str)> = voices
        .iter()
        .map(|voice| (voice.voice_id.as_str(), voice.name.as_str()))
        .collect();
    assert_eq!(pairs, [
        ("af_bella", "af_bella"),
        ("am_adam", "Adam"),
        ("bf_emma", "Emma")
    ]);
    assert!(parse_voices(b"not json").is_empty());
    assert!(parse_voices(b"[]").is_empty());
}

#[test]
fn a_huge_voice_list_is_capped() {
    let names: Vec<String> = (0..500).map(|index| format!("v{index}")).collect();
    let body = serde_json::to_vec(&json!({ "voices": names })).unwrap();
    assert_eq!(parse_voices(&body).len(), MAX_VOICES);
}
