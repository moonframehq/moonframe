//! Generic workspace target discovery, Luau `ui.width_decision` site matching,
//! and strict allowlisted privacy redaction for `picked_layout` explanations.

use {
    super::current_pick,
    moonframe_core::{
        ActionPermission, ActionScope, CaptureGrant, CausalExplanation, Data, LayoutHit, Node,
        SHELL, SemanticAction, Workspace,
    },
    moonframe_providers::{
        to_json,
        window_agent::{
            AgentClient,
            proposal::{layout::LayoutGrant, threshold::ThresholdMode},
            review::{
                LayoutReviewAdapter, ReviewController, ReviewCopy, ReviewSummary,
                ThresholdReviewAdapter,
            },
        },
    },
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeSet, HashMap},
        fs,
        path::PathBuf,
        sync::{Mutex, OnceLock},
    },
};

pub(super) type SourceMap = HashMap<PathBuf, String>;

const MAX_INTERNED: usize = 256;
pub(super) const RELAY_NARROW_THRESHOLD: u32 = 280;
pub(super) const EXPLORER_OPTIONS: &[u32] = &[200, 220, 232];
pub(super) const READ_SCOPE: ActionScope<'static> = ActionScope {
    permission: ActionPermission::Read,
    namespace: None,
};

pub(super) struct ActiveLayoutReview {
    pub(super) review_token: u64,
    pub(super) proposal_id: String,
    pub(super) revision: String,
    pub(super) owner: &'static str,
    pub(super) grant: CaptureGrant<'static>,
    pub(super) component_path: PathBuf,
    pub(super) controller: ReviewController<LayoutReviewAdapter>,
    pub(super) client: AgentClient,
    pub(super) summary: Option<ReviewSummary>,
    pub(super) confirmation: Option<Value>,
    pub(super) undo_backup: Option<(LayoutGrant, PathBuf, String)>,
}

pub(super) struct ActiveThresholdReview {
    pub(super) review_token: u64,
    pub(super) proposal_id: String,
    pub(super) revision: String,
    pub(super) owner: &'static str,
    pub(super) grant: CaptureGrant<'static>,
    pub(super) module_path: PathBuf,
    pub(super) controller: ReviewController<ThresholdReviewAdapter>,
    pub(super) summary: Option<ReviewSummary>,
    pub(super) confirmation: Option<Value>,
    pub(super) state: &'static str,
    pub(super) written: bool,
    pub(super) loaded_revision: Option<String>,
    pub(super) undo_backup: Option<(ThresholdMode, PathBuf, String)>,
}

pub(super) enum ActiveReview {
    Layout(Box<ActiveLayoutReview>),
    Threshold(Box<ActiveThresholdReview>),
    Weight(Box<super::review::inspector::Pending>),
}

pub(super) struct ArchivedReceipt {
    pub(super) proposal_id: String,
    pub(super) revision: String,
    pub(super) state: &'static str,
}

#[cfg(unix)]
struct SocketCleanup(PathBuf);

#[cfg(unix)]
impl Drop for SocketCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) struct HostState {
    pub(super) goal: Option<String>,
    pub(super) reviewer_attached: bool,
    pub(super) proposal_count: u64,
    next_review_token: u64,
    pub(super) active: Option<ActiveReview>,
    pub(super) archived: Vec<ArchivedReceipt>,
    pub(super) layout_inverse: Option<(LayoutGrant, PathBuf, String)>,
    pub(super) threshold_inverse: Option<(ThresholdMode, PathBuf, String)>,
    pub(super) properties: Option<super::review::inspector::properties::History>,
    pub(super) weight: Option<super::review::inspector::Offer>,
    pub(super) last_weight: Option<Value>,
    #[cfg(unix)]
    socket_guard: Option<SocketCleanup>,
}

impl HostState {
    pub(super) fn new(goal: Option<String>, reviewer_attached: bool) -> Self {
        Self {
            goal,
            reviewer_attached,
            proposal_count: 0,
            next_review_token: 0,
            active: None,
            archived: Vec::new(),
            layout_inverse: None,
            threshold_inverse: None,
            properties: None,
            weight: None,
            last_weight: None,
            #[cfg(unix)]
            socket_guard: None,
        }
    }

