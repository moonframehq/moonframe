//! Revision-bound causal introspection for a picked node or semantic action.
//!
//! Combines three on-demand layers without adding per-frame cost when
//! inspection is off:
//! 1. Renderer-observed layout allocation, clip rect, occlusion and label
//!    clipping ([`LayoutObservation`]),
//! 2. Cascade style provenance ([`StyleProvenance`]),
//! 3. Draw revision & input/update cause ancestry ([`CauseProvenance`]).
//!
//! Genuinely unobserved facts (such as physical display `"presentation"`,
//! `"allocated_bounds"` without a renderer observation, or `"update_ancestry"`
//! when `trace_view` is off) stay explicitly in `unknown`.

use {
    crate::{Data, LayoutConstraints, StyleProvenance, ViewCause},
    std::{collections::BTreeMap, fmt::Write as _},
};

/// Floating-point tolerance (logical points/pixels) when comparing allocated
/// bounds against visible clipped bounds.
const CLIP_EPS: f32 = 0.01;

/// Maximum number of recent history steps retained in a causal ancestry chain.
pub(crate) const MAX_ANCESTRY_STEPS: usize = 16;

/// Renderer-observed layout allocation and visibility for one picked element
/// in one specific draw.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutObservation {
    /// Renderer that supplied this observation (`"gpui"` or `"rune"`).
    pub renderer: &'static str,
    /// Actual allocated layout bounds `[x, y, width, height]` in logical points/pixels.
    pub bounds: [f32; 4],
    /// Actual visible (clipped) rect `[x, y, width, height]` after ancestor clips.
    pub visible: [f32; 4],
    /// Enclosing clip rect `[x, y, width, height]` when observed.
    pub clip_rect: Option<[f32; 4]>,
    /// Whether any part of `bounds` is clipped away in this draw.
    pub clipped: bool,
    /// Clipped edges (`"left"`, `"top"`, `"right"`, `"bottom"`).
    pub clipped_edges: Vec<&'static str>,
    /// Whether a later-painted non-descendant element occludes this node
    /// (or the picked point when one is supplied).
    pub occluded: bool,
    /// Description of the occluding element when observed (redacted in public mode).
    pub occluded_by: Option<String>,
    /// Whether a descendant text/label inside this element is clipped in this draw.
    pub label_clipped: Option<bool>,
    /// Effective opacity when exposed by the renderer.
    pub opacity: Option<f32>,
    /// Whether the element is playing an exit transition when exposed.
    pub exiting: Option<bool>,
    /// Whether the element has keyboard focus when exposed.
    pub focused: Option<bool>,
    /// Picked pointer coordinates `[x, y]` when picked by pointer.
    pub pick_point: Option<[f32; 2]>,
    /// On-demand parent/sibling/element constraint math explaining allocated size.
    pub constraints: Option<LayoutConstraints>,
}

impl LayoutObservation {
    /// Build an observation from allocated `bounds` and clipped `visible` rects.
    pub fn from_rects(renderer: &'static str, bounds: [f32; 4], visible: [f32; 4]) -> Self {
        let (clipped, clipped_edges) = detect_clip(bounds, visible);
        Self {
            renderer,
            bounds,
            visible,
            clip_rect: Some(visible),
            clipped,
            clipped_edges,
            occluded: false,
            occluded_by: None,
            label_clipped: None,
            opacity: None,
            exiting: None,
            focused: None,
            pick_point: None,
            constraints: None,
        }
    }

    /// Fraction of allocated area that remains unclipped, in `0.0..=1.0`.
    pub fn visible_fraction(&self) -> f32 {
        let allocated = self.bounds[2].max(0.0) * self.bounds[3].max(0.0);
        if allocated <= CLIP_EPS {
            return 0.0;
        }
        let shown = self.visible[2].max(0.0) * self.visible[3].max(0.0);
        (shown / allocated).clamp(0.0, 1.0)
    }

