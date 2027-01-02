use super::*;

fn deltas(bytes: &[u8]) -> Vec<String> {
    std::str::from_utf8(bytes)
        .unwrap()
        .lines()
        .filter_map(|s| s.strip_prefix("data: "))
        .filter_map(|s| {
            let event: Value = serde_json::from_str(s).unwrap();
            match event["type"].as_str()? {
                "response.output_text.delta" => Some(event["delta"].as_str()?.to_owned()),
                "content_block_delta" => Some(event["delta"]["text"].as_str()?.to_owned()),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn same_script_for_responses_and_messages() {
    let mut replies = Vec::new();
    for messages in [false, true] {
        let turn = Turn::new(1, messages);
        let a = deltas(&turn.first);
        let b = deltas(&turn.tail);
        assert_eq!(a, ["ADGJMPSV checked. The input is valid.\n\n"]);
        assert_eq!(b, ["BEHKNQTW confirmed. The review is complete."]);
        assert_eq!(a[0].clone() + &b[0], turn.answer);
        replies.push(turn.answer);
    }
    assert_eq!(replies[0], replies[1]);
}

#[test]
fn exact_history_including_both_paragraphs() {
    let turns = [Turn::new(1, false), Turn::new(2, false)];
    let mut req: Request = serde_json::from_value(json!({
        "model":MODEL, "stream":true, "tools":[{},{}], "input":[
            {"role":"system", "content":"App context"},
            {"role":"user","content":turns[0].prompt},
            {"role":"assistant","content":[{"text":turns[0].answer}]},
            {"role":"user","content":turns[1].prompt}
        ]
    }))
    .unwrap();
    assert_eq!(req.tools.len(), 2);
    assert!(!req.validate(&turns, 1, false).unwrap());
    assert!(req.validate(&turns, 0, false).is_err());
    assert!(req.validate(&turns, 2, false).is_err());
    req.input[2].content = json!(deltas(&turns[0].first)[0]);
    assert!(req.validate(&turns, 1, false).is_err());
}

#[test]
fn title_request_does_not_consume_a_turn() {
    let req: Request=serde_json::from_value(json!({
        "model":MODEL,"stream":true,"input":[{"role":"user","content":"Title for User prompt: Review example 001"}]
    })).unwrap();
    assert!(req.validate(&[], 0, true).unwrap());
    assert!(req.validate(&[], 0, false).is_err());
}

#[test]
fn bounded_http_requests() {
    let mut buf = vec![];
    let route = "/v1/responses";
    let probe = b"GET /v1/responses HTTP/1.1\r\nUpgrade: websocket\r\n\r\n";
    assert!(matches!(
        request(&mut &probe[..], route, &mut buf).unwrap(),
        RequestKind::Probe
    ));
    for header in [
        "Content-Length: 8388609",
        "Transfer-Encoding: chunked",
        "Content-Length: 1\r\ncontent-length: 2",
        "Content-Length: 5",
    ] {
        let raw = format!("POST {route} HTTP/1.1\r\n{header}\r\n\r\n{{}}");
        assert!(request(&mut raw.as_bytes(), route, &mut buf).is_err());
    }
    let raw = b"POST /v1/messages?beta=true HTTP/1.1\r\ncontent-length: 2\r\n\r\n{}";
    assert!(request(&mut &raw[..], route, &mut buf).is_err());
    assert!(matches!(
        request(&mut &raw[..], "/v1/messages", &mut buf).unwrap(),
        RequestKind::Post(_)
    ));
    assert_eq!(buf, b"{}");
}

#[test]
fn word_events_keep_identical_text_on_both_wires() {
    for messages in [false, true] {
        let turn = Turn::build(13, messages, true);
        let chunks: Vec<_> = std::iter::once(&turn.first)
            .chain(&turn.middle)
            .chain(std::iter::once(&turn.tail))
            .map(|batch| {
                let pieces = deltas(batch);
                assert_eq!(pieces.len(), 1);
                pieces.into_iter().next().unwrap()
            })
            .collect();
        assert_eq!(chunks.concat(), Turn::new(13, messages).answer);
        assert_eq!(chunks.len(), turn.answer.split_whitespace().count());
    }
}

#[test]
fn host_context_does_not_replace_the_scripted_prompt() {
    let turns = [Turn::new(1, false)];
    let mut request: Request = serde_json::from_value(json!({
        "model":MODEL, "stream":true, "input":[
            {"role":"user","content":"<sheprd sum=\"test\">Context</sheprd>\nReview example 001"}
        ]
    }))
    .unwrap();
    assert!(!request.validate(&turns, 0, false).unwrap());
    request.input[0].content =
        json!("<sheprd sum=\"test\">Review example 001</sheprd>\nUnexpected");
    assert!(request.validate(&turns, 0, false).is_err());
}

#[test]
fn copilot_replays_timestamped_user_messages_in_order() {
    let turns = [Turn::new(1, false), Turn::new(2, false)];
    let stamp = "<current_datetime>2027-01-01T00:00:00Z</current_datetime>\n\n";
    let mut req: Request = serde_json::from_value(json!({
        "model":MODEL, "stream":true, "input":[
            {"role":"user","content":[{"type":"input_text","text":format!(
                "{stamp}<sheprd sum=\"test\">Context</sheprd>\n{}", turns[0].prompt
            )}]},
            {"role":"assistant","content":[{"type":"output_text","text":turns[0].answer}]},
            {"role":"user","content":[{"type":"input_text","text":format!("{stamp}{}", turns[1].prompt)}]}
        ]
    })).unwrap();
    assert!(!req.validate(&turns, 1, false).unwrap());
    req.input[2].content[0]["text"] = json!(format!("{stamp}{}", turns[0].prompt));
    assert!(req.validate(&turns, 1, false).is_err());
    req.input[2].content[0]["text"] = json!(format!("<current_datetime>{}", turns[1].prompt));
    assert!(req.validate(&turns, 1, false).is_err());
}

#[test]
fn file_read_requires_a_single_matching_output() {
    let output = json!({"type":"function_call_output","call_id":"call_1","output":"LUMEN_FILE_001_VERIFIED"});
    let mut req: Request =
        serde_json::from_value(json!({"model":MODEL,"stream":true,"input":[output]})).unwrap();
    assert!(req.verify_read(1).is_ok());
    assert!(req.verify_read(2).is_err());
    req.input[0].output = json!({"metadata":"LUMEN_FILE_001_VERIFIED"});
    assert!(req.verify_read(1).is_err());
    req.input[0].output = json!([{"type":"input_text","text":"LUMEN_FILE_001_VERIFIED"}]);
    assert!(req.verify_read(1).is_ok());
    req.input[0].kind = "unrelated".into();
    assert!(req.verify_read(1).is_err());
    req.input = serde_json::from_value(json!([output, output])).unwrap();
    assert!(req.verify_read(1).is_err());
}

#[test]
fn all_supported_turns_have_unique_markers() {
    let mut seen = std::collections::HashSet::new();
    for n in 1..=999 {
        for marker in Turn::new(n, false).markers {
            assert!(seen.insert(marker));
        }
    }
}