    pub(super) fn alloc_review_token(&mut self) -> u64 {
        self.next_review_token = self.next_review_token.wrapping_add(1);
        self.next_review_token
    }

    #[cfg(unix)]
    pub(super) fn set_socket_cleanup(&mut self, path: PathBuf) {
        self.socket_guard = Some(SocketCleanup(path));
    }

    pub(super) fn archive_active(&mut self, state: &'static str) {
        let Some(active) = self.active.take() else {
            return;
        };
        let (proposal_id, revision) = match active {
            ActiveReview::Weight(mut r) => {
                r.archive(state);
                if !r.is_visual() {
                    self.last_weight = Some(r.receipt());
                }
                return;
            },
            ActiveReview::Layout(mut r) => {
                r.controller.reject();
                if let Some(inv) = r.undo_backup.take() {
                    self.layout_inverse = Some(inv);
                }
                (r.proposal_id, r.revision)
            },
            ActiveReview::Threshold(mut r) => {
                r.controller.reject();
                if let Some(inv) = r.undo_backup.take() {
                    self.threshold_inverse = Some(inv);
                }
                (r.proposal_id, r.revision)
            },
        };
        self.archived.push(ArchivedReceipt {
            proposal_id,
            revision,
            state,
        });
    }
}

#[derive(Clone, Debug)]
pub(super) struct LayoutRule {
    pub(super) feature: String,
    pub(super) width: Option<u32>,
    pub(super) minimum: u32,
    pub(super) shown: bool,
    pub(super) input: String,
    pub(super) comparison: Option<String>,
}

pub(super) enum Discovery {
    Waiting,
    PrivateLayout {
        owner: String,
        grant: CaptureGrant<'static>,
        revision: String,
        rule: LayoutRule,
        hit: LayoutHit,
        loaded_components: Vec<String>,
        offer: Option<(u32, String, Option<String>)>,
    },
    PublicAction {
        owner: String,
        grant: CaptureGrant<'static>,
        revision: String,
        target: SemanticAction,
        snapshot: Value,
        layout: Option<LayoutRule>,
        has_apply_offer: bool,
    },
}

fn intern(value: &str) -> Result<&'static str, String> {
    static POOL: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let mut guard = POOL
        .get_or_init(|| Mutex::new(BTreeSet::new()))
        .lock()
        .map_err(|_| "unavailable".to_owned())?;
    if let Some(&existing) = guard.get(value) {
        return Ok(existing);
    }
    if guard.len() >= MAX_INTERNED {
        return Err("limit".to_owned());
    }
    let leaked: &'static str = Box::leak(value.to_owned().into_boxed_str());
    guard.insert(leaked);
    Ok(leaked)
}

fn intern_inputs(keys: &[String]) -> Result<&'static [&'static str], String> {
    static SLICES: OnceLock<Mutex<Vec<&'static [&'static str]>>> = OnceLock::new();
    let interned = keys
        .iter()
        .map(|k| intern(k))
        .collect::<Result<Vec<_>, _>>()?;
    let mut guard = SLICES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map_err(|_| "unavailable".to_owned())?;
    if let Some(&existing) = guard.iter().find(|slice| **slice == interned.as_slice()) {
        return Ok(existing);
    }
    if guard.len() >= MAX_INTERNED {
        return Err("limit".to_owned());
    }
    let leaked: &'static [&'static str] = Box::leak(interned.into_boxed_slice());
    guard.push(leaked);
    Ok(leaked)
}

pub(super) fn grant_for(ws: &Workspace, owner: &str) -> Result<CaptureGrant<'static>, String> {
    let owner_static = intern(owner)?;
    let ctx = ws.view_context(owner).ok_or_else(|| "missing".to_owned())?;
    let mut keys: Vec<String> = ctx
        .reads
        .unwrap_or_default()
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| !matches!(k.as_str(), "dark" | "modifiers" | "window" | "zoom"))
        .collect();
    keys.sort();
    keys.dedup();
    Ok(CaptureGrant {
        owner: owner_static,
        inputs: intern_inputs(&keys)?,
    })
}

