use {
    crate::{
        Error, Method,
        tts::{
            MAX_TEXT, SpeechAccount, SpeechAnswer, SpeechProvider, elevenlabs_voices,
            elevenlabs_voices_request,
            gemini::{self, Events},
            request,
        },
        wav::header,
    },
    base64::{Engine, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
    std::collections::HashSet,
};

fn account(provider: SpeechProvider) -> SpeechAccount {
    SpeechAccount::new(provider, "key")
}

fn json_body(request: &crate::HttpRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap()
}

fn custom(address: Option<&str>, model: Option<&str>) -> SpeechAccount {
    SpeechAccount {
        provider: SpeechProvider::Custom,
        voice: "alloy".into(),
        key: "".into(),
        address: address.map(str::to_owned),
        model: model.map(str::to_owned),
    }
}

#[test]
fn every_provider_has_a_name_an_id_and_a_default_voice() {
    let mut ids = HashSet::new();
    for &provider in SpeechProvider::ALL {
        assert!(!provider.name().is_empty());
        assert!(ids.insert(provider.id()));
        assert_eq!(SpeechProvider::from_id(provider.id()), Some(provider));
        assert_eq!(serde_json::to_value(provider).unwrap(), provider.id());
        let choices = provider.voice_choices();
        if provider == SpeechProvider::Custom {
            assert!(choices.is_empty());
        } else {
            assert_eq!(choices[0].voice_id, provider.default_voice());
        }
        assert_eq!(provider.needs_address(), provider == SpeechProvider::Custom);
        assert_eq!(provider.key_optional(), provider == SpeechProvider::Custom);
    }
    let gemini = SpeechProvider::Gemini.voice_choices();
    assert_eq!(gemini.len(), gemini::VOICES.len());
    assert_eq!(gemini[1].name, "Puck · Upbeat");
}

#[test]
fn an_account_checks_its_key_voice_and_address() {
    for &provider in SpeechProvider::ALL {
        if provider != SpeechProvider::Custom {
            assert!(account(provider).valid(), "{provider:?}");
            assert!(!SpeechAccount::new(provider, "").valid());
            assert!(!account(provider).with_voice("a/b").valid());
            assert!(!account(provider).with_voice("").valid());
            assert!(!account(provider).with_voice("v".repeat(97)).valid());
        }
    }
    assert!(custom(Some("http://localhost:8000/v1"), None).valid());
    assert!(custom(Some("http://192.168.1.3:8000/v1"), Some("kokoro")).valid());
    assert!(!custom(None, None).valid());
    assert!(!custom(Some("http://example.com/v1"), None).valid());
    assert!(!custom(Some("https://a.example"), Some("a?b")).valid());
    // A custom voice may carry dots and spaces, read from the JSON body.
    assert!(
        custom(Some("https://a.example"), None)
            .with_voice("af_bella.v2 en")
            .valid()
    );
    assert_eq!(
        custom(Some("https://a.example"), Some(" ")).model(),
        SpeechProvider::CUSTOM_MODEL
    );
}

#[test]
fn every_provider_asks_for_its_quickest_answer() {
    let elevenlabs = request(&account(SpeechProvider::ElevenLabs), "Hi.").unwrap();
    assert_eq!(
        elevenlabs.http.url,
        "https://api.elevenlabs.io/v1/text-to-speech/JBFqnCBsd6RMkjVDRZzb/stream"
    );
    assert_eq!(elevenlabs.http.header_value("xi-api-key"), Some("key"));
    assert_eq!(json_body(&elevenlabs.http)["model_id"], "eleven_flash_v2_5");
    assert_eq!(elevenlabs.answer, SpeechAnswer::Mp3);

    let openai = request(&account(SpeechProvider::OpenAI), "Hi.").unwrap();
    assert_eq!(openai.http.url, "https://api.openai.com/v1/audio/speech");
    assert_eq!(
        openai.http.header_value("Authorization"),
        Some("Bearer key")
    );
    let body = json_body(&openai.http);
    assert_eq!(body["response_format"], "pcm");
    assert_eq!(body["voice"], "marin");
    assert_eq!(body["input"], "Hi.");
    assert_eq!(openai.answer, SpeechAnswer::Pcm(24_000));

    let openrouter = request(&account(SpeechProvider::OpenRouter), "Hi.").unwrap();
    assert_eq!(
        openrouter.http.url,
        "https://openrouter.ai/api/v1/audio/speech"
    );
    assert_eq!(openrouter.answer, SpeechAnswer::Mp3);

    let deepgram = request(&account(SpeechProvider::Deepgram), "Hi.").unwrap();
    assert!(
        deepgram
            .http
            .url
            .contains("encoding=linear16&container=none&sample_rate=24000&model=aura-2-thalia-en")
    );
    assert_eq!(
        deepgram.http.header_value("Authorization"),
        Some("Token key")
    );
    assert_eq!(json_body(&deepgram.http), json!({ "text": "Hi." }));
    assert_eq!(deepgram.answer, SpeechAnswer::Pcm(24_000));

    let gemini = request(&account(SpeechProvider::Gemini), "Hi.").unwrap();
    assert!(gemini.http.url.ends_with(":streamGenerateContent?alt=sse"));
    assert_eq!(gemini.http.header_value("x-goog-api-key"), Some("key"));
    let config = &json_body(&gemini.http)["generationConfig"];
    assert_eq!(config["responseModalities"][0], "AUDIO");
    assert_eq!(
        config["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"],
        "Kore"
    );
    assert_eq!(gemini.answer, SpeechAnswer::Events);
    for speech in [elevenlabs, openai, deepgram, gemini] {
        assert_eq!(speech.http.method, Method::Post);
        assert_eq!(
            speech.http.header_value("Content-Type"),
            Some("application/json")
        );
    }
}

#[test]
fn a_custom_service_is_asked_for_wav_at_its_address() {
    let speech = request(&custom(Some("http://localhost:8000/v1/"), None), "Hi.").unwrap();
    assert_eq!(speech.http.url, "http://localhost:8000/v1/audio/speech");
    assert_eq!(speech.http.header_value("Authorization"), None);
    let body = json_body(&speech.http);
    assert_eq!(body["model"], SpeechProvider::CUSTOM_MODEL);
    assert_eq!(body["response_format"], "wav");
    assert_eq!(speech.answer, SpeechAnswer::Wav);
    let mut named = custom(Some("https://box.example/v1"), Some("kokoro"));
    named.key = "k".into();
    let speech = request(&named, "Hi.").unwrap();
    assert_eq!(json_body(&speech.http)["model"], "kokoro");
    assert_eq!(speech.http.header_value("Authorization"), Some("Bearer k"));
    assert!(matches!(
        request(&custom(None, None), "Hi."),
        Err(Error::InvalidAccount)
    ));
}

#[test]
fn text_must_be_there_and_not_too_long() {
    let openai = account(SpeechProvider::OpenAI);
    assert!(matches!(
        request(&openai, "  "),
        Err(Error::TextLength { .. })
    ));
    assert!(matches!(
        request(&openai, &"a".repeat(MAX_TEXT + 1)),
        Err(Error::TextLength { max: MAX_TEXT })
    ));
    assert!(request(&openai, &"a".repeat(MAX_TEXT)).is_ok());
}

#[test]
fn elevenlabs_lists_the_accounts_voices() {
    let request = elevenlabs_voices_request(&"key".into()).unwrap();
    assert_eq!(request.method, Method::Get);
    assert!(
        request
            .url
            .starts_with("https://api.elevenlabs.io/v2/voices")
    );
    assert_eq!(request.header_value("xi-api-key"), Some("key"));
    assert!(elevenlabs_voices_request(&"".into()).is_err());
    let voices = elevenlabs_voices(
        br#"{"voices":[{"voice_id":"a1","name":"Alice"},{"voice_id":"b2"},{"voice_id":""},{"name":"x"}]}"#,
    )
    .unwrap();
    let ids: Vec<(&str, &str)> = voices
        .iter()
        .map(|v| (v.voice_id.as_str(), v.name.as_str()))
        .collect();
    assert_eq!(ids, [("a1", "Alice"), ("b2", "b2")]);
    assert!(elevenlabs_voices(b"nope").is_err());
}

fn event(mime: &str, audio: &[u8]) -> String {
    let event = json!({ "candidates": [{ "content": { "parts": [
        { "inlineData": { "mimeType": mime, "data": STANDARD.encode(audio) } }
    ] } }] });
    format!("data: {event}\r\n")
}

#[test]
fn gemini_events_become_one_wav_stream_at_their_rate() {
    let mime = "audio/L16;codec=pcm;rate=16000";
    let mut events = Events::default();
    let mut stream = events.line(&event(mime, &[1, 0])).unwrap();
    assert!(events.started());
    stream.extend(events.line(": keep-alive").unwrap());
    stream.extend(events.line("").unwrap());
    stream.extend(events.line(&event(mime, &[2, 0])).unwrap());
    let mut expected = header(16_000, 1);
    expected.extend([1, 0, 2, 0]);
    assert_eq!(stream, expected);
    let plain = Events::default()
        .line(&event("audio/pcm", &[0, 0]))
        .unwrap();
    assert_eq!(plain[..44], header(gemini::RATE, 1)[..]);
    assert_eq!(gemini::rate("audio/L16;rate=99"), gemini::RATE);
    assert_eq!(gemini::rate("audio/L16; rate=48000"), 48_000);
}

#[test]
fn a_gemini_wav_piece_keeps_its_own_header() {
    let mut file = header(24_000, 1);
    file.extend([5, 0]);
    assert_eq!(
        Events::default().line(&event("audio/wav", &file)).unwrap(),
        file
    );
}

#[test]
fn a_gemini_error_fails_and_a_blocked_prompt_reads_empty() {
    let mut events = Events::default();
    let error = r#"data: {"error":{"code":400,"message":"API key not valid."}}"#;
    match events.line(error) {
        Err(Error::Stream(message)) => assert_eq!(message, "API key not valid."),
        other => panic!("{other:?}"),
    }
    let blocked = r#"data: {"promptFeedback":{"blockReason":"OTHER"}}"#;
    assert!(events.line(blocked).unwrap().is_empty());
    assert!(!events.started());
    let bad = r#"data: {"candidates":[{"content":{"parts":[{"inlineData":{"data":"*"}}]}}]}"#;
    assert!(matches!(events.line(bad), Err(Error::Base64(_))));
    assert!(matches!(events.line("data: {"), Err(Error::Json(_))));
}
