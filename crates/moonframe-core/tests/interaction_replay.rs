//! Exercise the worker boundary as an external host.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{
        ActionPermission, ActionScope, CaptureError, CaptureGrant, InteractionPreview,
        InteractionReplay, SHELL, SemanticAction, Workspace,
    },
    std::{fs, thread},
};

fn worker(job: InteractionReplay) -> Result<InteractionPreview, CaptureError> {
    job.run()
}

#[test]
fn recapture_after_drop_cannot_adopt_an_earlier_preview() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { n = 0 } end,
            update = function(state) state.n += 1 end,
            view = function()
                return ui.button {
                    "Next", msg = "next", semantic = { action = "advance", id = "one" },
                }
            end,
        }"#,
    )
    .unwrap();
    let ws = Workspace::open(dir.path(), false);
    let grant = CaptureGrant {
        owner: SHELL,
        inputs: &[],
    };
    let scope = ActionScope {
        namespace: None,
        permission: ActionPermission::Operate,
    };
    let revision = ws.component_revision(SHELL, grant).unwrap();
    let capture = ws.capture_component(SHELL, &revision, grant).unwrap();
    let target = SemanticAction {
        action: "advance".into(),
        id: "one".into(),
    };
    let job = capture
        .prepare_interaction_replay(&ws, grant, scope, &revision, &[target])
        .unwrap();
    let preview = thread::spawn(move || worker(job)).join().unwrap().unwrap();
    assert!(preview.complete());
    preview.check_current(&capture, &ws, grant, scope).unwrap();
    drop(capture);
    let replacement = ws.capture_component(SHELL, &revision, grant).unwrap();
    assert_eq!(
        preview.check_current(&replacement, &ws, grant, scope),
        Err(CaptureError::Stale)
    );
}
