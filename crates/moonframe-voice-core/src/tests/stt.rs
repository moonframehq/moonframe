use {
    crate::{
        ApiKey, Error, Method, Wav,
        stt::{
            MAX_PROMPT, TranscriptionAccount, TranscriptionOptions, TranscriptionProvider, request,
            text,
        },
        tests::{body, tone},
    },
    base64::{Engine, engine::general_purpose::STANDARD},
    std::collections::HashSet,
};

const BOUNDARY: &str = "voice-test";

fn account(provider: TranscriptionProvider) -> TranscriptionAccount {
    TranscriptionAccount::new(provider, "key")
}

fn ask(account: &TranscriptionAccount, options: &TranscriptionOptions) -> crate::HttpRequest {
    request(account, &tone(), options, BOUNDARY).unwrap()
}

#[test]
fn every_provider_has_a_name_a_default_model_among_its_choices_and_an_id() {
    let mut ids = HashSet::new();
    for &provider in TranscriptionProvider::ALL {
        assert!(!provider.name().is_empty());
        assert_eq!(provider.model_choices()[0], provider.default_model());
        assert!(ids.insert(provider.id()));
        assert_eq!(
            TranscriptionProvider::from_id(provider.id()),
            Some(provider)
        );
        let json = serde_json::to_string(&provider).unwrap();
        assert_eq!(json, format!("\"{}\"", provider.id()));
        assert_eq!(provider.needs_address(), provider.default_base().is_none());
        for model in provider.realtime_models() {
            assert!(provider.is_realtime(model));
            assert!(!provider.model_choices().contains(model));
        }
    }
    assert_eq!(
        TranscriptionProvider::from_id(" Groq "),
        Some(TranscriptionProvider::Groq)
    );
    assert_eq!(TranscriptionProvider::from_id("whisper"), None);
    assert!(TranscriptionProvider::OpenAI.is_realtime("gpt-realtime-2"));
    assert!(!TranscriptionProvider::Groq.is_realtime("gpt-realtime-2"));
}

#[test]
fn only_a_compatible_service_needs_an_address_and_may_go_without_a_key() {
    for &provider in TranscriptionProvider::ALL {
        let compatible = provider == TranscriptionProvider::Compatible;
        assert_eq!(provider.needs_address(), compatible);
        assert_eq!(provider.key_optional(), compatible);
        let keyless = TranscriptionAccount::new(provider, "");
        assert_eq!(
            keyless
                .clone()
                .with_address("http://localhost:9000/v1")
                .valid(),
            compatible
        );
        assert!(!keyless.valid(), "{provider:?} without an address");
        assert_eq!(account(provider).valid(), !compatible);
    }
}

#[test]
fn an_account_checks_its_model_language_key_and_address() {
    let openai = account(TranscriptionProvider::OpenAI);
    assert!(openai.valid());
    assert!(!openai.clone().with_model("").valid());
    assert!(!openai.clone().with_model("a&b").valid());
    assert!(!openai.clone().with_model("x".repeat(129)).valid());
    assert!(openai.clone().with_language("en-US").valid());
    assert!(openai.clone().with_language("  ").valid());
    assert!(!openai.clone().with_language("e").valid());
    assert!(!openai.clone().with_language("en US").valid());
    assert!(!TranscriptionAccount::new(TranscriptionProvider::OpenAI, "bad key").valid());
    assert!(
        openai
            .clone()
            .with_address("https://proxy.example/v1")
            .valid()
    );
    assert!(
        !openai
            .clone()
            .with_address("http://proxy.example/v1")
            .valid()
    );
    let local = |address: &str| {
        TranscriptionAccount::new(TranscriptionProvider::Compatible, "").with_address(address)
    };
    assert!(local("http://127.0.0.1:8000/v1").valid());
    assert!(local("http://192.168.1.2:8000/v1").valid());
    assert!(!local("http://example.com/v1").valid());
    assert!(!local("http://127.0.0.1:80@evil.com/v1").valid());
    assert!(!local("").valid());
    assert_eq!(openai.with_language(" fr ").language(), Some("fr"));
}

#[test]
fn an_account_serializes_without_what_it_lacks() {
    let account = account(TranscriptionProvider::Groq);
    let json = serde_json::to_value(&account).unwrap();
    assert_eq!(json["provider"], "groq");
    assert!(json.get("address").is_none() && json.get("language").is_none());
    let back: TranscriptionAccount = serde_json::from_value(json).unwrap();
    assert_eq!(back, account);
    let keyless: TranscriptionAccount = serde_json::from_str(
        r#"{"provider":"compatible","model":"whisper-1","address":"http://localhost:1/v1"}"#,
    )
    .unwrap();
    assert!(keyless.key.is_empty() && keyless.valid());
}

