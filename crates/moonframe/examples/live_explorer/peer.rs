//! A single opt-in JSON line per question. The host never interprets a
//! reply as a shell message or exposes a ticket, target or provider input.
use {
    crate::journey::{Review, explanation, window::Pick},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        io::{self, BufRead, Read, Write},
        sync::{
            Arc,
            mpsc::{self, SyncSender},
        },
        thread,
    },
};

pub fn question(request: u64, goal: &str, pick: &Pick, choices: &[u32]) -> Value {
    json!({"request":request,"goal":goal,"layout":{
        "feature":"file_size","value_available":true,"shown":pick.shown,
        "pane_points":pick.width,"show_from_points":pick.minimum},
        "allowed_minimums":choices,
        "instruction":"Reply with one JSON line containing request and minimum. Use null for minimum if no edit is needed or possible. A smaller minimum spends more filename space. Only a person can approve the preview."})
}

fn decode(question: &Value, line: &[u8]) -> Result<Value, String> {
    let invalid = "Invalid suggestion. Inspect the selection again.";
    let msg = serde_json::from_slice::<Value>(line).map_err(|_| invalid)?;
    if !msg
        .as_object()
        .is_some_and(|o| o.len() == 2 && o.contains_key("minimum"))
        || msg["request"] != question["request"]
        || !(msg["minimum"].is_null()
            || question["allowed_minimums"]
                .as_array()
                .is_some_and(|a| a.contains(&msg["minimum"])))
    {
        return Err(invalid.into());
    }
    Ok(msg)
}

fn exchange(question: &Value, reader: &mut impl BufRead) -> io::Result<Vec<u8>> {
    writeln!(io::stdout(), "{question}")?;
    io::stdout().flush()?;
    let mut line = Vec::new();
    reader.take(1025).read_until(b'\n', &mut line)?;
    if line.len() > 1024 || line.last() != Some(&b'\n') {
        return Err(io::Error::other("Missing or oversized suggestion."));
    }
    Ok(line)
}

pub fn start(review: &Review, host: Handle) -> Result<SyncSender<Value>, String> {
    let worker = Arc::downgrade(&review.0);
    let (send, receive) = mpsc::sync_channel::<Value>(1);
    thread::Builder::new()
        .name("layout-peer".into())
        .spawn(move || {
            let mut reader = io::stdin().lock();
            for question in receive {
                let answer = exchange(&question, &mut reader);
                let Some(worker) = worker.upgrade() else {
                    break;
                };
                let Ok(mut worker) = worker.lock() else {
                    break;
                };
                let current = question["request"] == worker.seq && worker.offer.is_some();
                let Ok(line) = answer else {
                    worker.peer = None;
                    worker.enabled = false;
                    if current {
                        worker.publish(
                            &host,
                            Err("Agent disconnected. Inspect again to choose locally.".into()),
                        );
                    }
                    break;
                };
                if !current {
                    continue;
                }
                let result = match decode(&question, &line) {
                    Ok(msg) if msg["minimum"].is_null() => {
                        let Some(pick) = worker.offer.take() else {
                            continue;
                        };
                        Ok(explanation(&pick))
                    },
                    Ok(msg) => worker.preview(&msg),
                    Err(error) => Err(error),
                };
                worker.publish(&host, result);
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(send)
}

#[cfg(test)]
mod tests {
    use {crate::journey::peer::decode, serde_json::json};
    #[test]
    fn only_current_suggestions_can_reach_preview() {
        let question = json!({"request":4,"allowed_minimums":[201,231]});
        for bad in [
            r#"{"request":3,"minimum":201}"#,
            r#"{"request":4,"minimum":232}"#,
            r#"{"request":4,"minimum":201,"approve":true}"#,
            r#"{"request":4,"op":"approve"}"#,
            r#"{"request":4,"minimum":"201"}"#,
            "null",
            "{} {}",
        ] {
            assert!(decode(&question, bad.as_bytes()).is_err());
        }
        for valid in [
            r#"{"request":4,"minimum":null}"#,
            r#"{"request":4,"minimum":231}"#,
        ] {
            assert!(decode(&question, valid.as_bytes()).is_ok());
        }
    }
}
