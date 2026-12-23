//! Causal introspection wiring for [`WindowAgent`]'s `explain` RPC.
//!
//! Returns Track 3/6's v2 causal explanation payload (`version: 2`,
//! `observed.winning_style`, `observed.cause`, optional `observed.allocated_bounds`,
//! optional `observed.layout_constraints`, optional `observed.redraw_summary`,
//! all v1 `observed`/`declared` fields, and strictly reconciled `unknown`) while
//! always enforcing `include_private = false` for public clients.

use {
    crate::{
        to_json,
        window_agent::{State, WindowAgent},
    },
    moonframe_core::{ActionError, ActionScope, LayoutObservation, SemanticAction, Workspace},
    serde_json::Value,
};

/// A renderer-observed layout bound to one draw revision (and optional target).
pub(super) struct AttachedLayout {
    revision: String,
    target: Option<SemanticAction>,
    observation: LayoutObservation,
}

impl AttachedLayout {
    pub(super) fn matches(&self, revision: &str, target: &SemanticAction) -> bool {
        self.revision == revision && self.target.as_ref().is_none_or(|bound| bound == target)
    }

    pub(super) fn observation(&self) -> &LayoutObservation {
        &self.observation
    }
}

impl WindowAgent {
    /// Authorize redacted v2 causal introspection on `explain` before
    /// installation (includes inspection permission).
    ///
    /// Responses preserve all v1 `observed`, `declared`, and `unknown` fields
    /// under `version: 2` while adding `observed.winning_style`,
    /// `observed.cause`, optional `observed.redraw_summary` (when `trace_view`
    /// is active, with private state/input keys redacted), and (when attached
    /// via [`Self::attach_layout`]) `observed.allocated_bounds` plus
    /// `observed.layout_constraints`.
    #[must_use]
    pub fn with_causal_inspection(mut self) -> Self {
        if matches!(*self.state.borrow(), State::New) {
            let actions = self.actions.get_or_insert_with(Default::default);
            actions.inspect = true;
            actions.causal = true;
        }
        self
    }

    /// Attach a renderer-observed [`LayoutObservation`] bound to `revision`
    /// (and optional `target`). Applied only when `explain` matches that exact
    /// revision and target, and cleared on `release`.
    pub fn attach_layout(
        &mut self,
        revision: impl Into<String>,
        target: Option<SemanticAction>,
        observation: LayoutObservation,
    ) {
        if let Some(actions) = &mut self.actions {
            actions.layout = Some(AttachedLayout {
                revision: revision.into(),
                target,
                observation,
            });
        }
    }
}

