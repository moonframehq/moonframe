//! On-demand developer inspection. Never serialize state, messages, labels,
//! props, editor contents or the rest of the tree to explain one control.

use crate::{
    ActionError, ActionScope, Data, Node, SemanticAction, ViewCause, ViewWork, Workspace,
    module::Reads, workspace::render::BUILT,
};

const MAX_NAMES: usize = 32;
const MAX_NAME_BYTES: usize = 256;
const MAX_VISITS: usize = 50_000;

/// Walk only the owner's built controls. Crossing a mount would mix the
/// child's declarations with the parent's reads and history.
struct Search<'a> {
    left: usize,
    found: Option<&'a Node>,
}

impl<'a> Search<'a> {
    fn visit(&mut self, nodes: &'a [Node], target: &SemanticAction) -> Result<(), String> {
        for node in nodes {
            self.left = self
                .left
                .checked_sub(1)
                .ok_or("row search limit exceeded")?;
            if node.semantic_action() == Some(target) && self.found.replace(node).is_some() {
                return Err("ambiguous semantic row".into());
            }
            match node {
                Node::Stack(stack) => self.visit(&stack.children, target)?,
                Node::Panel(panel) => {
                    self.visit(&panel.actions, target)?;
                    self.visit(&panel.children, target)?;
                },
                Node::Split(split) => {
                    for pane in split.panes.iter().filter(|pane| pane.visible) {
                        self.visit(&pane.children, target)?;
                    }
                },
                Node::Popover(popover) => {
                    self.visit(&popover.anchor, target)?;
                    if popover.open {
                        self.visit(std::slice::from_ref(&popover.content), target)?;
                    }
                },
                Node::Overlay(overlay) if overlay.open => {
                    self.visit(std::slice::from_ref(&overlay.content), target)?;
                },
                Node::List(list) => self.visit(&list.rows, target)?,
                Node::Image(image) => self.visit(&image.overlay, target)?,
                _ => {},
            }
        }
        Ok(())
    }
}

fn known_key(name: &str) -> bool {
    BUILT.contains(&name) || name == "files"
}

fn names<'a>(
    values: impl ExactSizeIterator<Item = &'a String>,
    allowed: impl Fn(&str) -> bool,
) -> (Data, bool) {
    let count = values.len();
    let kept: Vec<_> = values
        .take(MAX_NAMES)
        .filter(|value| value.len() <= MAX_NAME_BYTES && allowed(value))
        .map(|value| Data::from(value.as_str()))
        .collect();
    let omitted = kept.len() != count;
    (Data::List(kept), omitted)
}

fn cause_text(cause: &ViewCause, private: bool) -> Data {
    if let ViewCause::App { key, revision } = cause
        && (key.len() > MAX_NAME_BYTES || !(private || known_key(key)))
    {
        return Data::from(format!("app key changed (revision {revision})"));
    }
    Data::from(cause.to_string())
}

impl Workspace {
    /// Resolve only within the owner's built tree. Callers check the grant
    /// and draw revision independently before using this node.
    pub(super) fn semantic_node(
        &self,
        owner: &str,
        target: &SemanticAction,
    ) -> Result<&Node, String> {
        let slot = self.slot(owner).ok_or("missing row owner")?;
        let root = slot.view().ok_or("owner has no drawn view")?;
        let mut search = Search {
            left: MAX_VISITS,
            found: None,
        };
        search.visit(std::slice::from_ref(root), target)?;
        search
            .found
            .ok_or_else(|| "semantic row missing from built view".into())
    }

    /// Finish an inspect-layout request. The renderer supplies the actual
    /// visible hit from its own picker. No report, message or capture grant
    /// crosses this boundary, even for a privileged first-party requester.
    pub fn finish_layout_pick(
        &mut self,
        asker: &str,
        hit: Option<(&str, &(String, SemanticAction))>,
    ) {
        let target = hit.and_then(|(owner, (revision, target))| {
            if owner != asker || owner.starts_with(crate::DEMO) {
                return None;
            }
            let scope = ActionScope {
                permission: crate::ActionPermission::Read,
                namespace: None,
            };
            let current = self.query_action(owner, scope, target).ok()?;
            if current.revision != *revision
                || !current.item.supported
                || !self.semantic_node(owner, target).ok()?.has_public_layout()
            {
                return None;
            }
            Some(Data::map([
                ("action", Data::from(target.action.as_str())),
                ("id", Data::from(target.id.as_str())),
            ]))
        });
        let mut fields = std::collections::BTreeMap::from([
            ("asker".to_owned(), Data::from(asker)),
            ("picking".to_owned(), Data::Bool(false)),
            ("picked".to_owned(), Data::Bool(target.is_some())),
        ]);
        if let Some(target) = target {
            fields.insert("mod".to_owned(), Data::from(asker));
            fields.insert("target".to_owned(), target);
        }
        self.app_topic("inspect", asker, Data::Map(fields));
    }