pub(super) fn find_node<'a>(
    node: &'a Node,
    pred: &mut impl FnMut(&'a Node) -> bool,
) -> Option<&'a Node> {
    if pred(node) {
        return Some(node);
    }
    match node {
        Node::Stack(s) => s.children.iter().find_map(|c| find_node(c, pred)),
        Node::Panel(p) => p.children.iter().find_map(|c| find_node(c, pred)),
        Node::Split(s) => s
            .panes
            .iter()
            .flat_map(|p| p.children.iter())
            .find_map(|c| find_node(c, pred)),
        Node::List(l) => l.rows.iter().find_map(|r| find_node(r, pred)),
        Node::Overlay(o) => find_node(&o.content, pred),
        Node::Popover(p) => p
            .anchor
            .iter()
            .find_map(|a| find_node(a, pred))
            .or_else(|| find_node(&p.content, pred)),
        _ => None,
    }
}

pub(super) fn mounted_owners(ws: &Workspace) -> Vec<String> {
    fn walk(
        ws: &Workspace,
        owner: &str,
        node: &Node,
        seen: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) {
        let child_owner = match node {
            Node::Mount(name) => Some(name.clone()),
            Node::Instance(inst) => Some(inst.key(owner)),
            _ => None,
        };
        if let Some(key) = child_owner {
            if seen.insert(key.clone()) {
                out.push(key.clone());
                if let Some(view) = ws.slot(&key).and_then(|s| s.view()) {
                    walk(ws, &key, view, seen, out);
                }
            }
            return;
        }
        let _ = find_node(node, &mut |n| {
            if !std::ptr::eq(n, node) && matches!(n, Node::Mount(_) | Node::Instance(_)) {
                walk(ws, owner, n, seen, out);
            }
            false
        });
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    if let Some(view) = ws.shell().view() {
        walk(ws, SHELL, view, &mut seen, &mut out);
    }
    for name in ws.mod_names() {
        if seen.insert(name.to_owned()) {
            out.push(name.to_owned());
        }
    }
    if seen.insert(SHELL.to_owned()) {
        out.push(SHELL.to_owned());
    }
    out
}

pub(super) fn parse_layout_rule(data: &Data) -> Option<LayoutRule> {
    Some(LayoutRule {
        feature: data.get("feature").and_then(Data::as_str)?.to_owned(),
        input: data.get("input").and_then(Data::as_str)?.to_owned(),
        shown: data.get("shown").and_then(Data::as_bool)?,
        minimum: data
            .get("minimum")
            .and_then(Data::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.round() as u32)?,
        width: data
            .get("width")
            .and_then(Data::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.round() as u32),
        comparison: data
            .get("comparison")
            .and_then(Data::as_str)
            .map(str::to_owned),
    })
}

pub(super) fn extract_width_constant(source: &str, feature: &str, minimum: u32) -> Option<String> {
    let pos = source.find(&format!("feature = \"{feature}\""))?;
    let tail = &source[pos..source.len().min(pos + 512)];
    let cstart = tail.find("constant = \"")? + "constant = \"".len();
    let rest = &tail[cstart..];
    let constant = &rest[..rest.find('"')?];
    let decl = format!("local {constant} = {minimum}");
    (source.lines().filter(|line| *line == decl).count() == 1).then(|| constant.to_owned())
}

/// Collect candidate component and mounted-owner source paths purely from
/// in-memory workspace metadata (zero filesystem I/O on the window thread).
pub(super) fn candidate_source_paths(ws: &Workspace) -> Vec<PathBuf> {
    let mut paths = BTreeSet::new();
    for owner in mounted_owners(ws) {
        if let Some(slot) = ws.slot(&owner) {
            if let Some(src) = slot.source() {
                paths.insert(src.to_path_buf());
            }
            if let Ok(loaded) = slot.loaded_components() {
                for name in loaded {
                    if let Some(comp) = ws.components().iter().find(|c| c.name == name) {
                        paths.insert(comp.path.clone());
                    }
                }
            }
        }
    }
    paths.into_iter().collect()
}

/// Read candidate source files strictly off the UI thread.
pub(super) fn read_sources_off_thread(paths: &[PathBuf]) -> SourceMap {
    let mut out = SourceMap::with_capacity(paths.len());
    for path in paths {
        if let Ok(src) = fs::read_to_string(path) {
            out.insert(path.clone(), src);
        }
    }
    out
}

fn find_component_site(
    ws: &Workspace,
    owner: &str,
    feature: &str,
    minimum: u32,
    sources: &SourceMap,
) -> Option<(String, PathBuf, String, String)> {
    for name in ws.slot(owner)?.loaded_components().ok()? {
        let Some(comp) = ws.components().iter().find(|c| c.name == name) else {
            continue;
        };
        let Some(source) = sources.get(&comp.path) else {
            continue;
        };
        if let Some(constant) = extract_width_constant(source, feature, minimum) {
            return Some((name, comp.path.clone(), source.clone(), constant));
        }
    }
    None
}

pub(super) fn layout_copy(feature: &str) -> ReviewCopy {
    if feature == "time_inline" {
        ReviewCopy::new(
            "inline time",
            "Checked sidebars",
            "Time inline",
            "Time below the name",
        )
    } else {
        ReviewCopy::new(
            feature.replace('_', " "),
            "Checked views",
            "Shown",
            "Hidden",
        )
    }
}

pub(super) fn threshold_copy(feature: &str) -> ReviewCopy {
    if feature == "file_size" {
        ReviewCopy::new(
            "file sizes",
            "Checked widths",
            "Size visible",
            "Size hidden",
        )
    } else {
        ReviewCopy::new(
            feature.replace('_', " "),
            "Checked widths",
            "Shown",
            "Hidden",
        )
    }
}

pub(super) fn layout_offer_for(
    ws: &Workspace,
    owner: &str,
    rule: &LayoutRule,
    sources: &SourceMap,
) -> Option<(LayoutGrant, PathBuf, String, u32, String)> {
    let width = rule.width?;
    let (component, path, source, constant) =
        find_component_site(ws, owner, &rule.feature, rule.minimum, sources)?;
    if rule.shown && rule.minimum == 0 && width < RELAY_NARROW_THRESHOLD {
        let intent = if rule.feature == "time_inline" {
            format!("Move time below the name under {RELAY_NARROW_THRESHOLD} points")
        } else {
            format!(
                "Switch {} layout under {RELAY_NARROW_THRESHOLD} points",
                rule.feature.replace('_', " ")
            )
        };
        let mut grant = LayoutGrant::new(
            &component,
            &source,
            &rule.feature,
            &constant,
            0,
            RELAY_NARROW_THRESHOLD,
            &intent,
        )
        .ok()?;
        if rule.feature == "time_inline" {
            grant = grant
                .with_request("Keep the time visible in a narrow sidebar")
                .ok()?;
        }
        return Some((grant, path, component, RELAY_NARROW_THRESHOLD, intent));
    }
    if !rule.shown && width < rule.minimum {
        let next = EXPLORER_OPTIONS
            .iter()
            .copied()
            .filter(|m| *m <= width)
            .max()?;
        let intent = format!("Show {} from {next} points", rule.feature.replace('_', " "));
        let grant = LayoutGrant::new(
            &component,
            &source,
            &rule.feature,
            &constant,
            rule.minimum,
            next,
            &intent,
        )
        .ok()?;
        return Some((grant, path, component, next, intent));
    }
    None
}

pub(super) fn threshold_choices(feature: &str, width: u32) -> Vec<(String, u32, String)> {
    let label = if feature == "file_size" {
        "file sizes".to_owned()
    } else {
        feature.replace('_', " ")
    };
    EXPLORER_OPTIONS
        .iter()
        .copied()
        .filter(|m| *m <= width)
        .enumerate()
        .map(|(idx, m)| {
            (
                format!("c{}", idx + 1),
                m,
                format!("Show {label} from {m} points"),
            )
        })
        .collect()
}

/// Strictly allowlisted v2 causal explanation for `picked_layout` scope:
/// zero owner keys, component names, file paths, row IDs, or private text.
pub(super) fn redact_private_causal(
    explanation: &CausalExplanation,
    rule: &LayoutRule,
    loaded_components: &[String],
    owner: &str,
) -> Value {
    let raw = to_json(&explanation.data());
    let mut layout = Map::from_iter([
        ("feature".into(), json!(rule.feature)),
        ("minimum".into(), json!(rule.minimum)),
        ("shown".into(), json!(rule.shown)),
        ("input".into(), json!(rule.input)),
    ]);
    if let Some(w) = rule.width {
        layout.insert("width".into(), json!(w));
    }
    if let Some(cmp) = &rule.comparison {
        layout.insert("comparison".into(), json!(cmp));
    }
    let mut observed = Map::new();
    if let Some(bounds) = raw["observed"]
        .get("allocated_bounds")
        .filter(|v| v.is_object())
    {
        observed.insert("allocated_bounds".into(), bounds.clone());
    }
    if let Some(style) = raw["observed"]
        .get("winning_style")
        .and_then(Value::as_object)
    {
        let mut winners = Map::new();
        for (prop, entry) in style
            .get("winners")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let sel = obj
                .get("selector")
                .and_then(Value::as_str)
                .unwrap_or("<private>");
            let lower = sel.to_ascii_lowercase();
            let safe = if sel.starts_with('.')
                || lower.contains(&owner.to_ascii_lowercase())
                || loaded_components
                    .iter()
                    .any(|c| lower.contains(&c.to_ascii_lowercase()))
                || lower.contains("conversation")
                || lower.contains("sidebar")
            {
                ".<private>"
            } else {
                sel
            };
            winners.insert(
                prop.clone(),
                json!({
                    "property": obj.get("property").cloned().unwrap_or_else(|| json!(prop)),
                    "tier": obj.get("tier").cloned().unwrap_or_else(|| json!("stylesheet")),
                    "selector": safe,
                    "value": obj.get("value").cloned().unwrap_or(Value::Null),
                    "inherited": obj.get("inherited").cloned().unwrap_or(json!(false)),
                }),
            );
        }
        observed.insert(
            "winning_style".into(),
            json!({
                "part": style.get("part").cloned().unwrap_or(Value::Null),
                "classes": [],
                "classes_omitted": true,
                "states": style.get("states").cloned().unwrap_or_else(|| json!({})),
                "winners": winners,
            }),
        );
    }
    if let Some(cause) = raw["observed"].get("cause").and_then(Value::as_object) {
        let ancestry: Vec<Value> = cause
            .get("ancestry")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_object())
            .map(|s| {
                json!({
                    "kind": s.get("kind").cloned().unwrap_or(Value::Null),
                    "cause_kind": s.get("cause_kind").cloned().unwrap_or(Value::Null),
                    "cause": s.get("cause").cloned().unwrap_or(Value::Null),
                    "succeeded": s.get("succeeded").cloned().unwrap_or(json!(true)),
                })
            })
            .collect();
        observed.insert(
            "cause".into(),
            json!({
                "revision": cause.get("revision").cloned().unwrap_or(Value::Null),
                "current": cause.get("current").cloned().unwrap_or(json!(true)),
                "draw_cause_kind": cause.get("draw_cause_kind").cloned().unwrap_or(Value::Null),
                "draw_cause": cause.get("draw_cause").cloned().unwrap_or(Value::Null),
                "history_recorded": cause.get("history_recorded").cloned().unwrap_or(json!(false)),
                "ancestry": ancestry,
            }),
        );
    }
    json!({
        "version": 2,
        "observed": observed,
        "declared": { "layout": layout },
        "unknown": raw.get("unknown").cloned().unwrap_or_else(|| json!(["presentation"])),
    })
}

