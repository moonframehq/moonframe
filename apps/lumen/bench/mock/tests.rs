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
    assert!(request(&mut &probe[..], route, &mut buf).unwrap().is_none());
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
    assert!(
        request(&mut &raw[..], "/v1/messages", &mut buf)
            .unwrap()
            .is_some()
    );
    assert_eq!(buf, b"{}");
}
