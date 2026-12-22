//! Revision-bound causal introspection queries on [`Workspace`].

use {
    super::{
        CausalExplanation, CauseProvenance, CauseStep, LayoutHit, LayoutObservation,
        ProviderDependency,
        causal::{MAX_ANCESTRY_STEPS, reconcile_unknowns, view_cause_kind},
        layout_constraints::fuse_layout_constraints,
        style_provenance::resolve_style_provenance,
    },
    crate::{
        ActionError, ActionScope, CaptureError, CaptureGrant, Data, Node, SemanticAction, Slot,
        ViewCause, ViewWork, Workspace,
    },
    std::collections::BTreeMap,
};

const MAX_NAME_BYTES: usize = 256;

fn known_key(name: &str) -> bool {
    matches!(
        name,
        "appearance"
            | "capabilities"
            | "dark"
            | "files"
            | "kinds"
            | "looks"
            | "modifiers"
            | "mods"
            | "regions"
            | "window"
            | "zoom"
    )
}

fn safe_cause_text(cause: &ViewCause, include_private: bool) -> String {
    if let ViewCause::App { key, revision } = cause
        && (key.len() > MAX_NAME_BYTES || !(include_private || known_key(key)))
    {
        return format!("app key changed (revision {revision})");
    }
    cause.to_string()
}

fn build_cause_provenance(
    slot: &Slot,
    owner: &str,
    revision: &str,
    base: &Data,
    include_private: bool,
) -> CauseProvenance {
    let draw_cause = slot.view_cause();
    let draw_cause_kind = draw_cause.map(view_cause_kind);
    let draw_cause_text = draw_cause.map(|cause| safe_cause_text(cause, include_private));
    let (app_key, app_revision) = match draw_cause {
        Some(ViewCause::App { key, revision }) => {
            let safe_key = if key.len() <= MAX_NAME_BYTES && (include_private || known_key(key)) {
                Some(key.clone())
            } else {
                None
            };
            (safe_key, Some(*revision))
        },
        _ => (None, None),
    };

    let samples: Vec<_> = slot.view_history().collect();
    let history_recorded = !samples.is_empty();
    let start = samples.len().saturating_sub(MAX_ANCESTRY_STEPS);
    let ancestry = samples[start..]
        .iter()
        .map(|sample| match &sample.work {
            ViewWork::Update => CauseStep {
                kind: "update",
                cause_kind: None,
                cause: None,
                provider_request: None,
                provider_generation: None,
                succeeded: sample.succeeded,
            },
            ViewWork::Draw(cause) => CauseStep {
                kind: "draw",
                cause_kind: Some(view_cause_kind(cause)),
                cause: Some(safe_cause_text(cause, include_private)),
                provider_request: sample.source_revision.map(|r| r.request),
                provider_generation: sample.source_revision.map(|r| r.generation),
                succeeded: sample.succeeded,
            },
        })
        .collect();

    let mut provider_inputs = Vec::new();
    if let Some(Data::List(reads)) = base.get("observed").and_then(|o| o.get("reads")) {
        for key in reads.iter().filter_map(Data::as_str) {
            if let Some(input) = slot.drawn_input(key) {
                provider_inputs.push(ProviderDependency {
                    key: key.to_owned(),
                    request: input.revision.request,
                    generation: input.revision.generation,
                });
            }
        }
    }

    let current_flagged_unknown = matches!(
        base.get("unknown"),
        Some(Data::List(items)) if items.iter().any(|v| v.as_str() == Some("current_availability"))
    );
    let current = slot.error().is_none() && slot.broken().is_empty() && !current_flagged_unknown;

    let redraw_summary = slot.redraw_summary(include_private);

    CauseProvenance {
        owner: owner.to_owned(),
        revision: revision.to_owned(),
        current,
        draw_cause_kind,
        draw_cause: draw_cause_text,
        app_key,
        app_revision,
        history_recorded,
        ancestry,
        provider_inputs,
        redraw_summary,
    }
}

