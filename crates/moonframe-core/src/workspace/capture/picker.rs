//! A host-only, single-use handoff from Inspect Element. The inspecting
//! mod gets its ordinary answer and has no access to the saved draw.
use crate::{
    ActionError, ActionPermission, ActionScope, CaptureError, CaptureGrant, ComponentCapture, Node,
    Scroll, SemanticAction, Workspace,
};

impl Node {
    /// Stop forwarding an ancestor's action at an independent control or
    /// owner boundary. The renderer may start a new pick at this node using
    /// its own semantic action. Only presentation inherits by default.
    pub fn blocks_inherited_pick(&self) -> bool {
        let extras = match self {
            Self::Stack(stack) => {
                return stack.extras.semantic.is_some()
                    || stack.clickable()
                    || stack.pointer.is_some()
                    || stack.extras.context.is_some()
                    || stack.drag
                    || !stack.keys.is_empty()
                    || stack.outside.is_some()
                    || stack.frame.scroll != Scroll::No;
            },
            Self::Text(text) => &text.extras,
            Self::Badge(badge) => &badge.extras,
            Self::Icon(icon) => &icon.extras,
            Self::Image(image) => &image.extras,
            Self::Panel(panel) => return panel.frame.scroll != Scroll::No,
            Self::Divider
            | Self::Spacer
            | Self::Hatch(_)
            | Self::Progress(_)
            | Self::Paths(_)
            | Self::Cells(_)
            | Self::Line(_) => {
                return false;
            },
            _ => return true,
        };
        extras.copy.is_some() || extras.context.is_some()
    }
}

/// A trusted embedder arms the next pick for one exact owner. The receiver
/// runs on the UI thread. Store the result there for later use. Do not
/// replay, do I/O or call back into the window inside the receiver.
pub struct CapturePicker {
    owner: String,
    include_action: bool,
    inputs: Vec<String>,
    active: Option<Box<dyn Fn() -> bool>>,
    receive: Box<dyn FnOnce(Result<ComponentCapture, CaptureError>)>,
}

impl CapturePicker {
    pub fn new(
        grant: CaptureGrant<'_>,
        receive: impl FnOnce(Result<ComponentCapture, CaptureError>) + 'static,
    ) -> Self {
        Self {
            active: None,
            include_action: false,
            owner: grant.owner.into(),
            inputs: grant.inputs.iter().map(|key| (*key).into()).collect(),
            receive: Box::new(receive),
        }
    }

    fn is_active(&self) -> bool {
        self.active.as_ref().is_none_or(|active| active())
    }

    /// Bind a hit on a public control to its original draw. By default a
    /// pick captures only the current owner, which may have redrawn since
    /// the pointer hit was recorded, for example in another window.
    #[must_use]
    pub fn with_action(mut self) -> Self {
        self.include_action = true;
        self
    }

    /// Recheck a revocable grant before recording a revision or resolving the picked
    /// owner. An expired grant is discarded without collecting or delivering.
    #[must_use]
    pub fn while_active(mut self, active: impl Fn() -> bool + 'static) -> Self {
        self.active = Some(Box::new(active));
        self
    }
}

impl Workspace {
    /// Replace any outstanding grant. Only a host can install a picker.
    pub fn arm_capture(&mut self, picker: CapturePicker) {
        self.capture_picker = Some(picker);
    }

    /// Stamp a renderer's hit record while building the inspected owner.
    /// Only the armed owner needs a token. Defer catalog and input validation
    /// until the pick, when we have the exact target and can reject stale hits.
    pub fn capture_pick_revision(&self, owner: &str) -> Option<String> {
        let picker = self.capture_picker.as_ref()?;
        if !picker.include_action || picker.owner != owner || !picker.is_active() {
            return None;
        }
        Some(self.slot(owner)?.action_revision(owner))
    }

    /// A renderer supplies the picked owner. Resolve it only when armed.
    /// A miss, cancellation or wrong owner consumes the grant too.
    pub fn finish_capture_pick(&mut self, picked: impl FnOnce(&Self) -> Option<String>) {
        self.finish_capture_pick_with_action(|ws| picked(ws).map(|owner| (owner, None)));
    }