#[test]
fn openai_style_services_get_a_form_with_the_file() {
    for (provider, url) in [
        (
            TranscriptionProvider::OpenAI,
            "https://api.openai.com/v1/audio/transcriptions",
        ),
        (
            TranscriptionProvider::Groq,
            "https://api.groq.com/openai/v1/audio/transcriptions",
        ),
        (
            TranscriptionProvider::Mistral,
            "https://api.mistral.ai/v1/audio/transcriptions",
        ),
    ] {
        let request = ask(&account(provider), &TranscriptionOptions::default());
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, url);
        assert_eq!(request.header_value("Authorization"), Some("Bearer key"));
        assert_eq!(
            request.header_value("Content-Type"),
            Some("multipart/form-data; boundary=voice-test")
        );
        let form = body(&request);
        assert!(form.contains(&format!(
            "name=\"model\"\r\n\r\n{}\r\n",
            provider.default_model()
        )));
        assert!(form.contains("name=\"response_format\"\r\n\r\njson\r\n"));
        assert!(form.contains("filename=\"speech.wav\"\r\nContent-Type: audio/wav"));
        assert!(form.contains("RIFF"));
        assert!(!form.contains("name=\"language\""));
        assert!(form.ends_with("--voice-test--\r\n"));
    }
}

#[test]
fn language_and_prompt_go_where_the_service_takes_them() {
    let options = TranscriptionOptions {
        language: Some("fr"),
        prompt: Some("  Moonframe, Sheprd  "),
    };
    for provider in [TranscriptionProvider::OpenAI, TranscriptionProvider::Groq] {
        let form = body(&ask(&account(provider), &options));
        assert!(form.contains("name=\"language\"\r\n\r\nfr\r\n"));
        assert!(form.contains("name=\"prompt\"\r\n\r\nMoonframe, Sheprd\r\n"));
    }
    let mistral = body(&ask(&account(TranscriptionProvider::Mistral), &options));
    assert!(mistral.contains("name=\"language\"\r\n\r\nfr\r\n"));
    assert!(!mistral.contains("name=\"prompt\""));
    // The account's language stands unless the request names another.
    let german = account(TranscriptionProvider::OpenAI).with_language("de");
    assert!(body(&ask(&german, &TranscriptionOptions::default())).contains("\r\n\r\nde\r\n"));
    assert!(body(&ask(&german, &options)).contains("\r\n\r\nfr\r\n"));
    let bad = TranscriptionOptions {
        language: Some("f r"),
        prompt: None,
    };
    assert!(matches!(
        request(&german, &tone(), &bad, BOUNDARY),
        Err(Error::InvalidAccount)
    ));
}

#[test]
fn a_long_prompt_is_cut_at_a_character() {
    let long = "é".repeat(MAX_PROMPT);
    let options = TranscriptionOptions {
        language: None,
        prompt: Some(&long),
    };
    let form = body(&ask(&account(TranscriptionProvider::OpenAI), &options));
    let sent = form
        .split("name=\"prompt\"\r\n\r\n")
        .nth(1)
        .and_then(|rest| rest.split("\r\n").next())
        .unwrap();
    assert_eq!(sent.len(), MAX_PROMPT);
    assert!(sent.chars().all(|c| c == 'é'));
}

#[test]
fn a_compatible_service_is_asked_at_its_address_without_a_key_when_it_has_none() {
    let keyless = TranscriptionAccount::new(TranscriptionProvider::Compatible, "")
        .with_address("http://localhost:8000/v1/");
    let request = ask(&keyless, &TranscriptionOptions::default());
    assert_eq!(request.url, "http://localhost:8000/v1/audio/transcriptions");
    assert_eq!(request.header_value("Authorization"), None);
    let keyed = TranscriptionAccount::new(TranscriptionProvider::Compatible, "k")
        .with_address("https://stt.example/api");
    let request = ask(&keyed, &TranscriptionOptions::default());
    assert_eq!(request.url, "https://stt.example/api/audio/transcriptions");
    assert_eq!(request.header_value("Authorization"), Some("Bearer k"));
    // A proxy in place of a service's own address keeps the service's path.
    let proxied = account(TranscriptionProvider::Deepgram).with_address("https://dg.example/v1");
    assert!(
        ask(&proxied, &TranscriptionOptions::default())
            .url
            .starts_with("https://dg.example/v1/listen?")
    );
}

#[test]
fn elevenlabs_gets_its_own_form_and_header() {
    let options = TranscriptionOptions {
        language: Some("en"),
        prompt: Some("ignored"),
    };
    let request = ask(&account(TranscriptionProvider::ElevenLabs), &options);
    assert_eq!(request.url, "https://api.elevenlabs.io/v1/speech-to-text");
    assert_eq!(request.header_value("xi-api-key"), Some("key"));
    assert_eq!(request.header_value("Authorization"), None);
    let form = body(&request);
    assert!(form.contains("name=\"model_id\"\r\n\r\nscribe_v2\r\n"));
    assert!(form.contains("name=\"language_code\"\r\n\r\nen\r\n"));
    assert!(!form.contains("ignored"));
}