    /// Explain a unique semantic control in one owner's last built view.
    /// Developer hosts must authorize inspection before calling. With
    /// `include_private`, include the module path and arbitrary class and
    /// read names. Neither mode returns IDs, messages or state. Enable
    /// [Workspace::trace_view] beforehand for the latest work sample.
    /// Line numbers are owner call sites. A stateless helper can supply a
    /// use site or no line at all when its callback runs without the owner.
    /// For disabled declarations, availability_line identifies the callback
    /// definition in the owner's chunk. Only a unique explicit reason_display
    /// links the disabled action to a built text. Presentation stays unknown.
    /// Even private mode omits guard arguments. Use [Workspace::explain_action]
    /// for a revision-bound inspection.
    pub fn explain_row(
        &self,
        owner: &str,
        target: &SemanticAction,
        include_private: bool,
    ) -> Result<Data, String> {
        self.row_report(owner, target, include_private, None)
    }

    /// Explain one current action. The host must authorize inspection and
    /// separately grant the exact input name for this owner and target.
    /// Private width decisions use `layout.<feature>` to distinguish them
    /// from boolean guard names. Never take a grant from the request.
    pub fn explain_action(
        &self,
        owner: &str,
        scope: ActionScope<'_>,
        target: &SemanticAction,
        revision: &str,
        permitted_input: Option<&str>,
    ) -> Result<Data, ActionError> {
        let snapshot = self.query_action(owner, scope, target)?;
        if snapshot.revision != revision {
            return Err(ActionError::Stale);
        }
        self.row_report(
            owner,
            target,
            false,
            permitted_input.map(|name| (name, revision)),
        )
        .map_err(|_| ActionError::Unsupported)
    }