    /// Supply the hit owner's key and, for a public control, its original
    /// draw token and target. Never infer an action from selection or text.
    /// A rejected target consumes the pick without an owner-only fallback.
    pub fn finish_capture_pick_with_action(
        &mut self,
        picked: impl FnOnce(&Self) -> Option<(String, Option<(String, SemanticAction)>)>,
    ) {
        let Some(picker) = self.capture_picker.take() else {
            return;
        };
        if !picker.is_active() {
            return;
        }
        let inputs = picker.inputs.iter().map(String::as_str).collect::<Vec<_>>();
        let grant = CaptureGrant {
            owner: &picker.owner,
            inputs: &inputs,
        };
        let result = picked(self)
            .ok_or(CaptureError::Missing)
            .and_then(|(owner, action)| {
                let current = self.component_revision(&owner, grant)?;
                let Some((recorded, target)) = action.filter(|_| picker.include_action) else {
                    return self.capture_component(&owner, &current, grant);
                };
                if current != recorded {
                    return Err(CaptureError::Stale);
                }
                self.validate_picked_action(&owner, &target)?;
                let mut capture = self.capture_component(&owner, &recorded, grant)?;
                capture.picked_action = Some(target);
                Ok(capture)
            });
        (picker.receive)(result);
    }

    fn validate_picked_action(
        &self,
        owner: &str,
        target: &SemanticAction,
    ) -> Result<(), CaptureError> {
        // The exact capture grant has already passed. This internal query
        // checks identity only and gives no client permission to read it.
        let scope = ActionScope {
            namespace: None,
            permission: ActionPermission::Read,
        };
        let snapshot = self
            .query_action(owner, scope, target)
            .map_err(|error| match error {
                ActionError::Missing => CaptureError::Missing,
                ActionError::Stale => CaptureError::Stale,
                ActionError::Truncated => CaptureError::Limit,
                ActionError::Unauthorized => CaptureError::Denied,
                ActionError::Ambiguous | ActionError::Unsupported | ActionError::Disabled => {
                    CaptureError::Unsupported
                },
            })?;
        // A disabled declared row deliberately carries no message. Only
        // that validated declaration can stand in for a local click.
        if snapshot.item.supported
            || (snapshot.item.disabled
                && matches!(
                    self.semantic_node(owner, target),
                    Ok(Node::Stack(stack)) if stack.extras.declaration.as_ref().is_some_and(|rule| !rule.enabled)
                ))
        {
            Ok(())
        } else {
            Err(CaptureError::Unsupported)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            CaptureError, CaptureGrant, CapturePicker, ComponentCapture, Data, Node, SHELL,
            SemanticAction, Workspace,
        },
        std::{cell::Cell, fs, path::Path, rc::Rc},
    };

