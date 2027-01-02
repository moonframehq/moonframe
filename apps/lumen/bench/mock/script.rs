//! Prepare all batches of server-sent events before a client starts.
use serde_json::{Value, json};

pub(super) const MODEL: &str = "gpt-5.4";
const HEAD: &str =
    "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

pub(super) struct Turn {
    pub prompt: String,
    pub answer: String,
    pub markers: [String; 2],
    pub first: Vec<u8>,
    pub middle: Vec<Vec<u8>>,
    pub tail: Vec<u8>,
}

impl Turn {
    pub fn new(n: usize, messages: bool) -> Self {
        Self::build(n, messages, false)
    }

    pub fn build(n: usize, messages: bool, words: bool) -> Self {
        // Rotate the leading letters so an incremental redraw emits a whole marker.
        let marker = |offset: usize| -> String {
            let number = (n - 1) * 2 + offset;
            // Preserve the first 13 pairs, then mix in the higher base-26
            // digits so an earlier turn cannot satisfy a later marker check.
            (0..8)
                .map(|j| {
                    let digit = match j {
                        1 => number / 26,
                        2 => number / (26 * 26),
                        _ => 0,
                    };
                    char::from(b'A' + ((number + digit + j * 3) % 26) as u8)
                })
                .collect()
        };
        let (prompt, markers, a, b) = if n == 0 {
            (
                String::new(),
                Default::default(),
                "Terminal".into(),
                " study".into(),
            )
        } else {
            let markers = [marker(0), marker(1)];
            let a = format!("{} checked. The input is valid.\n\n", markers[0]);
            let b = format!("{} confirmed. The review is complete.", markers[1]);
            (format!("Review example {n:03}"), markers, a, b)
        };
        let answer = format!("{a}{b}");
        let mut turn = Self {
            prompt,
            answer,
            markers,
            first: HEAD.as_bytes().to_vec(),
            middle: Vec::new(),
            tail: Vec::new(),
        };
        let chunks = if words {
            a.split_inclusive(' ')
                .chain(b.split_inclusive(' '))
                .collect::<Vec<_>>()
        } else {
            vec![a.as_str(), b.as_str()]
        };
        turn.middle.resize_with(chunks.len() - 2, Vec::new);
        if messages {
            turn.messages(n, &chunks);
        } else {
            turn.responses(n, &chunks);
        }
        turn
    }

    fn batches(&mut self) -> impl Iterator<Item = &mut Vec<u8>> {
        std::iter::once(&mut self.first)
            .chain(&mut self.middle)
            .chain(std::iter::once(&mut self.tail))
    }

    fn responses(&mut self, n: usize, chunks: &[&str]) {
        let mut sequence = 0;
        let mut send = |bytes: &mut Vec<u8>, kind: &str, mut event: Value| {
            event["sequence_number"] = json!(sequence);
            sequence += 1;
            emit(bytes, kind, event);
        };
        let id = format!("msg_{n}");
        let mut response =
            json!({"id":format!("resp_{n}"), "model":MODEL, "status":"in_progress", "output":[]});
        let mut item = json!({"id":id,"role":"assistant","type":"message","content":[],"status":"in_progress"});
        let mut part = json!({"type":"output_text","text":"","annotations":[]});
        let mut fields = json!({"output_index":0,"item_id":id,"content_index":0});
        let first = &mut self.first;
        send(first, "response.created", json!({"response":response}));
        send(
            first,
            "response.output_item.added",
            json!({"output_index":0,"item":item}),
        );
        fields["part"] = part.clone();
        send(first, "response.content_part.added", fields.clone());
        fields.as_object_mut().unwrap().remove("part");
        for (bytes, text) in self.batches().zip(chunks) {
            fields["delta"] = json!(text);
            send(bytes, "response.output_text.delta", fields.clone());
        }
        let tail = &mut self.tail;
        fields.as_object_mut().unwrap().remove("delta");
        fields["text"] = json!(self.answer);
        send(tail, "response.output_text.done", fields.clone());
        fields.as_object_mut().unwrap().remove("text");
        part["text"] = json!(self.answer);
        fields["part"] = part.clone();
        send(tail, "response.content_part.done", fields);
        item["content"] = json!([part]);
        item["status"] = json!("completed");
        send(
            tail,
            "response.output_item.done",
            json!({"output_index":0,"item":item}),
        );
        response["status"] = json!("completed");
        response["output"] = json!([item]);
        response["usage"] = json!({"input_tokens":100,"output_tokens":20,"total_tokens":120,
            "input_tokens_details":{"cached_tokens":0},"output_tokens_details":{"reasoning_tokens":0}});
        send(tail, "response.completed", json!({"response":response}));
    }

    fn messages(&mut self, n: usize, chunks: &[&str]) {
        emit(
            &mut self.first,
            "message_start",
            json!({"message":{"id":format!("msg_{n}"),
            "type":"message","model":MODEL,"role":"assistant","content":[],"stop_reason":null,
            "stop_sequence":null,"usage":{"input_tokens":100,"output_tokens":1}}}),
        );
        emit(
            &mut self.first,
            "content_block_start",
            json!({"index":0,"content_block":{"type":"text","text":""}}),
        );
        for (bytes, text) in self.batches().zip(chunks) {
            emit(
                bytes,
                "content_block_delta",
                json!({"index":0,"delta":{"type":"text_delta","text":text}}),
            );
        }
        emit(&mut self.tail, "content_block_stop", json!({"index":0}));
        emit(
            &mut self.tail,
            "message_delta",
            json!({"delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":20}}),
        );
        emit(&mut self.tail, "message_stop", json!({}));
    }
}

fn emit(bytes: &mut Vec<u8>, kind: &str, mut event: Value) {
    use std::io::Write;
    event["type"] = json!(kind);
    writeln!(bytes, "event: {kind}\ndata: {event}\n").unwrap();
}

/// The first completion in a file-read turn requests exactly one call.
pub(super) fn read_call(n: usize, name: &str) -> Vec<u8> {
    let mut bytes = HEAD.as_bytes().to_vec();
    let mut response =
        json!({"id":format!("resp_tool_{n}"), "model":MODEL, "status":"in_progress","output":[]});
    let id = format!("fc_{n}");
    let mut item = json!({"id":id,"type":"function_call","name":name,"call_id":format!("call_{n}"),
        "status":"in_progress","arguments":""});
    let args = json!({"path":format!("sample-{n:03}.txt")}).to_string();
    emit(
        &mut bytes,
        "response.created",
        json!({"sequence_number":0,"response":response}),
    );
    emit(
        &mut bytes,
        "response.output_item.added",
        json!({"sequence_number":1,"output_index":0,"item":item}),
    );
    emit(
        &mut bytes,
        "response.function_call_arguments.delta",
        json!({"sequence_number":2,"output_index":0,"item_id":id,"delta":args}),
    );
    emit(
        &mut bytes,
        "response.function_call_arguments.done",
        json!({"sequence_number":3,"output_index":0,"item_id":id,"arguments":args}),
    );
    item["arguments"] = json!(args);
    item["status"] = json!("completed");
    emit(
        &mut bytes,
        "response.output_item.done",
        json!({"sequence_number":4,"output_index":0,"item":item}),
    );
    response["status"] = json!("completed");
    response["output"] = json!([item]);
    response["usage"] = json!({"input_tokens":100,"output_tokens":12,"total_tokens":112});
    emit(
        &mut bytes,
        "response.completed",
        json!({"sequence_number":5,"response":response}),
    );
    bytes
}