fn build_public_action(
    ws: &Workspace,
    state: &HostState,
    owner: &str,
    target: SemanticAction,
    row: &Node,
    sources: &SourceMap,
) -> Option<Discovery> {
    let grant = grant_for(ws, owner).ok()?;
    let revision = ws.component_revision(owner, grant).ok()?;
    let snap = ws.query_action(owner, READ_SCOPE, &target).ok()?;
    let layout = row.public_layout().as_ref().and_then(parse_layout_rule);
    let has_threshold_undo = state.threshold_inverse.is_some()
        || matches!(
            &state.active,
            Some(ActiveReview::Threshold(r)) if r.undo_backup.is_some()
        );
    let has_apply_offer = state.reviewer_attached
        && !has_threshold_undo
        && layout.as_ref().is_some_and(|rule| {
            !rule.shown
                && rule
                    .width
                    .is_some_and(|w| !threshold_choices(&rule.feature, w).is_empty())
                && ws
                    .slot(owner)
                    .and_then(|s| s.source())
                    .and_then(|src| sources.get(src))
                    .and_then(|src| extract_width_constant(src, &rule.feature, rule.minimum))
                    .is_some()
        });
    Some(Discovery::PublicAction {
        owner: owner.to_owned(),
        grant,
        revision,
        target,
        snapshot: to_json(&snap.data()),
        layout,
        has_apply_offer,
    })
}