    /// Structured data payload for causal inspection reports.
    pub fn data(&self, include_private: bool) -> Data {
        let rect = |r: [f32; 4]| {
            Data::map([
                ("x", rounded(r[0])),
                ("y", rounded(r[1])),
                ("width", rounded(r[2])),
                ("height", rounded(r[3])),
            ])
        };
        let mut fields = vec![
            ("renderer", Data::from(self.renderer)),
            ("bounds", rect(self.bounds)),
            ("visible", rect(self.visible)),
            ("clipped", Data::Bool(self.clipped)),
            (
                "clipped_edges",
                Data::List(
                    self.clipped_edges
                        .iter()
                        .map(|edge| Data::from(*edge))
                        .collect(),
                ),
            ),
            ("visible_fraction", rounded(self.visible_fraction())),
            ("occluded", Data::Bool(self.occluded)),
        ];
        if let Some(clip) = self.clip_rect {
            fields.push(("clip_rect", rect(clip)));
        }
        if let Some(by) = &self.occluded_by {
            let label = if include_private {
                by.as_str()
            } else {
                "<private>"
            };
            fields.push(("occluded_by", Data::from(label)));
        }
        if let Some(label_clipped) = self.label_clipped {
            fields.push(("label_clipped", Data::Bool(label_clipped)));
        }
        if let Some(opacity) = self.opacity {
            fields.push(("opacity", rounded(opacity)));
        }
        if let Some(exiting) = self.exiting {
            fields.push(("exiting", Data::Bool(exiting)));
        }
        if let Some(focused) = self.focused {
            fields.push(("focused", Data::Bool(focused)));
        }
        if let Some([x, y]) = self.pick_point {
            fields.push((
                "pick_point",
                Data::map([("x", rounded(x)), ("y", rounded(y))]),
            ));
        }
        if let Some(constraints) = &self.constraints
            && !constraints.is_empty()
        {
            fields.push(("constraints", constraints.data()));
        }
        Data::map(fields)
    }

    /// Concise human-readable summary line for a pick report.
    pub fn summary(&self, include_private: bool) -> String {
        let [x, y, w, h] = self.bounds;
        let [vx, vy, vw, vh] = self.visible;
        let mut out = format!(
            "layout ({}): allocated {x:.0},{y:.0} {w:.0}×{h:.0} px, visible {vx:.0},{vy:.0} {vw:.0}×{vh:.0} px",
            self.renderer
        );
        if self.clipped {
            if self.clipped_edges.is_empty() {
                out.push_str(" (clipped)");
            } else {
                let _ = write!(out, " (clipped: {})", self.clipped_edges.join(", "));
            }
        } else {
            out.push_str(" (unclipped)");
        }
        if self.occluded {
            match (&self.occluded_by, include_private) {
                (Some(by), true) => {
                    let _ = write!(out, ", occluded by {by}");
                },
                _ => out.push_str(", occluded"),
            }
        }
        if self.label_clipped == Some(true) {
            out.push_str(", label clipped");
        }
        if let Some(opacity) = self.opacity
            && opacity < 1.0 - CLIP_EPS
        {
            let _ = write!(out, ", opacity {opacity:.2}");
        }
        if self.exiting == Some(true) {
            out.push_str(", exiting");
        }
        out
    }
}

/// Detect whether `visible` clips `bounds` and which edges are affected.
pub fn detect_clip(bounds: [f32; 4], visible: [f32; 4]) -> (bool, Vec<&'static str>) {
    let [bx, by, bw, bh] = bounds;
    let [vx, vy, vw, vh] = visible;
    if bw <= CLIP_EPS || bh <= CLIP_EPS {
        return (false, Vec::new());
    }
    if vw <= CLIP_EPS || vh <= CLIP_EPS {
        return (true, vec!["left", "top", "right", "bottom"]);
    }
    let mut edges = Vec::with_capacity(4);
    if vx > bx + CLIP_EPS {
        edges.push("left");
    }
    if vy > by + CLIP_EPS {
        edges.push("top");
    }
    if vx + vw < bx + bw - CLIP_EPS {
        edges.push("right");
    }
    if vy + vh < by + bh - CLIP_EPS {
        edges.push("bottom");
    }
    (!edges.is_empty(), edges)
}

/// Check whether two `[x, y, w, h]` rects have positive overlap area.
pub fn rects_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    x1 - x0 > CLIP_EPS && y1 - y0 > CLIP_EPS
}

/// Check whether point `(x, y)` lies inside rect `[rx, ry, rw, rh]`.
pub fn rect_contains_point(rect: [f32; 4], point: [f32; 2]) -> bool {
    rect[2] > CLIP_EPS
        && rect[3] > CLIP_EPS
        && point[0] >= rect[0]
        && point[0] < rect[0] + rect[2]
        && point[1] >= rect[1]
        && point[1] < rect[1] + rect[3]
}

/// One step in the owner's recent update/draw ancestry leading to this revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CauseStep {
    pub kind: &'static str,
    pub cause_kind: Option<&'static str>,
    pub cause: Option<String>,
    pub provider_request: Option<u64>,
    pub provider_generation: Option<u64>,
    pub succeeded: bool,
}

