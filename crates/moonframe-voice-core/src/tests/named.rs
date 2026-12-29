//! Google Cloud's and Coqui's requests, each in its own words.

use {
    crate::{
        ApiKey,
        tts::{coqui, google},
    },
    base64::{Engine, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
};

#[test]
fn googles_voice_is_named_with_its_language() {
    let key = ApiKey::new("k");
    let request = google::request(&key, "Bonjour", "Kore", "fr", 1.2).unwrap();
    assert_eq!(request.header_value("x-goog-api-key"), Some("k"));
    let body: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(
        body["voice"],
        json!({
            "languageCode": "fr-FR", "name": "fr-FR-Chirp3-HD-Kore",
        })
    );
    assert_eq!(body["audioConfig"]["speakingRate"], json!(1.2));
    let named = |language: &str| {
        let request = google::request(&key, "Hi", "", language, 1.0).unwrap();
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        body["voice"]["name"].as_str().unwrap().to_owned()
    };
    assert_eq!(named(""), "en-US-Chirp3-HD-Aoede");
    assert_eq!(named("en-GB"), "en-GB-Chirp3-HD-Aoede");
    assert_eq!(named("uk"), "uk-UA-Chirp3-HD-Aoede");
    // Its only Portuguese.
    assert_eq!(named("pt"), "pt-BR-Chirp3-HD-Aoede");
    assert!(google::request(&ApiKey::default(), "Hi", "", "en", 1.0).is_err());
    assert!(google::request(&key, " ", "", "en", 1.0).is_err());

    let answer = json!({ "audioContent": STANDARD.encode(b"RIFF") });
    assert_eq!(
        google::sound(answer.to_string().as_bytes()).unwrap(),
        b"RIFF"
    );
    assert!(google::sound(b"no").is_err());
}

#[test]
fn a_coqui_server_is_told_by_how_it_lists_voices() {
    let names = |body: &str| {
        let voices = coqui::parse_voices(body.as_bytes())?;
        Some(
            voices
                .into_iter()
                .map(|voice| voice.name)
                .collect::<Vec<_>>(),
        )
    };
    let listed = names("tacotron2-DDC en u\n");
    assert_eq!(listed.unwrap(), ["tacotron2-DDC"]);
    let several = names("Claribel Dervla multilingual u\n\np225 en u\n");
    assert_eq!(several.unwrap(), ["Claribel Dervla", "p225"]);
    let broken = coqui::parse_voices(b"ED\n en u\np225 en u\n").unwrap();
    let broken: Vec<_> = (broken.iter())
        .map(|voice| (voice.voice_id.as_str(), voice.name.as_str()))
        .collect();
    assert_eq!(broken, [("ED\n", "ED"), ("p225", "p225")]);
    for other in [
        "",
        "not found\np225 en u\n",
        "p225 en u\nnot found\n",
        " en u\n",
        "[\"a\"]",
        "<html lang=en>\n",
        "not found",
        "{\"voices\": []}",
    ] {
        assert_eq!(names(other), None, "{other}");
    }
    let base = url::Url::parse("http://localhost:5002").unwrap();
    let request = coqui::request(&base, "Hi there", "", "").unwrap();
    assert_eq!(request.url, "http://localhost:5002/api/tts");
    assert_eq!(request.body, b"text=Hi+there");
}