    fn row_report(
        &self,
        owner: &str,
        target: &SemanticAction,
        include_private: bool,
        grant: Option<(&str, &str)>,
    ) -> Result<Data, String> {
        let node = self.semantic_node(owner, target)?;
        let slot = self.slot(owner).ok_or("missing row owner")?;
        let (look, selected, predicate, disabled, declaration) = match node {
            Node::Stack(stack) => (
                &stack.look,
                stack.selected,
                stack.extras.selection,
                // A disabled declared row has no local click in the built tree.
                stack.extras.declaration.is_some() && stack.action.is_none(),
                stack.extras.declaration.as_deref(),
            ),
            Node::Item(item) => (
                &item.look,
                item.selected,
                item.extras.selection,
                false,
                None,
            ),
            Node::Button(button) => (
                &button.look,
                false,
                None,
                button.disabled,
                button.declaration.as_deref(),
            ),
            _ => return Err("semantic row missing from built view".into()),
        };

        let (classes, classes_omitted) = names(look.class.iter(), |name| {
            include_private
                || matches!(
                    name,
                    "selected" | "tree-row" | "tree-selected" | "tree-ignored"
                )
        });
        let (reads, reads_omitted) = match &slot.reads {
            Reads::All => (Data::from("all"), false),
            Reads::Keys(keys) => names(keys.iter(), |name| include_private || known_key(name)),
        };
        let last_event = slot.view_history().last().map(|sample| {
            let (kind, cause) = match &sample.work {
                ViewWork::Update => ("update", Data::Nil),
                ViewWork::Draw(cause) => ("draw", cause_text(cause, include_private)),
            };
            Data::map([
                ("kind", Data::from(kind)),
                ("cause", cause),
                ("succeeded", Data::Bool(sample.succeeded)),
            ])
        });
        let source = slot
            .source()
            .and_then(|path| path.to_str())
            .filter(|path| include_private && path.len() <= 4096);
        // Only a declaration can describe intent. Never deduce a predicate
        // or an effect from the label, message, state or latest draw cause.
        let mut declared = vec![
            ("classes", classes),
            ("classes_omitted", Data::Bool(classes_omitted)),
        ];
        let mut unknown = Vec::new();
        if let Some(predicate) = predicate {
            declared.push((
                "selection",
                Data::map([
                    ("predicate", Data::from(predicate.name())),
                    ("selected", Data::Bool(selected)),
                ]),
            ));
        } else {
            unknown.push(Data::from("selection_predicate"));
        }
        unknown.extend(["winning_style", "allocated_bounds", "presentation"].map(Data::from));
        // A failed attempt or sleeping owner can retain an older tree.
        let window = self
            .window_owner(owner)
            .and_then(|home| self.mod_windows.get(home))
            .copied();
        let current = slot.error().is_none()
            && slot.broken().is_empty()
            && slot
                .invalidation(self.style_generation, self.seen_by(owner).1, window)
                .is_none();
        if current
            && let Some(layout) = node.layout_report(
                grant.map(|(name, _)| name),
                slot.module
                    .as_ref()
                    .and_then(|module| module.capture_source.as_deref()),
            )
        {
            declared.push(("layout", layout));
        }
        let (display_sites, reason_display) = if current && disabled && declaration.is_some() {
            sites::display(node)
        } else {
            (Data::Nil, None)
        };
        if !current {
            unknown.push(Data::from("current_availability"));
        }
        if !current || look.line.is_none() {
            unknown.push(Data::from("source_line"));
        }
        if let Some(action) = declaration {
            if !current || action.line.is_none() {
                unknown.push(Data::from("action_source_line"));
            }
            let input = action
                .guard_input
                .as_deref()
                .zip(grant)
                .filter(|(input, (name, _))| current && input.name == *name);
            if let Some((input, (_, revision))) = input {
                declared.push((
                    "availability_input",
                    Data::map([
                        ("name", Data::from(input.name.as_str())),
                        ("value", Data::Bool(input.value)),
                        ("source", Data::from("guard_argument")),
                        ("revision", Data::from(revision)),
                    ]),
                ));
                unknown.push(Data::from("other_availability_inputs"));
            } else {
                unknown.push(Data::from("availability_inputs"));
            }
            unknown.push(Data::from("effect_outcome"));
            let availability_line = action
                .availability_line
                .filter(|_| current && (disabled || input.is_some()));
            if disabled {
                if availability_line.is_none() {
                    unknown.push(Data::from("availability_line"));
                }
                if let Some(site) = reason_display {
                    declared.push(("reason_display", site));
                } else {
                    unknown.push(Data::from("reason_display"));
                }
            }
            let effects = action
                .effects
                .iter()
                .map(|effect| Data::from(effect.name()))
                .collect();
            declared.push((
                "action",
                Data::map([
                    ("enabled", Data::Bool(action.enabled)),
                    ("reason", Data::from(action.reason.name())),
                    ("effects", Data::List(effects)),
                    (
                        "availability_line",
                        availability_line.map_or(Data::Nil, |line| Data::Integer(line.into())),
                    ),
                    (
                        "source_line",
                        action
                            .line
                            .filter(|_| current)
                            .map_or(Data::Nil, |line| Data::Integer(line.into())),
                    ),
                ]),
            ));
        } else {
            unknown.extend(["availability_reason", "effects"].map(Data::from));
        }
        let observed = Data::map([
            ("selected", Data::Bool(selected)),
            ("disabled", Data::Bool(disabled)),
            (
                "source_line",
                look.line
                    .filter(|_| current)
                    .map_or(Data::Nil, |line| Data::Integer(line.into())),
            ),
            ("display_sites", display_sites),
            ("module_path", source.map_or(Data::Nil, Data::from)),
            (
                "owner_has_error",
                Data::Bool(slot.error().is_some() || !slot.broken().is_empty()),
            ),
            (
                "draw_cause",
                slot.view_cause()
                    .map_or(Data::Nil, |cause| cause_text(cause, include_private)),
            ),
            ("reads", reads),
            ("reads_omitted", Data::Bool(reads_omitted)),
            ("last_event", last_event.unwrap_or_default()),
        ]);
        Ok(Data::map([
            ("version", Data::Integer(1)),
            ("observed", observed),
            ("declared", Data::map(declared)),
            ("unknown", Data::List(unknown)),
        ]))
    }
}