impl CauseStep {
    pub fn data(&self) -> Data {
        let mut fields = vec![
            ("kind", Data::from(self.kind)),
            ("succeeded", Data::Bool(self.succeeded)),
        ];
        if let Some(cause_kind) = self.cause_kind {
            fields.push(("cause_kind", Data::from(cause_kind)));
        }
        if let Some(cause) = &self.cause {
            fields.push(("cause", Data::from(cause.as_str())));
        }
        if let Some(request) = self.provider_request {
            fields.push((
                "provider_request",
                Data::Integer(i64::try_from(request).unwrap_or(i64::MAX)),
            ));
        }
        if let Some(generation) = self.provider_generation {
            fields.push((
                "provider_generation",
                Data::Integer(i64::try_from(generation).unwrap_or(i64::MAX)),
            ));
        }
        Data::map(fields)
    }
}

/// A direct versioned provider dependency observed at the last full draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderDependency {
    pub key: String,
    pub request: u64,
    pub generation: u64,
}

impl ProviderDependency {
    pub fn data(&self) -> Data {
        Data::map([
            ("key", Data::from(self.key.as_str())),
            (
                "request",
                Data::Integer(i64::try_from(self.request).unwrap_or(i64::MAX)),
            ),
            (
                "generation",
                Data::Integer(i64::try_from(self.generation).unwrap_or(i64::MAX)),
            ),
        ])
    }
}

/// Bounded redraw-storm and state-key diff summary collected ONLY while
/// `Workspace::trace_view(owner, true)` is active.
///
/// Never stores or exposes state values. When `include_private == false`,
/// private state key names are omitted (`state_keys_redacted = true`) and only
/// `changed_key_count` / `last_changed_key_count` are reported; private app
/// input keys are folded into `"<private>"`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedrawSummary {
    /// Total `update` invocations recorded while tracing.
    pub updates: u64,
    /// Total full `view` evaluations recorded while tracing.
    pub draws: u64,
    /// Total scoped list row refreshes (`ViewCause::Rows`) recorded while tracing.
    pub row_refreshes: u64,
    /// Number of successful `update` calls that produced no observable top-level state change.
    pub unchanged_updates: u64,
    /// Number of successful `update` calls whose state diff could not be proven unchanged because the scan budget was exceeded.
    pub unknown_state_updates: u64,
    /// Whether any traced state snapshot exceeded the bounded visit budget.
    pub state_diff_incomplete: bool,
    /// Breakdown of draws and row refreshes by [`view_cause_kind`] token.
    pub by_cause: BTreeMap<String, u64>,
    /// Top invalidating `app` input keys with counts (private keys folded to `"<private>"` in public mode).
    pub top_invalidating_inputs: Vec<(String, u64)>,
    /// Most frequently changed top-level state keys `(key, count)` across updates (empty when redacted).
    pub changed_state_keys: Vec<(String, u64)>,
    /// Top-level state key names changed on the most recent update transition (empty when redacted).
    pub last_changed_state_keys: Vec<String>,
    /// Distinct top-level state keys observed changing while tracing.
    pub changed_key_count: usize,
    /// Top-level state keys changed in the most recent update transition.
    pub last_changed_key_count: usize,
    /// Whether state key names were redacted for public callers.
    pub state_keys_redacted: bool,
}

impl RedrawSummary {
    /// Structured data payload for causal inspection reports.
    pub fn data(&self) -> Data {
        let count_i64 = |v: u64| Data::Integer(i64::try_from(v).unwrap_or(i64::MAX));
        let usize_i64 = |v: usize| Data::Integer(i64::try_from(v).unwrap_or(i64::MAX));
        let by_cause: BTreeMap<String, Data> = self
            .by_cause
            .iter()
            .map(|(k, v)| (k.clone(), count_i64(*v)))
            .collect();
        let top_inputs: Vec<Data> = self
            .top_invalidating_inputs
            .iter()
            .map(|(key, count)| {
                Data::map([
                    ("key", Data::from(key.as_str())),
                    ("count", count_i64(*count)),
                ])
            })
            .collect();
        let mut fields = vec![
            ("updates", count_i64(self.updates)),
            ("draws", count_i64(self.draws)),
            ("row_refreshes", count_i64(self.row_refreshes)),
            ("unchanged_updates", count_i64(self.unchanged_updates)),
            (
                "unknown_state_updates",
                count_i64(self.unknown_state_updates),
            ),
            (
                "state_diff_incomplete",
                Data::Bool(self.state_diff_incomplete),
            ),
            ("by_cause", Data::Map(by_cause)),
            ("top_invalidating_inputs", Data::List(top_inputs)),
            ("changed_key_count", usize_i64(self.changed_key_count)),
            (
                "last_changed_key_count",
                usize_i64(self.last_changed_key_count),
            ),
            ("state_keys_redacted", Data::Bool(self.state_keys_redacted)),
        ];
        if !self.state_keys_redacted {
            let changed_keys: Vec<Data> = self
                .changed_state_keys
                .iter()
                .map(|(key, count)| {
                    Data::map([
                        ("key", Data::from(key.as_str())),
                        ("count", count_i64(*count)),
                    ])
                })
                .collect();
            let last_keys: Vec<Data> = self
                .last_changed_state_keys
                .iter()
                .map(|key| Data::from(key.as_str()))
                .collect();
            fields.push(("changed_state_keys", Data::List(changed_keys)));
            fields.push(("last_changed_state_keys", Data::List(last_keys)));
        }
        Data::map(fields)
    }

