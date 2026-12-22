//! Integration tests for Moonframe Rune unified `--agent` causal attachment.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    moonframe_rune::{
        Moonframe,
        moonframe_core::{CaptureGrant, Data, SHELL, SemanticAction, Workspace},
    },
    serde_json::json,
    std::{fs, sync::Arc},
};

#[test]
fn rune_causal_window_agent_exposes_v2_causal_explanation_without_private_leaks() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                [".private-secret:selected"] = { border_color = "danger" },
            },
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { secret = "rune-private-draft", active = true } end,
            update = function(state, msg)
                if msg == "flip" then state.active = not state.active end
            end,
            view = function(state)
                return ui.column {
                    ui.row {
                        class = "tree-row private-secret",
                        selected = state.active,
                        msg = "flip",
                        semantic = { action = "row.pick", id = "row-1" },
                        ui.text { state.secret },
                    },
                }
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.trace_view(SHELL, true));
    ws.send(SHELL, SHELL, Data::from("flip"));
    ws.send(SHELL, SHELL, Data::from("flip"));

    let (mut agent, client) = Moonframe::causal_window_agent(CaptureGrant {
        owner: SHELL,
        inputs: &[],
    });
    agent.install(&mut ws, Arc::new(|| {}));
    let rev = ws.capture_pick_revision(SHELL).unwrap();
    let target = SemanticAction {
        action: "row.pick".into(),
        id: "row-1".into(),
    };
    ws.finish_capture_pick_with_action(|_| Some((SHELL.into(), Some((rev.clone(), target)))));

    let ask =
        |ws: &mut Workspace, agent: &mut moonframe_rune::WindowAgent, req: serde_json::Value| {
            let rx = client.submit(req).unwrap();
            let _ = agent.drain_live(ws);
            rx.try_recv().unwrap()
        };

    let desc = ask(&mut ws, &mut agent, json!({"method": "describe"}));
    assert_eq!(desc["version"], 1);
    assert_eq!(desc["causal_inspection"], true);

    let exp = ask(
        &mut ws,
        &mut agent,
        json!({
            "method": "explain",
            "owner": SHELL,
            "action": "row.pick",
            "id": "row-1",
            "revision": rev,
        }),
    );
    assert_eq!(exp["version"], 2, "{exp}");
    assert_eq!(
        exp["observed"]["winning_style"]["winners"]["background"]["selector"],
        ".tree-row:selected"
    );
    assert_eq!(exp["observed"]["cause"]["draw_cause_kind"], "update");
    let wire = exp.to_string();
    assert!(!wire.contains("rune-private-draft"), "leaked draft: {wire}");
    assert!(!wire.contains("private-secret"), "leaked class: {wire}");
}
