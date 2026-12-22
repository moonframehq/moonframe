use crate::{
    ApiKey, Error, HttpRequest, Method, Multipart, boundary, error_detail, refusal, refusal_message,
};

#[test]
fn a_refusal_is_read_in_each_services_shape() {
    for (body, words) in [
        (r#"{"error":{"message":"bad key"}}"#, "bad key"),
        (r#"{"detail":{"status":"x","message":"quota"}}"#, "quota"),
        (r#"{"detail":"Not found"}"#, "Not found"),
        (r#"{"message":"Too many"}"#, "Too many"),
        (
            r#"{"err_code":"INVALID_AUTH","err_msg":"Invalid credentials."}"#,
            "Invalid credentials.",
        ),
        (r#"{"error":"plain"}"#, "plain"),
    ] {
        assert_eq!(
            refusal_message(body.as_bytes()).as_deref(),
            Some(words),
            "{body}"
        );
    }
    assert_eq!(refusal_message(b"<html>oops</html>"), None);
    assert_eq!(refusal_message(br#"{"error":{"code":1}}"#), None);
}

#[test]
fn a_refusal_without_words_shows_its_body_on_one_line() {
    assert_eq!(error_detail(b"  Bad\n\tgateway\r\n "), "Bad gateway");
    assert_eq!(error_detail(b""), "it gave no reason");
    let long = "x".repeat(1000);
    let detail = error_detail(long.as_bytes());
    assert_eq!(detail.chars().count(), 401);
    assert!(detail.ends_with('…'));
    match refusal(502, b"upstream down") {
        Error::Refused { status, detail } => {
            assert_eq!(status, 502);
            assert_eq!(detail, "upstream down");
        },
        other => panic!("{other:?}"),
    }
    assert_eq!(
        refusal(401, br#"{"error":{"message":"no"}}"#).to_string(),
        "The provider returned HTTP 401: no"
    );
}

#[test]
fn a_multipart_body_has_its_fields_and_file_and_closes() {
    let mut form = Multipart::new("b0und");
    form.text("model", "tiny")
        .file("file", "speech.wav", "audio/wav", b"RIFF");
    assert_eq!(form.content_type(), "multipart/form-data; boundary=b0und");
    let body = String::from_utf8(form.finish()).unwrap();
    assert_eq!(
        body,
        "--b0und\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\ntiny\r\n\
         --b0und\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\n\
         Content-Type: audio/wav\r\n\r\nRIFF\r\n--b0und--\r\n"
    );
}

#[test]
fn a_boundary_is_hex_of_the_random_bytes() {
    assert_eq!(boundary(&[0, 15, 255]), "voice-000fff");
}

#[test]
fn a_request_never_shows_its_headers_in_debug() {
    let request = HttpRequest::get("https://a.example/x").bearer("sk-secret");
    assert_eq!(request.method, Method::Get);
    assert_eq!(request.method.as_str(), "GET");
    assert_eq!(
        request.header_value("authorization"),
        Some("Bearer sk-secret")
    );
    assert!(!format!("{request:?}").contains("sk-secret"));
    assert!(HttpRequest::get("x").bearer("").headers.is_empty());
}

#[test]
fn a_key_is_redacted_and_checked() {
    let key = ApiKey::new("sk-123");
    assert_eq!(format!("{key:?}"), "ApiKey(redacted)");
    assert_eq!(format!("{:?}", ApiKey::default()), "ApiKey(none)");
    assert!(key.valid());
    assert!(!ApiKey::new("").valid());
    assert!(ApiKey::new("").valid_or_empty());
    assert!(!ApiKey::new("has space").valid());
    assert!(!ApiKey::new("x".repeat(2000)).valid());
    let json = serde_json::to_string(&key).unwrap();
    assert_eq!(json, "\"sk-123\"");
    assert_eq!(serde_json::from_str::<ApiKey>(&json).unwrap(), key);
}