    #[test]
    fn cancellation_and_denial_consume_the_grant_without_falling_back_to_shell() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            "return mod {view=function() return ui.text 'ok' end}",
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        for (pick, error) in [
            (None, CaptureError::Missing),
            (Some("other"), CaptureError::Denied),
        ] {
            let seen = Rc::new(Cell::new(None));
            let result = seen.clone();
            ws.arm_capture(CapturePicker::new(
                CaptureGrant {
                    owner: "shell",
                    inputs: &[],
                },
                move |r| result.set(r.err()),
            ));
            ws.finish_capture_pick(|_| pick.map(String::from));
            assert_eq!(seen.get(), Some(error));
            ws.finish_capture_pick(|_| panic!("grant reused"));
        }
    }

    const PALETTE: &str = "shell/command-palette#demo";
    const GRANT: CaptureGrant<'static> = CaptureGrant {
        owner: PALETTE,
        inputs: &[],
    };

    fn palette() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let components = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
        fs::create_dir(root.join("components")).unwrap();
        for name in ["command-palette", "kbd", "key-hints", "segmented"] {
            let file = format!("{name}.luau");
            fs::copy(components.join(&file), root.join("components").join(&file)).unwrap();
        }
        fs::copy(
            components.join("demos/command-palette.luau"),
            root.join("main.luau"),
        )
        .unwrap();
        let ws = Workspace::open(root, false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        (dir, ws)
    }

    fn target(id: &str) -> SemanticAction {
        SemanticAction {
            action: "demo.choose".into(),
            id: id.into(),
        }
    }

    type Receipt = Rc<Cell<Option<Result<ComponentCapture, CaptureError>>>>;

    fn arm(ws: &mut Workspace, grant: CaptureGrant<'_>) -> Receipt {
        let result = Rc::new(Cell::new(None));
        let seen = result.clone();
        ws.arm_capture(CapturePicker::new(grant, move |r| seen.set(Some(r))).with_action());
        result
    }

    #[test]
    fn picks_the_exact_disabled_or_enabled_palette_command_without_dispatch() {
        let (_dir, mut ws) = palette();
        let draws = ws.views_run();
        assert_eq!(ws.capture_pick_revision(PALETTE), None);
        ws.finish_capture_pick_with_action(|_| panic!("resolved while unarmed"));
        for id in ["reload", "theme"] {
            let result = arm(&mut ws, GRANT);
            assert_eq!(ws.capture_pick_revision(SHELL), None);
            let rev = ws.capture_pick_revision(PALETTE).unwrap();
            assert_eq!(rev, ws.component_revision(PALETTE, GRANT).unwrap());
            let direct = ws.capture_component(PALETTE, &rev, GRANT).unwrap();
            assert_eq!(direct.picked_action(), None);
            ws.finish_capture_pick_with_action(|_| {
                Some((PALETTE.into(), Some((rev.clone(), target(id)))))
            });
            let capture = result.take().unwrap().unwrap();
            assert_eq!(capture.owner(), PALETTE);
            assert_eq!(capture.revision(), rev);
            assert_eq!(capture.picked_action(), Some(&target(id)));
            assert_eq!(capture.summary(), direct.summary());
            assert!(capture.replay().unwrap().matches);
            assert_eq!(ws.capture_pick_revision(PALETTE), None);
        }
        assert_eq!(ws.views_run(), draws);
    }

    #[test]
    fn private_and_owner_only_hits_never_infer_a_public_command() {
        let (_dir, mut ws) = palette();
        let result = arm(&mut ws, GRANT);
        ws.finish_capture_pick(|_| Some(PALETTE.into()));
        assert_eq!(result.take().unwrap().unwrap().picked_action(), None);
        let result = arm(&mut ws, GRANT);
        ws.finish_capture_pick_with_action(|_| Some((PALETTE.into(), None)));
        assert_eq!(result.take().unwrap().unwrap().picked_action(), None);
        let result = arm(&mut ws, GRANT);
        let rev = ws.capture_pick_revision(PALETTE).unwrap();
        ws.finish_capture_pick_with_action(|_| Some((PALETTE.into(), Some((rev, target("push"))))));
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Missing));
        ws.finish_capture_pick(|_| panic!("private hit kept grant"));
    }

    #[test]
    fn changed_draw_wrong_instance_and_expired_picker_fail_closed() {
        let (_dir, mut ws) = palette();
        let result = arm(&mut ws, GRANT);
        let rev = ws.capture_pick_revision(PALETTE).unwrap();
        ws.send(
            PALETTE,
            PALETTE,
            Data::map([
                ("msg", Data::from("query")),
                ("value", Data::from("reload")),
            ]),
        );
        assert_ne!(ws.capture_pick_revision(PALETTE).as_ref(), Some(&rev));
        ws.finish_capture_pick_with_action(|_| {
            Some((PALETTE.into(), Some((rev, target("reload")))))
        });
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Stale));

        let (_other, mut second) = palette();
        let result = arm(&mut second, GRANT);
        let foreign = second.capture_pick_revision(PALETTE).unwrap();
        second.finish_capture_pick_with_action(|_| {
            Some((SHELL.into(), Some((foreign.clone(), target("reload")))))
        });
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Denied));
        let result = arm(&mut ws, GRANT);
        ws.finish_capture_pick_with_action(|_| {
            Some((PALETTE.into(), Some((foreign, target("reload")))))
        });
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Stale));

        let active = Rc::new(Cell::new(true));
        let flag = active.clone();
        ws.arm_capture(
            CapturePicker::new(GRANT, |_| panic!("delivered revoked pick"))
                .with_action()
                .while_active(move || flag.get()),
        );
        assert!(ws.capture_pick_revision(PALETTE).is_some());
        active.set(false);
        assert_eq!(ws.capture_pick_revision(PALETTE), None);
        ws.finish_capture_pick_with_action(|_| panic!("resolved revoked pick"));
        active.set(true);
        assert_eq!(ws.capture_pick_revision(PALETTE), None);
    }

    #[test]
    fn remount_and_unapproved_component_input_cannot_reuse_the_hit() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("components")).unwrap();
        fs::write(
            dir.path().join("components/menu.luau"),
            r#"return component {
            init=function() return {} end,
            update=function(state) return state end,
            build=function(_, _, app)
                return ui.action("demo.choose", "item", ui.button {(app and app.title) or "Private"})
            end,
        }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"local menu = use "menu"
            return mod {view=function(_, app)
                if app.hidden then return ui.text "hidden" end
                return menu {id="same"}
            end}"#,
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let owner = "shell/menu#same";
        let grant = CaptureGrant {
            owner,
            inputs: &["title"],
        };
        let result = arm(&mut ws, grant);
        let original = ws.capture_pick_revision(owner).unwrap();
        ws.set_host("hidden", Data::Bool(true));
        assert_eq!(ws.capture_pick_revision(owner), None);
        ws.set_host("hidden", Data::Bool(false));
        let current = ws.capture_pick_revision(owner).unwrap();
        assert_ne!(current, original);
        ws.finish_capture_pick_with_action(|_| {
            Some((owner.into(), Some((original, target("item")))))
        });
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Stale));
        let result = arm(&mut ws, CaptureGrant { owner, inputs: &[] });
        ws.finish_capture_pick_with_action(|_| {
            Some((owner.into(), Some((current.clone(), target("item")))))
        });
        assert_eq!(result.take().unwrap().err(), Some(CaptureError::Denied));
        let result = arm(&mut ws, grant);
        ws.finish_capture_pick_with_action(|_| {
            Some((owner.into(), Some((current, target("item")))))
        });
        assert_eq!(
            result.take().unwrap().unwrap().picked_action(),
            Some(&target("item"))
        );
    }

    #[test]
    fn rejects_duplicate_remote_and_clipboard_controls_even_when_disabled() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod { view=function()
            local function key(id) return { action="demo.choose", id=id } end
            return ui.column {
                ui.button { "a", msg="a", disabled=true, semantic=key("dup") },
                ui.button { "b", msg="b", semantic=key("dup") },
                ui.button { "c", copy="private", disabled=true, semantic=key("copy") },
                ui.button { "d", to="other", msg="d", disabled=true, semantic=key("remote") },
                ui.button { "e", to="other", msg="e", semantic=key("send") },
            }
        end }"#,
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        for id in ["dup", "copy", "remote", "send"] {
            let result = arm(&mut ws, CaptureGrant {
                owner: SHELL,
                inputs: &[],
            });
            let rev = ws.capture_pick_revision(SHELL).unwrap();
            ws.finish_capture_pick_with_action(|_| Some((SHELL.into(), Some((rev, target(id))))));
            assert_eq!(
                result.take().unwrap().err(),
                Some(CaptureError::Unsupported)
            );
        }
    }

    #[test]
    fn only_decorations_inherit_an_ancestor_hit() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("mods/page")).unwrap();
        fs::write(
            dir.path().join("mods/page/main.luau"),
            "return mod {view=function() return ui.text 'page' end}",
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod { view=function()
            return ui.action("demo.choose", "parent", ui.row {
                ui.column { ui.text "title", ui.icon "arrow-up", ui.badge "a", ui.row {} },
                ui.column {
                    ui.row {msg="private"}, ui.column {copy="private"}, ui.row {pointer="press"},
                    ui.button {"button"}, ui.item {"item"}, ui.input {change="query"},
                    ui.mount "page", ui.mount {"page", id="one"},
                    ui.overlay {open=true, content=ui.text "private"},
                    ui.popover {open=true, content=ui.text "private", ui.text "anchor"},
                    ui.action("demo.choose","nested",ui.row {}),
                },
            })
        end }"#,
        )
        .unwrap();
        let ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let root = ws.slot(SHELL).unwrap().view().unwrap();
        assert!(root.blocks_inherited_pick());
        let Node::Stack(row) = root else {
            panic!()
        };
        let [Node::Stack(decoration), Node::Stack(controls)] = row.children.as_slice() else {
            panic!()
        };
        assert!(!row.children[0].blocks_inherited_pick());
        for node in &decoration.children {
            assert!(!node.blocks_inherited_pick(), "{node:?}");
        }
        for node in &controls.children {
            assert!(node.blocks_inherited_pick(), "{node:?}");
        }
    }
}