    /// Concise human-readable summary line for pick reports.
    pub fn summary(&self) -> String {
        let mut out = format!(
            "redraws: {} draw(s), {} update(s)",
            self.draws, self.updates
        );
        if self.unchanged_updates > 0 {
            let _ = write!(out, " ({} unchanged)", self.unchanged_updates);
        }
        if self.row_refreshes > 0 {
            let _ = write!(out, ", {} row refresh(es)", self.row_refreshes);
        }
        if self.changed_key_count > 0 {
            if self.state_keys_redacted {
                let _ = write!(
                    out,
                    ", {} state key(s) changed (redacted)",
                    self.changed_key_count
                );
            } else {
                let names: Vec<&str> = self
                    .changed_state_keys
                    .iter()
                    .take(6)
                    .map(|(k, _)| k.as_str())
                    .collect();
                let _ = write!(
                    out,
                    ", {} state key(s) changed ({})",
                    self.changed_key_count,
                    names.join(", ")
                );
            }
        }
        out
    }
}

/// Originating input and update/draw revision provenance for an owner's draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CauseProvenance {
    pub owner: String,
    pub revision: String,
    pub current: bool,
    pub draw_cause_kind: Option<&'static str>,
    pub draw_cause: Option<String>,
    pub app_key: Option<String>,
    pub app_revision: Option<u64>,
    pub history_recorded: bool,
    pub ancestry: Vec<CauseStep>,
    pub provider_inputs: Vec<ProviderDependency>,
    /// Rolling redraw-storm counters and state-key diff attribution when
    /// `Workspace::trace_view(owner, true)` is active; `None` when tracing is off.
    pub redraw_summary: Option<RedrawSummary>,
}

impl CauseProvenance {
    pub fn data(&self) -> Data {
        let mut fields = vec![
            ("owner", Data::from(self.owner.as_str())),
            ("revision", Data::from(self.revision.as_str())),
            ("current", Data::Bool(self.current)),
            (
                "draw_cause_kind",
                self.draw_cause_kind.map_or(Data::Nil, Data::from),
            ),
            (
                "draw_cause",
                self.draw_cause.as_deref().map_or(Data::Nil, Data::from),
            ),
            ("history_recorded", Data::Bool(self.history_recorded)),
            (
                "ancestry",
                Data::List(self.ancestry.iter().map(CauseStep::data).collect()),
            ),
            (
                "provider_inputs",
                Data::List(
                    self.provider_inputs
                        .iter()
                        .map(ProviderDependency::data)
                        .collect(),
                ),
            ),
        ];
        if let Some(key) = &self.app_key {
            fields.push(("app_key", Data::from(key.as_str())));
        }
        if let Some(rev) = self.app_revision {
            fields.push((
                "app_revision",
                Data::Integer(i64::try_from(rev).unwrap_or(i64::MAX)),
            ));
        }
        if let Some(summary) = &self.redraw_summary {
            fields.push(("redraw_summary", summary.data()));
        }
        Data::map(fields)
    }

    pub fn summary(&self) -> String {
        let mut out = format!("revision {}", self.revision);
        if let Some(cause) = &self.draw_cause {
            let _ = write!(out, " (cause: {cause})");
        }
        if self.history_recorded && !self.ancestry.is_empty() {
            let chain: Vec<&str> = self
                .ancestry
                .iter()
                .map(|step| step.cause_kind.unwrap_or(step.kind))
                .collect();
            let _ = write!(out, ", ancestry: {}", chain.join(" -> "));
        }
        out
    }
}

/// Stable kind token for a [`ViewCause`].
pub fn view_cause_kind(cause: &ViewCause) -> &'static str {
    match cause {
        ViewCause::AllKeys { .. } => "all_keys",
        ViewCause::App { .. } => "app",
        ViewCause::First => "first",
        ViewCause::List => "list",
        ViewCause::Load => "load",
        ViewCause::Props => "props",
        ViewCause::Retry => "retry",
        ViewCause::Rows => "rows",
        ViewCause::Style => "style",
        ViewCause::Update => "update",
        ViewCause::Window => "window",
    }
}