pub(super) fn discover(ws: &Workspace, state: &HostState, sources: &SourceMap) -> Discovery {
    let pick = current_pick();
    let mut owners = mounted_owners(ws);
    if let Some(p) = &pick
        && let Some(pos) = owners.iter().position(|o| o == &p.owner)
    {
        let chosen = owners.remove(pos);
        owners.insert(0, chosen);
    }

    if let Some(p) = &pick
        && let Some((_, target)) = &p.action
        && let Some(view) = ws.slot(&p.owner).and_then(|s| s.view())
        && let Some(row) = find_node(view, &mut |n| n.semantic_action() == Some(target))
        && let Some(found) = build_public_action(ws, state, &p.owner, target.clone(), row, sources)
    {
        return found;
    }

    for owner in &owners {
        let Some(view) = ws.slot(owner).and_then(|s| s.view()) else {
            continue;
        };
        let Some(row) = find_node(view, &mut |n| {
            n.has_public_layout() && n.semantic_action().is_none()
        }) else {
            continue;
        };
        let Some(rule) = row.public_layout().as_ref().and_then(parse_layout_rule) else {
            continue;
        };
        if rule.width.is_none() {
            return Discovery::Waiting;
        }
        let (Ok(grant), Some(hit)) = (grant_for(ws, owner), LayoutHit::record(ws, owner, row))
        else {
            continue;
        };
        let Ok(revision) = ws.component_revision(owner, grant) else {
            continue;
        };
        let loaded_components = ws
            .slot(owner)
            .and_then(|s| s.loaded_components().ok())
            .unwrap_or_default();
        let has_layout_undo = state.layout_inverse.is_some()
            || matches!(
                &state.active,
                Some(ActiveReview::Layout(r)) if r.undo_backup.is_some()
            );
        let offer = if !state.reviewer_attached || has_layout_undo {
            None
        } else {
            layout_offer_for(ws, owner, &rule, sources).map(|(_, _, _, next, intent)| {
                let req = (rule.feature == "time_inline")
                    .then(|| "Keep the time visible in a narrow sidebar".to_owned());
                (next, intent, req)
            })
        };
        return Discovery::PrivateLayout {
            owner: owner.clone(),
            grant,
            revision,
            rule,
            hit,
            loaded_components,
            offer,
        };
    }

    for want_selected in [true, false] {
        for owner in &owners {
            let Some(view) = ws.slot(owner).and_then(|s| s.view()) else {
                continue;
            };
            let Some(row) = find_node(view, &mut |n| {
                n.semantic_action().is_some_and(|a| !a.id.is_empty())
                    && (!want_selected || matches!(n, Node::Stack(s) if s.selected))
            }) else {
                continue;
            };
            if let Some(target) = row.semantic_action().cloned()
                && let Some(found) = build_public_action(ws, state, owner, target, row, sources)
            {
                return found;
            }
        }
    }
    Discovery::Waiting
}
