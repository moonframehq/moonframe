//! The permission mode a mod's sessions take before their first prompt.

use super::*;

/// Answers the handshake and the session, then `session/set_mode` with what
/// the test puts for `ANSWER`, and any prompt with an ended turn.
const AGENT: &str = r#"
out=$1
reply() { printf '%s\n' "$1"; }
read -r line; printf '%s\n' "$line" >>"$out"
reply '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{}}}'
read -r line; printf '%s\n' "$line" >>"$out"
reply '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}'
read -r line; printf '%s\n' "$line" >>"$out"
reply '{"jsonrpc":"2.0","id":3,ANSWER}'
read -r line || exit; printf '%s\n' "$line" >>"$out"
reply '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
sleep 30
"#;

fn rig_in_mode(answer: &str) -> Rig {
    let mut rig = rig_with(&AGENT.replace("ANSWER", answer), json!({}));
    rig.acp.sessions = session::Sessions::from_settings(
        &json!({ "session": { "feedback": { "claude": { "mode": "default" } } } }),
    );
    rig
}

fn methods(rig: &Rig) -> Vec<Value> {
    let sent = rig.sent();
    sent.iter().map(|line| line["method"].clone()).collect()
}

#[test]
fn the_mode_is_set_before_the_prompt() {
    let mut rig = rig_in_mode(r#""result":{}"#);
    rig.send("feedback", json!({ "start": "Hello" }));
    rig.wait_for("done");
    assert_eq!(methods(&rig), [
        "initialize",
        "session/new",
        "session/set_mode",
        "session/prompt"
    ]);
    let sent = rig.sent();
    // Ours, not the adapter's to read.
    assert!(sent[1]["params"]["_meta"].get("mode").is_none());
    assert_eq!(
        sent[2]["params"],
        json!({ "sessionId": "s1", "modeId": "default" })
    );
}

#[test]
fn an_agent_that_refuses_the_mode_gets_no_prompt() {
    let mut rig = rig_in_mode(r#""error":{"code":-32602,"message":"no such mode"}"#);
    rig.send("feedback", json!({ "start": "Hello" }));
    let run = rig.wait_for("failed");
    assert_eq!(run["error"], "no such mode");
    assert_eq!(methods(&rig), [
        "initialize",
        "session/new",
        "session/set_mode"
    ]);
}