/// Build the public (`include_private = false`) v2 causal `explain` response.
pub(super) fn explain_json(
    ws: &Workspace,
    owner: &str,
    scope: ActionScope<'_>,
    target: &SemanticAction,
    revision: &str,
    permitted_input: Option<&str>,
    layout: Option<&LayoutObservation>,
) -> Result<Value, ActionError> {
    let explanation = ws.explain_causal(
        owner,
        scope,
        target,
        revision,
        permitted_input,
        false,
        layout,
    )?;
    Ok(to_json(&explanation.data()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::window_agent::{AgentClient, WindowAgent},
        moonframe_core::{
            ActionPermission, CaptureGrant, Data, LayoutObservation, SHELL, SemanticAction,
            Workspace,
            perf::{ProviderInput, ProviderRevision},
        },
        serde_json::{Value, json},
        std::{fs, sync::Arc},
    };

    const GRANT: CaptureGrant<'static> = CaptureGrant {
        owner: SHELL,
        inputs: &["files", "ready"],
    };

    fn target(id: &str) -> SemanticAction {
        SemanticAction {
            action: "row.pick".into(),
            id: id.into(),
        }
    }

    fn open_app() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("style.luau"),
            r#"return style {
                rules = {
                    [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                    [".secret-class:selected"] = { border_color = "danger" },
                },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"local pick_row = ui.declare_action {
                action = "row.pick",
                id = "row-a",
                effects = { "send" },
                guard_input = "ready",
                available = function(ready)
                    return ready, if ready then "available" else "unavailable"
                end,
            }
            return mod {
                init = function() return { secret = "state-secret", active = true } end,
                update = function(state, msg)
                    if msg == "flip" then state.active = not state.active end
                end,
                view = function(state, app)
                    local ready = app.ready == true
                    return ui.column {
                        pick_row.row(ready, ui.row {
                            class = "tree-row secret-class",
                            selected = state.active,
                            ui.text { state.secret .. tostring(app.files or 0) },
                        }),
                        ui.row {
                            class = "tree-row",
                            selected = false,
                            msg = "other-msg",
                            semantic = { action = "row.pick", id = "row-b" },
                            ui.text "Row B",
                        },
                    }
                end,
            }"#,
        )
        .unwrap();
        let ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    fn ask(ws: &mut Workspace, agent: &mut WindowAgent, client: &AgentClient, req: Value) -> Value {
        let pending = client.submit(req).unwrap();
        agent.drain_live(ws);
        pending.try_recv().unwrap()
    }

    #[test]
    fn causal_explain_rpc_returns_v1_compatible_causal_fields_and_redacts_private_data() {
        let (_dir, mut ws) = open_app();
        assert!(ws.trace_view(SHELL, true));
        ws.set_host_input(
            "files",
            Data::Integer(9),
            Some(ProviderInput::from(ProviderRevision {
                request: 4,
                generation: 2,
            })),
        );
        ws.set_host("secret_host_key", Data::from("secret-host-val"));

        let (agent, client) = WindowAgent::new(GRANT);
        let mut agent = agent
            .with_actions(ActionPermission::Read)
            .with_causal_inspection()
            .with_guard_input(target("row-a"), "ready");
        agent.install(&mut ws, Arc::new(|| {}));
        let rev = ws.capture_pick_revision(SHELL).unwrap();
        ws.finish_capture_pick_with_action(|_| {
            Some((SHELL.into(), Some((rev.clone(), target("row-a")))))
        });

        let desc = ask(&mut ws, &mut agent, &client, json!({"method":"describe"}));
        assert_eq!(desc["version"], 1);
        assert_eq!(desc["inspection_enabled"], true);
        assert_eq!(desc["causal_inspection"], true);

        // 1. Without attached layout: winning_style + cause + availability_input resolved; allocated_bounds stays unknown.
        let req_a = json!({
            "method": "explain",
            "owner": SHELL,
            "action": "row.pick",
            "id": "row-a",
            "revision": rev,
        });
        let reply = ask(&mut ws, &mut agent, &client, req_a.clone());
        assert_eq!(reply["version"], 2, "{reply}");
        assert_eq!(reply["declared"]["availability_input"]["name"], "ready");
        assert_eq!(reply["declared"]["availability_input"]["value"], false);
        assert_eq!(
            reply["observed"]["winning_style"]["winners"]["background"]["selector"],
            ".tree-row:selected"
        );
        assert_eq!(
            reply["observed"]["winning_style"]["winners"]["border_color"]["selector"],
            ".<private>:selected"
        );
        assert_eq!(reply["observed"]["cause"]["draw_cause_kind"], "app");
        assert_eq!(reply["observed"]["cause"]["app_key"], "files");
        assert!(reply["observed"].get("allocated_bounds").is_none());

        let unknown = reply["unknown"].as_array().unwrap();
        assert!(!unknown.contains(&json!("winning_style")));
        assert!(unknown.contains(&json!("allocated_bounds")));
        assert!(unknown.contains(&json!("presentation")));
        assert!(!unknown.contains(&json!("update_ancestry")));

        // Strict privacy redaction on wire reply.
        let wire = reply.to_string();
        for leak in [
            "secret-class",
            "state-secret",
            "secret-msg",
            "secret_host_key",
            "secret-host-val",
        ] {
            assert!(!wire.contains(leak), "leaked {leak} in {wire}");
        }

        // 2. Attach renderer LayoutObservation for row-a on this exact revision.
        let mut obs =
            LayoutObservation::from_rects("rune", [0., 0., 240., 28.], [0., 0., 120., 28.]);
        obs.occluded = true;
        obs.occluded_by = Some("overlay.secret-sheet".into());
        obs.focused = Some(false);
        obs.label_clipped = Some(true);
        agent.attach_layout(rev.clone(), Some(target("row-a")), obs);

        let with_layout = ask(&mut ws, &mut agent, &client, req_a.clone());
        assert_eq!(
            with_layout["observed"]["allocated_bounds"]["renderer"],
            "rune"
        );
        assert_eq!(with_layout["observed"]["allocated_bounds"]["clipped"], true);
        assert_eq!(
            with_layout["observed"]["allocated_bounds"]["label_clipped"],
            true
        );
        assert_eq!(
            with_layout["observed"]["allocated_bounds"]["occluded"],
            true
        );
        assert_eq!(
            with_layout["observed"]["allocated_bounds"]["occluded_by"],
            "<private>"
        );
        assert!(!with_layout.to_string().contains("secret-sheet"));
        let unknown_with_layout = with_layout["unknown"].as_array().unwrap();
        assert!(!unknown_with_layout.contains(&json!("allocated_bounds")));
        assert!(!unknown_with_layout.contains(&json!("focus_state")));
        assert!(unknown_with_layout.contains(&json!("presentation")));

        // 2b. Verify the typed public `client::inspect` parses our live v2 causal reply end-to-end.
        let inspected =
            crate::window_agent::client::inspect(|req| ask(&mut ws, &mut agent, &client, req))
                .expect("client::inspect accepts v2 causal explain");
        let summary = inspected.causal_summary();
        assert_eq!(summary.version, 2);
        assert_eq!(summary.is_clipped(), Some(true));
        assert_eq!(
            summary.allocated_bounds.as_ref().unwrap().focused,
            Some(false)
        );
        assert!(
            summary
                .winning_style
                .as_ref()
                .unwrap()
                .winners
                .iter()
                .any(|w| w.property == "background" && w.selector == ".tree-row:selected")
        );
        assert_eq!(
            summary.cause.as_ref().unwrap().draw_cause_kind.as_deref(),
            Some("app")
        );
        assert!(summary.is_unknown("presentation"));
        assert!(!summary.is_unknown("allocated_bounds"));
        assert!(!summary.is_unknown("winning_style"));

        // 3. Target isolation: row-b must NOT receive row-a's attached layout observation.
        let req_b = json!({
            "method": "explain",
            "owner": SHELL,
            "action": "row.pick",
            "id": "row-b",
            "revision": rev,
        });
        let reply_b = ask(&mut ws, &mut agent, &client, req_b);
        assert!(reply_b["observed"].get("allocated_bounds").is_none());
        assert!(
            reply_b["unknown"]
                .as_array()
                .unwrap()
                .contains(&json!("allocated_bounds"))
        );

        // 4. Revision isolation: after state mutation, old revision is stale and new revision does not reuse old layout.
        ws.send(SHELL, SHELL, Data::from("flip"));
        assert_eq!(
            ask(&mut ws, &mut agent, &client, req_a)["error"]["code"],
            "stale"
        );
        let new_rev = ask(&mut ws, &mut agent, &client, json!({"method":"actions"}))["revision"]
            .as_str()
            .unwrap()
            .to_owned();
        let after = ask(
            &mut ws,
            &mut agent,
            &client,
            json!({
                "method": "explain",
                "owner": SHELL,
                "action": "row.pick",
                "id": "row-a",
                "revision": new_rev,
            }),
        );
        assert!(after["observed"].get("allocated_bounds").is_none());
        assert_eq!(after["observed"]["cause"]["draw_cause_kind"], "update");
    }

    #[test]
    fn causal_explain_rpc_surfaces_layout_constraints_and_redacted_redraw_summary() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                init = function() return { secret_counter = 0, private_flag = true } end,
                update = function(state, msg)
                    if msg == "inc" then state.secret_counter += 1 end
                end,
                view = function(state, app)
                    local _ = app.files
                    local _ = app.secret_input
                    return ui.row {
                        width = 600,
                        padding = "large",
                        gap = "normal",
                        ui.row { width = 100, ui.text "Sidebar" },
                        ui.row {
                            grow = true,
                            max_width = 342,
                            msg = "inc",
                            semantic = { action = "row.pick", id = "clamped" },
                            ui.text { "Count " .. tostring(state.secret_counter) },
                        },
                    }
                end,
            }"#,
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(ws.trace_view(SHELL, true));

        // Trigger state-changing update, unchanged update, public app input, and private app input.
        ws.send(SHELL, SHELL, Data::from("inc"));
        ws.send(SHELL, SHELL, Data::from("noop"));
        ws.set_host("files", Data::Integer(1));
        ws.set_host("secret_input", Data::from("secret-value"));

        let grant = CaptureGrant {
            owner: SHELL,
            inputs: &["files", "secret_input"],
        };
        let (agent, client) = WindowAgent::new(grant);
        let mut agent = agent
            .with_actions(ActionPermission::Read)
            .with_causal_inspection();
        agent.install(&mut ws, Arc::new(|| {}));
        let rev = ws.capture_pick_revision(SHELL).unwrap();
        ws.finish_capture_pick_with_action(|_| {
            Some((SHELL.into(), Some((rev.clone(), target("clamped")))))
        });

        let mut obs =
            LayoutObservation::from_rects("rune", [124., 16., 342., 40.], [124., 16., 342., 40.]);
        obs.focused = Some(false);
        obs.constraints = Some(moonframe_core::LayoutConstraints {
            parent_bounds: Some([0., 0., 600., 80.]),
            parent_direction: Some("row"),
            sibling_count: Some(1),
            sibling_main_sum: Some(100.),
            ..moonframe_core::LayoutConstraints::default()
        });
        agent.attach_layout(rev.clone(), Some(target("clamped")), obs);

        let reply = ask(
            &mut ws,
            &mut agent,
            &client,
            json!({
                "method": "explain",
                "owner": SHELL,
                "action": "row.pick",
                "id": "clamped",
                "revision": rev,
            }),
        );
        assert_eq!(reply["version"], 2, "{reply}");

        let timeline = &reply["observed"]["timeline"];
        assert_eq!(timeline["presentation"], "unknown");
        assert!(timeline["construction"].is_null());
        assert!(
            timeline["steps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|step| { step["stage"] == "draw" && step["current"] == true })
        );

        // Layout constraints math surfaced & removed from unknown.
        let lc = &reply["observed"]["layout_constraints"];
        assert_eq!(lc["parent_direction"], "row");
        assert_eq!(lc["parent_available"]["width"], 568);
        assert_eq!(lc["parent_padding"]["left"], 16);
        assert_eq!(lc["parent_gap"], 8);
        assert_eq!(lc["sibling_count"], 1);
        assert_eq!(lc["sibling_main_sum"], 100);
        assert_eq!(lc["max_width"], 342);
        assert_eq!(lc["flex"], 1);
        assert_eq!(lc["clamped_by"], "max_width");
        let unknown = reply["unknown"].as_array().unwrap();
        assert!(!unknown.contains(&json!("layout_constraints")));

        // Redraw summary surfaced & strictly redacted on public wire!
        let rs = &reply["observed"]["redraw_summary"];
        assert_eq!(rs["updates"], 2);
        assert_eq!(rs["unchanged_updates"], 1);
        assert_eq!(rs["draws"], 4);
        assert_eq!(rs["by_cause"]["update"], 2);
        assert_eq!(rs["by_cause"]["app"], 2);
        assert_eq!(rs["changed_key_count"], 1);
        assert_eq!(rs["state_keys_redacted"], true);
        assert!(rs.get("changed_state_keys").is_none());
        assert!(rs.get("last_changed_state_keys").is_none());
        assert_eq!(reply["observed"]["cause"]["redraw_summary"], *rs);

        let inputs = rs["top_invalidating_inputs"].as_array().unwrap();
        assert!(
            inputs
                .iter()
                .any(|e| e["key"] == "files" && e["count"] == 1)
        );
        assert!(
            inputs
                .iter()
                .any(|e| e["key"] == "<private>" && e["count"] == 1)
        );

        let wire = reply.to_string();
        for leak in [
            "secret_counter",
            "private_flag",
            "secret_input",
            "secret-value",
        ] {
            assert!(!wire.contains(leak), "leaked {leak} in {wire}");
        }

        // Turning off tracing removes redraw_summary immediately.
        assert!(ws.trace_view(SHELL, false));
        let untraced = ask(
            &mut ws,
            &mut agent,
            &client,
            json!({
                "method": "explain",
                "owner": SHELL,
                "action": "row.pick",
                "id": "clamped",
                "revision": rev,
            }),
        );
        assert!(untraced["observed"].get("timeline").is_none());
        assert!(untraced["observed"].get("redraw_summary").is_none());
        assert!(
            untraced["observed"]["cause"]
                .get("redraw_summary")
                .is_none()
        );
    }
}