/// Complete revision-bound causal explanation for a picked node or action.
#[derive(Clone, Debug, PartialEq)]
pub struct CausalExplanation {
    pub owner: String,
    pub revision: String,
    pub include_private: bool,
    pub layout: Option<LayoutObservation>,
    pub style: StyleProvenance,
    pub cause: CauseProvenance,
    /// Underlying `explain_action` / `explain_row` payload when available.
    pub base: Data,
    /// Facts that remain genuinely unobserved for this explanation.
    pub unknown: Vec<String>,
}

impl CausalExplanation {
    /// Assemble the merged causal explanation payload (`version = 2`).
    pub fn data(&self) -> Data {
        let mut observed = match self.base.get("observed") {
            Some(Data::Map(map)) => map.clone(),
            _ => BTreeMap::new(),
        };
        observed.insert("winning_style".to_owned(), self.style.data());
        observed.insert("cause".to_owned(), self.cause.data());
        if let Some(layout) = &self.layout {
            observed.insert(
                "allocated_bounds".to_owned(),
                layout.data(self.include_private),
            );
            if let Some(constraints) = &layout.constraints
                && constraints.has_observed_geometry()
            {
                observed.insert("layout_constraints".to_owned(), constraints.data());
            }
        }
        if let Some(summary) = &self.cause.redraw_summary {
            observed.insert("redraw_summary".to_owned(), summary.data());
        }
        let declared = self
            .base
            .get("declared")
            .cloned()
            .unwrap_or_else(|| Data::Map(BTreeMap::new()));
        let unknown = self
            .unknown
            .iter()
            .map(|name| Data::from(name.as_str()))
            .collect();
        Data::map([
            ("version", Data::Integer(2)),
            ("owner", Data::from(self.owner.as_str())),
            ("revision", Data::from(self.revision.as_str())),
            ("observed", Data::Map(observed)),
            ("declared", declared),
            ("unknown", Data::List(unknown)),
        ])
    }

    /// Concise human-readable lines for pick reports.
    pub fn summary_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(layout) = &self.layout {
            lines.push(layout.summary(self.include_private));
            if let Some(constraints) = &layout.constraints
                && let Some(summary) = constraints.summary()
            {
                lines.push(summary);
            }
        }
        if let Some(style) = self.style.summary() {
            lines.push(format!("winning style: {style}"));
        }
        lines.push(self.cause.summary());
        if let Some(redraw) = &self.cause.redraw_summary {
            lines.push(redraw.summary());
        }
        if !self.unknown.is_empty() {
            lines.push(format!("unknown: {}", self.unknown.join(", ")));
        }
        lines
    }
}

/// Reconcile `unknown` strictly honestly against what was actually observed.
pub(crate) fn reconcile_unknowns(
    base: &Data,
    layout: Option<&LayoutObservation>,
    style: &StyleProvenance,
    cause: &CauseProvenance,
) -> Vec<String> {
    let mut unknown = Vec::new();
    let mut push_unique = |name: &str| {
        if !unknown.iter().any(|existing: &String| existing == name) {
            unknown.push(name.to_owned());
        }
    };

    if let Some(Data::List(items)) = base.get("unknown") {
        for item in items {
            if let Some(name) = item.as_str() {
                if name == "winning_style" && (style.part.is_some() || !style.winners.is_empty()) {
                    continue;
                }
                if name == "allocated_bounds" && layout.is_some() {
                    continue;
                }
                push_unique(name);
            }
        }
    }

    if layout.is_none() {
        push_unique("allocated_bounds");
    }
    if layout
        .and_then(|obs| obs.constraints.as_ref())
        .is_none_or(|c| !c.has_observed_geometry())
    {
        push_unique("layout_constraints");
    }
    if style.part.is_none() && style.winners.is_empty() {
        push_unique("winning_style");
    }
    if !style.focus_observed {
        push_unique("focus_state");
    }
    if !style.hover_rules.is_empty() {
        push_unique("hover_state");
    }
    if !cause.history_recorded {
        push_unique("update_ancestry");
    }
    // Physical screen presentation is never observed by the framework.
    push_unique("presentation");

    unknown
}

fn rounded(value: f32) -> Data {
    if !value.is_finite() {
        return Data::Nil;
    }
    let scaled = (f64::from(value) * 100.0).round() / 100.0;
    if scaled.fract() == 0.0 {
        Data::Integer(scaled as i64)
    } else {
        Data::Number(scaled)
    }
}