fn merge_private_and_granted(private_base: Data, granted_base: Data) -> Data {
    let Data::Map(mut out) = private_base else {
        return granted_base;
    };
    if let Some(Data::Map(granted_declared)) = granted_base.get("declared") {
        let declared = out
            .entry("declared".to_owned())
            .or_insert_with(|| Data::Map(BTreeMap::new()));
        if let Data::Map(target_declared) = declared {
            for (key, value) in granted_declared {
                if matches!(key.as_str(), "availability_input" | "layout" | "action") {
                    target_declared.insert(key.clone(), value.clone());
                }
            }
        }
    }
    if let Some(Data::List(granted_unknown)) = granted_base.get("unknown")
        && !granted_unknown
            .iter()
            .any(|v| v.as_str() == Some("availability_inputs"))
        && let Some(Data::List(target_unknown)) = out.get_mut("unknown")
    {
        target_unknown.retain(|v| v.as_str() != Some("availability_inputs"));
        if !target_unknown
            .iter()
            .any(|v| v.as_str() == Some("other_availability_inputs"))
        {
            target_unknown.push(Data::from("other_availability_inputs"));
        }
    }
    Data::Map(out)
}

fn synthetic_node_base(
    slot: &Slot,
    node: &Node,
    style: &crate::StyleProvenance,
    include_private: bool,
) -> Data {
    let mut declared = vec![
        (
            "classes",
            Data::List(
                style
                    .classes
                    .iter()
                    .map(|c| Data::from(c.as_str()))
                    .collect(),
            ),
        ),
        ("classes_omitted", Data::Bool(style.classes_omitted)),
    ];
    if let Some(layout) = node.public_layout() {
        declared.push(("layout", layout));
    }
    let source_line = node.style_look().and_then(|l| l.line);
    let mut unknown = vec![
        Data::from("winning_style"),
        Data::from("allocated_bounds"),
        Data::from("presentation"),
    ];
    if source_line.is_none() {
        unknown.push(Data::from("source_line"));
    }
    let observed = Data::map([
        (
            "source_line",
            source_line.map_or(Data::Nil, |line| Data::Integer(line.into())),
        ),
        (
            "owner_has_error",
            Data::Bool(slot.error().is_some() || !slot.broken().is_empty()),
        ),
        (
            "draw_cause",
            slot.view_cause().map_or(Data::Nil, |c| {
                Data::from(safe_cause_text(c, include_private))
            }),
        ),
    ]);
    Data::map([
        ("version", Data::Integer(1)),
        ("observed", observed),
        ("declared", Data::map(declared)),
        ("unknown", Data::List(unknown)),
    ])
}

impl Workspace {
    /// Revision-bound causal explanation for a unique semantic control,
    /// combining `explain_action`/`explain_row` with on-demand winning style
    /// provenance, draw/update cause ancestry, and optional renderer-observed
    /// layout allocation & visibility (`layout`).
    ///
    /// Returns [`ActionError::Stale`] if `revision` no longer matches `owner`'s
    /// current draw. Zero per-frame cost when not called.
    #[allow(clippy::too_many_arguments)]
    pub fn explain_causal(
        &self,
        owner: &str,
        scope: ActionScope<'_>,
        target: &SemanticAction,
        revision: &str,
        permitted_input: Option<&str>,
        include_private: bool,
        layout: Option<&LayoutObservation>,
    ) -> Result<CausalExplanation, ActionError> {
        let snapshot = self.query_action(owner, scope, target)?;
        if snapshot.revision != revision {
            return Err(ActionError::Stale);
        }
        let base = if include_private {
            let private_base = self
                .explain_row(owner, target, true)
                .map_err(|_| ActionError::Unsupported)?;
            if let Some(input) = permitted_input {
                let granted = self.explain_action(owner, scope, target, revision, Some(input))?;
                merge_private_and_granted(private_base, granted)
            } else {
                private_base
            }
        } else {
            self.explain_action(owner, scope, target, revision, permitted_input)?
        };
        let slot = self.slot(owner).ok_or(ActionError::Missing)?;
        let (node, ancestors) = self
            .semantic_node_with_ancestors(owner, target)
            .ok_or(ActionError::Missing)?;
        let style = resolve_style_provenance(
            node,
            &ancestors,
            self.stylesheet(),
            slot.rules(),
            layout.and_then(|obs| obs.focused),
            include_private,
        );
        let layout = layout.map(|obs| {
            let mut merged = obs.clone();
            merged.constraints = fuse_layout_constraints(
                Some(obs),
                node,
                &ancestors,
                self.stylesheet(),
                slot.rules(),
            );
            merged
        });
        let cause = build_cause_provenance(slot, owner, revision, &base, include_private);
        let unknown = reconcile_unknowns(&base, layout.as_ref(), &style, &cause);
        Ok(CausalExplanation {
            owner: owner.to_owned(),
            revision: revision.to_owned(),
            include_private,
            layout,
            style,
            cause,
            base,
            unknown,
        })
    }