// keep-sorted start
#[cfg(test)]
mod rows;
#[cfg(test)]
mod selection;
mod sites;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{Data, SemanticAction, Workspace},
        std::fs,
    };

    #[test]
    fn explain_mounted_row_without_disclosing_values_or_crossing_mounts() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("mods/page")).unwrap();
        fs::write(
            dir.path().join("mods/page/main.luau"),
            r#"return mod {
            init = function() return { secret = "private-state" } end,
            view = function(state, app)
                local selected = app.private_key ~= nil
                local function row()
                    return ui.row { selected = selected, class = "selected private-class",
                        semantic = { action = "pick", id = "/private/id" },
                        msg = "private-msg", ui.text { state.secret } }
                end
                return ui.column {row(), app.duplicate and row()}
            end,
        }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {view=function()
            return ui.mount {"page", id="one"} end}"#,
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        let target = SemanticAction {
            action: "pick".into(),
            id: "/private/id".into(),
        };
        let owner = "page#one";
        assert!(ws.explain_row("shell", &target, false).is_err());
        let before = ws.explain_row(owner, &target, false).unwrap();
        assert_eq!(
            before.get("observed").unwrap().get("selected"),
            Some(&Data::Bool(false))
        );
        assert_eq!(
            before.get("declared").unwrap().get("classes"),
            Some(&Data::List(vec![Data::from("selected")]))
        );
        assert_eq!(
            before.get("observed").unwrap().get("last_event"),
            Some(&Data::Nil)
        );
        assert!(ws.trace_view(owner, true));
        ws.set_host("private_key", Data::from("private-input"));
        let draws = ws.views_run();
        let safe = ws.explain_row(owner, &target, false).unwrap();
        assert!(!format!("{safe:?}").contains("private"));
        let observed = safe.get("observed").unwrap();
        assert_eq!(observed.get("selected"), Some(&Data::Bool(true)));
        assert_eq!(observed.get("reads_omitted"), Some(&Data::Bool(true)));
        assert_eq!(
            observed.get("last_event").unwrap().get("kind"),
            Some(&Data::from("draw"))
        );
        let local = ws.explain_row(owner, &target, true).unwrap();
        let text = format!("{local:?}");
        assert!(text.contains("private_key") && text.contains("private-class"));
        assert!(text.contains("main.luau"));
        for secret in [
            "private-state",
            "private-msg",
            "private-input",
            "/private/id",
        ] {
            assert!(!text.contains(secret));
        }
        assert_eq!(ws.views_run(), draws);
        ws.set_host("duplicate", Data::Bool(true));
        assert_eq!(
            ws.explain_row(owner, &target, false).unwrap_err(),
            "ambiguous semantic row"
        );
    }

    #[test]
    fn explain_disabled_controls_only_while_built() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod { view = function(_, app)
                if app.hidden then return ui.text "empty" end
                return ui.button { "Save", disabled = true, msg = "save",
                    semantic = { action = "doc.save", id = "draft" } }
            end }"#,
        )
        .unwrap();
        let mut ws = Workspace::open(dir.path(), false);
        let target = SemanticAction {
            action: "doc.save".into(),
            id: "draft".into(),
        };
        let report = ws.explain_row("shell", &target, false).unwrap();
        assert_eq!(
            report.get("observed").unwrap().get("disabled"),
            Some(&Data::Bool(true))
        );
        assert!(report.get("declared").unwrap().get("action").is_none());
        ws.set_host("hidden", Data::Bool(true));
        assert!(ws.explain_row("shell", &target, false).is_err());
    }

    #[test]
    fn explain_name_budget_applies_even_with_private_access() {
        let mut names = vec!["x".repeat(257)];
        names.extend((0..40).map(|n| n.to_string()));
        let (kept, omitted) = crate::workspace::explain::names(names.iter(), |_| true);
        assert!(omitted);
        let Data::List(values) = kept else {
            panic!()
        };
        assert!(values.len() <= 32 && values.iter().all(|s| s.as_str().unwrap().len() <= 256));
    }
}