#[test]
fn deepgram_gets_the_bare_wav_and_its_options_in_the_query() {
    let options = TranscriptionOptions {
        language: Some("en-US"),
        prompt: None,
    };
    let wav = tone();
    let request = request(
        &account(TranscriptionProvider::Deepgram),
        &wav,
        &options,
        BOUNDARY,
    )
    .unwrap();
    assert_eq!(
        request.url,
        "https://api.deepgram.com/v1/listen?model=nova-3&smart_format=true&language=en-US"
    );
    assert_eq!(request.header_value("Authorization"), Some("Token key"));
    assert_eq!(request.header_value("Content-Type"), Some("audio/wav"));
    assert_eq!(request.body, wav);
}

#[test]
fn google_gets_json_with_the_samples_and_a_language_it_requires() {
    let wav = tone();
    let request = ask(
        &account(TranscriptionProvider::Google),
        &TranscriptionOptions::default(),
    );
    assert_eq!(
        request.url,
        "https://speech.googleapis.com/v1/speech:recognize"
    );
    assert_eq!(request.header_value("X-Goog-Api-Key"), Some("key"));
    assert!(!request.url.contains("key"));
    let json: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(json["config"]["encoding"], "LINEAR16");
    assert_eq!(json["config"]["sampleRateHertz"], 16_000);
    assert_eq!(json["config"]["languageCode"], "en-US");
    assert_eq!(json["config"]["model"], "latest_long");
    let pcm = STANDARD
        .decode(json["audio"]["content"].as_str().unwrap())
        .unwrap();
    assert_eq!(pcm, Wav::parse(&wav).unwrap().pcm());
    assert!(TranscriptionProvider::Google.needs_language());
    // It reads the file, so it must be one.
    assert!(matches!(
        request_bytes(TranscriptionProvider::Google, b"not a wav"),
        Err(Error::Wav(_))
    ));
}

#[test]
fn unsupported_recording_rates_reach_the_provider_as_wav_errors() {
    for rate in [0, 7_999, 192_001, u32::MAX] {
        let bytes = Wav::new(rate, vec![1, 2]).to_bytes();
        assert!(matches!(
            request_bytes(TranscriptionProvider::Google, &bytes),
            Err(Error::Wav("unsupported sample rate"))
        ));
    }
}

fn request_bytes(
    provider: TranscriptionProvider,
    bytes: &[u8],
) -> Result<crate::HttpRequest, Error> {
    request(
        &account(provider),
        bytes,
        &TranscriptionOptions::default(),
        BOUNDARY,
    )
}

#[test]
fn an_invalid_account_builds_no_request() {
    let keyless = TranscriptionAccount::new(TranscriptionProvider::OpenAI, "");
    assert!(matches!(
        request_bytes_for(&keyless),
        Err(Error::InvalidAccount)
    ));
    let addressless = TranscriptionAccount::new(TranscriptionProvider::Compatible, "k");
    assert!(matches!(
        request_bytes_for(&addressless),
        Err(Error::InvalidAccount)
    ));
}

fn request_bytes_for(account: &TranscriptionAccount) -> Result<crate::HttpRequest, Error> {
    request(account, &tone(), &TranscriptionOptions::default(), BOUNDARY)
}

#[test]
fn each_answer_gives_its_text() {
    for provider in [
        TranscriptionProvider::OpenAI,
        TranscriptionProvider::Groq,
        TranscriptionProvider::Mistral,
        TranscriptionProvider::Compatible,
        TranscriptionProvider::ElevenLabs,
    ] {
        assert_eq!(
            text(provider, br#"{"text":" bonjour "}"#).unwrap(),
            "bonjour"
        );
        assert!(matches!(
            text(provider, br#"{"words":[]}"#),
            Err(Error::NoText)
        ));
    }
    let deepgram = br#"{"results":{"channels":[{"alternatives":[{"transcript":"hello there","confidence":0.9}]}]}}"#;
    assert_eq!(
        text(TranscriptionProvider::Deepgram, deepgram).unwrap(),
        "hello there"
    );
    assert!(matches!(
        text(TranscriptionProvider::Deepgram, br#"{"results":{}}"#),
        Err(Error::NoText)
    ));
    let google = br#"{"results":[{"alternatives":[{"transcript":"one"}]},{"alternatives":[{"transcript":" two"}]}]}"#;
    assert_eq!(
        text(TranscriptionProvider::Google, google).unwrap(),
        "one two"
    );
    assert_eq!(text(TranscriptionProvider::Google, b"{}").unwrap(), "");
    assert!(matches!(
        text(TranscriptionProvider::OpenAI, b"<html>"),
        Err(Error::Json(_))
    ));
}

#[test]
fn a_key_never_shows_in_an_account_debug() {
    let account = TranscriptionAccount::new(TranscriptionProvider::OpenAI, ApiKey::new("sk-xyz"));
    assert!(!format!("{account:?}").contains("sk-xyz"));
}