    /// Revision-bound causal explanation for a private layout hit (such as a
    /// Relay row without a public semantic action), bound to the exact checked
    /// draw via [`LayoutHit::resolve_with_ancestors`].
    pub fn explain_causal_hit(
        &self,
        hit: &LayoutHit,
        grant: CaptureGrant<'_>,
        include_private: bool,
        layout: Option<&LayoutObservation>,
    ) -> Result<CausalExplanation, CaptureError> {
        let (revision, node, ancestors) = hit.resolve_with_ancestors(self, grant)?;
        let owner = hit.owner();
        let slot = self.slot(owner).ok_or(CaptureError::Missing)?;
        let style = resolve_style_provenance(
            node,
            &ancestors,
            self.stylesheet(),
            slot.rules(),
            layout.and_then(|obs| obs.focused),
            include_private,
        );
        let layout = layout.map(|obs| {
            let mut merged = obs.clone();
            merged.constraints = fuse_layout_constraints(
                Some(obs),
                node,
                &ancestors,
                self.stylesheet(),
                slot.rules(),
            );
            merged
        });
        let base = synthetic_node_base(slot, node, &style, include_private);
        let cause = build_cause_provenance(slot, owner, revision, &base, include_private);
        let unknown = reconcile_unknowns(&base, layout.as_ref(), &style, &cause);
        Ok(CausalExplanation {
            owner: owner.to_owned(),
            revision: revision.to_owned(),
            include_private,
            layout,
            style,
            cause,
            base,
            unknown,
        })
    }

    /// Revision-bound causal explanation for an already-resolved `&Node` and
    /// its same-owner `ancestors` (outermost first) in `owner`'s current draw.
    pub fn explain_causal_node(
        &self,
        owner: &str,
        revision: &str,
        node: &Node,
        ancestors: &[&Node],
        include_private: bool,
        layout: Option<&LayoutObservation>,
    ) -> Result<CausalExplanation, ActionError> {
        let slot = self.slot(owner).ok_or(ActionError::Missing)?;
        if slot.action_revision(owner) != revision {
            return Err(ActionError::Stale);
        }
        let style = resolve_style_provenance(
            node,
            ancestors,
            self.stylesheet(),
            slot.rules(),
            layout.and_then(|obs| obs.focused),
            include_private,
        );
        let layout = layout.map(|obs| {
            let mut merged = obs.clone();
            merged.constraints = fuse_layout_constraints(
                Some(obs),
                node,
                ancestors,
                self.stylesheet(),
                slot.rules(),
            );
            merged
        });
        let base = synthetic_node_base(slot, node, &style, include_private);
        let cause = build_cause_provenance(slot, owner, revision, &base, include_private);
        let unknown = reconcile_unknowns(&base, layout.as_ref(), &style, &cause);
        Ok(CausalExplanation {
            owner: owner.to_owned(),
            revision: revision.to_owned(),
            include_private,
            layout,
            style,
            cause,
            base,
            unknown,
        })
    }
}
