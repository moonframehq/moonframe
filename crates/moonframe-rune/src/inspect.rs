//! Inspect Element, for a mod that asks (`command = "inspect"`): the next
//! click picks what lies under it, and the mod hears on `app/inspect` what
//! was picked. While picking, a layer over the window takes the pointer; it
//! goes before the pick, so the pick finds what is under it.

mod boxes;
mod constraints;

pub(crate) use boxes::InspectBox;

use {
    crate::Ui,
    moonframe_core::{
        ActionError, ActionScope, CaptureError, CaptureGrant, CausalExplanation, DEMO, Data,
        LayoutObservation, detect_clip, rect_contains_point, rects_overlap,
    },
    rune::{ElementInfo, Picked, Tx},
    std::{
        cell::RefCell,
        collections::{BTreeMap, HashMap},
    },
};

pub(crate) const STACK_LABEL: &str = "moonframe.stack-label";

/// What a node records of itself while picking, by its element's key.
#[derive(Clone)]
pub(crate) struct Crumb {
    pub(crate) element: String,
    pub(crate) owner: String,
    pub(crate) line: Option<u32>,
    pub(crate) layout: Option<std::rc::Rc<moonframe_core::LayoutHit>>,
    pub(crate) boundary: bool,
    pub(crate) picked_action: Option<std::rc::Rc<(String, moonframe_core::SemanticAction)>>,
}

use moonframe_core::PickMode;

/// The pick under way.
#[derive(Default)]
pub(crate) struct Inspecting {
    /// A host geometry read needs keys but no pointer layer or mod reply.
    pub(crate) layout_tracking: bool,
    /// The mod that started it, while the layer is up.
    pub(crate) asker: Option<String>,
    /// One-shot layout inspection must never enter the report/capture path.
    mode: PickMode,
    /// A layout pick must survive removal of the input layer unchanged.
    released: Option<std::rc::Rc<(String, moonframe_core::SemanticAction)>>,
    /// Where the click landed, and the frames left until the layer is gone.
    click: Option<((f32, f32), u8)>,
    /// Monotonic generation so cancelled or superseded picks never hijack a new one.
    generation: u64,
    /// Drawn boxes recorded during active inspection (`asker.is_some()`) so normal
    /// interactive picks attach observed bounds, clipping, occlusion and focus.
    pub(crate) boxes: RefCell<Vec<InspectBox>>,
    /// Layout observation captured from `Runtime::elements()` for the in-flight pick.
    pending_observation: Option<(String, LayoutObservation)>,
    /// Last interactive pick observation, for hosts bridging into `WindowAgent::attach_layout`.
    last_observation: Option<(
        String,
        Option<(String, moonframe_core::SemanticAction)>,
        LayoutObservation,
    )>,
}

impl Inspecting {
    /// Whether the click has come, so the layer is to go.
    pub(crate) fn clicked(&self) -> bool {
        self.click.is_some()
    }
}

impl Ui {
    /// Record host-only geometry keys on the next draw without arming a
    /// mod inspector, intercepting input or sending a report.
    pub fn track_layout(&mut self, enabled: bool) {
        self.inspecting.layout_tracking = enabled;
        self.crumbs.borrow_mut().clear();
    }

    /// Bind the actual topmost point hit through its rendered ancestors.
    /// A missing key, clipped row or independent control ends the search.
    pub fn layout_at<R>(
        runtime: &rune::Runtime<Self>,
        x: f32,
        y: f32,
        visit: impl FnOnce(&moonframe_core::LayoutHit) -> R,
    ) -> Option<R> {
        let ui = &runtime.state;
        if !ui.inspecting.layout_tracking
            || ui.inspecting.asker.is_some()
            || !ui.is_main()
            || !x.is_finite()
            || !y.is_finite()
        {
            return None;
        }
        let picked = runtime.element_at(x, y)?;
        let elements = runtime.elements();
        let mut hits = elements.iter().filter(|el| el.path == picked.path());
        let mut el = hits.next()?;
        if hits.next().is_some() {
            return None;
        }
        let crumbs = ui.crumbs.borrow();
        let mut owner = None;
        loop {
            let [left, top, w, h] = el.visible;
            if el.exiting
                || el.opacity <= 0.
                || el.rect != el.visible
                || !(x >= left && x < left + w && y >= top && y < top + h)
            {
                return None;
            }
            // Only a direct, passive text child of a stack can cross
            // this unkeyed edge. Mounts and independent controls cannot.
            if el.key.is_none() && el.trace_name == Some(STACK_LABEL) && el.path == picked.path() {
                el = elements.get(el.parent?)?;
                continue;
            }
            let crumb = crumbs.get(el.key.as_deref()?)?;
            if *owner.get_or_insert(&crumb.owner) != &crumb.owner {
                return None;
            }
            if crumb.layout.is_some() || crumb.boundary {
                let hit = crumb.layout.clone()?;
                drop(crumbs);
                return Some(visit(&hit));
            }
            el = elements.get(el.parent?)?;
        }
    }

    /// Starts picking for the mod `from`, as `inspect_for` does on GPUI.
    pub(crate) fn inspect_for(&mut self, from: &str) {
        self.begin_inspect(from, PickMode::Report);
    }

    pub(crate) fn inspect_layout_for(&mut self, from: &str) {
        self.begin_inspect(from, PickMode::Layout);
    }

    pub(crate) fn begin_inspect(&mut self, from: &str, mode: PickMode) {
        // A preview starts nothing.
        if from.starts_with(DEMO) {
            return;
        }
        // Starting a new pick supersedes the previous one even if this
        // inspection is cancelled or ends without a hit.
        if mode != PickMode::Element && self.window_agent.is_some() {
            crate::launch::agent::clear_pick();
        }
        if self.inspecting.asker.is_some() {
            self.answer_pick(None);
        }
        self.inspecting.generation = self.inspecting.generation.wrapping_add(1);
        self.inspecting.click = None;
        self.inspecting.pending_observation = None;
        self.inspecting.mode = mode;
        self.inspecting.asker = Some(from.to_owned());
        let started = BTreeMap::from([
            ("asker".to_owned(), Data::String(from.to_owned())),
            ("picking".to_owned(), Data::Bool(true)),
        ]);
        self.workspace_mut()
            .app_topic("inspect", from, Data::Map(started));
    }

    /// The click that ends the pick, at `(x, y)` in the window.
    pub(crate) fn pick_at(&mut self, at: (f32, f32), tx: &mut Tx) {
        if self.inspecting.asker.is_none() {
            return;
        }
        if self.inspecting.mode == PickMode::Layout {
            // Read the presented tree under the input layer *before* it
            // goes away. The unscoped pick below checks occlusion again.
            let generation = self.inspecting.generation;
            let owner = self.shows.as_deref().unwrap_or(moonframe_core::SHELL);
            let root = format!("{}>{owner}", moonframe_core::SHELL);
            tx.element_at_in(root, at.0, at.1, move |ui: &mut Ui, hit, _| {
                if ui.inspecting.generation == generation {
                    ui.inspecting.released = hit
                        .as_ref()
                        .and_then(|picked| ui.crumb_of(picked))
                        .and_then(|crumb| crumb.picked_action);
                }
            });
        }
        self.inspecting.click = Some((at, 2));
        if let Some(wake) = &self.waker {
            wake();
        }
    }

    /// Each frame: asks what is under the click, once the layer has gone.
    pub(crate) fn settle_pick(&mut self, tx: &mut Tx) {
        if self.inspecting.asker.is_none() {
            self.inspecting.click = None;
            return;
        }
        match self.inspecting.click {
            Some(((x, y), 0)) => {
                self.inspecting.click = None;
                let generation = self.inspecting.generation;
                let any = rune::Pick::new().transparent(self.inspecting.mode != PickMode::Layout);
                tx.element_at_with(
                    x,
                    y,
                    any,
                    move |ui: &mut Ui, picked: Option<Picked>, tx: &mut Tx| {
                        if ui.inspecting.generation == generation {
                            let focused = tx.focused().map(str::to_owned);
                            ui.answer_pick_at(picked.as_ref(), Some((x, y)), focused.as_deref());
                        }
                    },
                );
            },
            Some((at, frames)) => {
                self.inspecting.click = Some((at, frames - 1));
                if let Some(wake) = &self.waker {
                    wake();
                }
            },
            None => {},
        }
    }

    /// Capture a [`LayoutObservation`] from `runtime.elements()` for the
    /// pending interactive click so [`Self::answer_pick`] attaches observed
    /// bounds, clipping, occlusion and focus to its pick report.
    pub fn capture_pick_observation(runtime: &mut rune::Runtime<Self>) -> bool {
        let Some(((x, y), _)) = runtime.state.inspecting.click else {
            return false;
        };
        Self::capture_pick_observation_at(runtime, x, y)
    }

    /// Capture a [`LayoutObservation`] at `(x, y)` from `runtime.elements()`
    /// for the next [`Self::answer_pick`] call.
    pub fn capture_pick_observation_at(runtime: &mut rune::Runtime<Self>, x: f32, y: f32) -> bool {
        let Some(picked) = pick_under_inspector(runtime, x, y) else {
            return false;
        };
        let elements = runtime.elements();
        let Some(idx) = elements.iter().position(|el| el.path == picked.path()) else {
            return false;
        };
        let obs = {
            let crumbs = runtime.state.crumbs.borrow();
            Self::observe_element_with_crumbs(&elements, idx, Some((x, y)), Some(&*crumbs))
        };
        let id = picked
            .key()
            .map_or_else(|| picked.path().to_owned(), str::to_owned);
        runtime.update(|ui, _| {
            ui.inspecting.pending_observation = Some((id, obs));
        });
        true
    }

    /// Take the last interactive pick's `(owner, picked_action, LayoutObservation)`,
    /// e.g. to forward into `WindowAgent::attach_layout`.
    pub fn take_last_pick_observation(
        &mut self,
    ) -> Option<(
        String,
        Option<(String, moonframe_core::SemanticAction)>,
        LayoutObservation,
    )> {
        self.inspecting.last_observation.take()
    }

    /// Tells the mod that asked what was picked, if anything: `{ asker,
    /// picking = false, picked, element?, mod?, at?, report?, layout? }`.
    pub(crate) fn answer_pick(&mut self, picked: Option<&Picked>) {
        self.answer_pick_at(picked, None, None);
    }

    fn answer_pick_at(
        &mut self,
        picked: Option<&Picked>,
        point: Option<(f32, f32)>,
        focused: Option<&str>,
    ) {
        let pending = self.inspecting.pending_observation.take();
        let matched = picked.and_then(|p| {
            let (id, obs) = pending.as_ref()?;
            let matches = p.key() == Some(id.as_str()) || p.path() == id.as_str();
            matches.then(|| obs.clone())
        });
        let observed = matched.or_else(|| {
            let p = picked?;
            let key = p.key().unwrap_or_else(|| p.path());
            let boxes = self.inspecting.boxes.borrow();
            boxes::observe_boxes(&boxes, key, point, focused)
        });
        self.answer_pick_with_observation(picked, observed.as_ref());
    }

    /// Same as [`Self::answer_pick`], attaching a renderer-observed
    /// [`LayoutObservation`] when available from `Runtime::elements()`.
    pub fn answer_pick_with_observation(
        &mut self,
        picked: Option<&Picked>,
        observation: Option<&LayoutObservation>,
    ) {
        self.inspecting.click = None;
        self.inspecting.pending_observation = None;
        self.inspecting.boxes.borrow_mut().clear();
        self.inspecting.generation = self.inspecting.generation.wrapping_add(1);
        let Some(asker) = self.inspecting.asker.take() else {
            return;
        };
        let crumb = picked.and_then(|picked| self.crumb_of(picked));
        let mode = std::mem::take(&mut self.inspecting.mode);
        if mode == PickMode::Layout {
            let released = self.inspecting.released.take();
            let hit = crumb.as_ref().and_then(|node| {
                let action = node.picked_action.as_deref()?;
                (Some(action) == released.as_deref()).then_some((node.owner.as_str(), action))
            });
            self.workspace_mut().finish_layout_pick(&asker, hit);
            return;
        }
        // Mod windows share the workspace, but never the main window's grant.
        if mode == PickMode::Report && self.is_main() {
            self.workspace_mut().finish_capture_pick_with_action(|_| {
                let node = crumb.as_ref()?;
                Some((node.owner.clone(), node.picked_action.as_deref().cloned()))
            });
        }
        // An element's name holds its text, which may be out of a chat.
        let crumb = crumb.filter(|crumb| self.workspace().may_read_text(&asker, &crumb.owner));
        let mut fields = BTreeMap::from([
            ("asker".to_owned(), Data::String(asker.clone())),
            ("picking".to_owned(), Data::Bool(false)),
            ("picked".to_owned(), Data::Bool(crumb.is_some())),
        ]);
        if let Some(crumb) = crumb {
            let source = self
                .workspace()
                .slot(&crumb.owner)
                .and_then(|slot| slot.source())
                .map(ToOwned::to_owned);
            let file = source
                .as_ref()
                .map_or_else(|| crumb.owner.clone(), |path| path.display().to_string());
            let at = match crumb.line {
                Some(line) => format!("{file}:{line}"),
                None => file,
            };
            if mode == PickMode::Element {
                fields.insert("element".to_owned(), Data::String(crumb.element));
                fields.insert("mod".to_owned(), Data::String(crumb.owner));
                fields.insert("at".to_owned(), Data::String(at));
                self.workspace_mut()
                    .app_topic("inspect", &asker, Data::Map(fields));
                return;
            }
            // Where to copy the file when it ships signed, as on GPUI.
            let copy_to = moonframe_providers::installed().and_then(|installed| {
                Some(
                    installed
                        .folder
                        .join(moonframe_packages::paths::overlay(source.as_deref()?)?),
                )
            });
            let report = self.workspace().pick_report_causal(
                &moonframe_core::PickReport {
                    element: &crumb.element,
                    owner: &crumb.owner,
                    at: &at,
                    drawn: observation.map(|obs| obs.bounds),
                    copy_to: copy_to.as_deref(),
                    ..moonframe_core::PickReport::default()
                },
                Some(&asker),
                crumb.picked_action.as_deref(),
                observation,
            );
            if let Some(obs) = observation {
                if self
                    .workspace()
                    .may_read_context(&crumb.owner, Some(&asker))
                {
                    fields.insert("layout".to_owned(), obs.data(false));
                }
                self.inspecting.last_observation = Some((
                    crumb.owner.clone(),
                    crumb.picked_action.as_deref().cloned(),
                    obs.clone(),
                ));
            }
            if self.window_agent.is_some() && crate::launch::agent::is_active() {
                crate::launch::agent::record_pick(crate::launch::agent::RecordedPick {
                    owner: crumb.owner.clone(),
                    action: crumb.picked_action.as_deref().cloned(),
                    layout: observation.cloned(),
                });
            }
            if asker == moonframe_core::DEVTOOLS {
                self.select_source(&crumb, &at, &report);
            }
            fields.insert("element".to_owned(), Data::String(crumb.element));
            fields.insert("mod".to_owned(), Data::String(crumb.owner));
            fields.insert("at".to_owned(), Data::String(at));
            fields.insert("report".to_owned(), Data::String(report));
        }
        self.workspace_mut()
            .app_topic("inspect", &asker, Data::Map(fields));
    }

    /// Observe actual layout allocation, clipping, occlusion, opacity, focus
    /// and descendant label clipping for `elements[index]` in a Rune frame.
    pub fn observe_element(
        elements: &[ElementInfo],
        index: usize,
        pick_point: Option<(f32, f32)>,
    ) -> LayoutObservation {
        Self::observe_element_with_crumbs(elements, index, pick_point, None)
    }

    fn observe_element_with_crumbs(
        elements: &[ElementInfo],
        index: usize,
        pick_point: Option<(f32, f32)>,
        crumbs: Option<&HashMap<String, Crumb>>,
    ) -> LayoutObservation {
        let el = &elements[index];
        let mut obs = LayoutObservation::from_rects("rune", el.rect, el.visible);
        obs.opacity = Some(el.opacity);
        obs.exiting = Some(el.exiting);
        obs.focused = Some(el.focused);
        obs.pick_point = pick_point.map(|(x, y)| [x, y]);
        obs.constraints = constraints::observe_rune_constraints(elements, index, crumbs);

        let mut saw_label = false;
        let mut any_label_clipped = false;
        let mut point_occluded = false;

        for (other_idx, other) in elements.iter().enumerate().skip(index + 1) {
            if other.exiting || other.opacity <= 0.0 || other.virtual_extent {
                continue;
            }
            if other.key.as_deref() == Some("inspect-layer") {
                continue;
            }
            if is_descendant(elements, other_idx, index) {
                if is_text_element(other) {
                    saw_label = true;
                    let (clipped, _) = detect_clip(other.rect, other.visible);
                    any_label_clipped |= clipped;
                }
                continue;
            }
            if !paints_surface(other) {
                continue;
            }
            if let Some((px, py)) = pick_point
                && rect_contains_point(other.visible, [px, py])
            {
                obs.occluded = true;
                obs.occluded_by = Some(describe_element(other));
                point_occluded = true;
            } else if !point_occluded && rects_overlap(el.visible, other.visible) {
                obs.occluded = true;
                if obs.occluded_by.is_none() {
                    obs.occluded_by = Some(describe_element(other));
                }
            }
        }

        if is_text_element(el) {
            obs.label_clipped = Some(obs.clipped);
        } else if saw_label {
            obs.label_clipped = Some(any_label_clipped);
        }

        obs
    }

    /// On-demand causal explanation for the semantic control under `(x, y)` in
    /// a Rune window. Binds actual allocated bounds, clip rect, occlusion,
    /// label clipping, winning style provenance, and draw cause ancestry to
    /// the picked draw revision.
    ///
    /// Returns `None` immediately when inspection and layout tracking are both
    /// off (zero per-frame overhead when inactive).
    pub fn causal_at(
        runtime: &rune::Runtime<Self>,
        x: f32,
        y: f32,
        scope: ActionScope<'_>,
        permitted_input: Option<&str>,
        include_private: bool,
    ) -> Option<Result<CausalExplanation, ActionError>> {
        let ui = &runtime.state;
        if (!ui.inspecting.layout_tracking && ui.inspecting.asker.is_none())
            || !x.is_finite()
            || !y.is_finite()
        {
            return None;
        }
        let picked = pick_under_inspector(runtime, x, y)?;
        let elements = runtime.elements();
        let start_idx = elements.iter().position(|el| el.path == picked.path())?;
        let crumbs = ui.crumbs.borrow();
        let (matched_idx, owner, (revision, target)) =
            constraints::find_semantic_control(&elements, start_idx, &crumbs)?;
        let obs =
            Self::observe_element_with_crumbs(&elements, matched_idx, Some((x, y)), Some(&crumbs));
        drop(crumbs);
        let ws = ui.workspace();
        Some(ws.explain_causal(
            &owner,
            scope,
            &target,
            &revision,
            permitted_input,
            include_private,
            Some(&obs),
        ))
    }

    /// On-demand causal explanation for a private layout hit under `(x, y)` in
    /// a Rune window (even when the hit is clipped or partially occluded).
    pub fn causal_layout_at(
        runtime: &rune::Runtime<Self>,
        x: f32,
        y: f32,
        grant: CaptureGrant<'_>,
        include_private: bool,
    ) -> Option<Result<CausalExplanation, CaptureError>> {
        let ui = &runtime.state;
        if (!ui.inspecting.layout_tracking && ui.inspecting.asker.is_none())
            || !ui.is_main()
            || !x.is_finite()
            || !y.is_finite()
        {
            return None;
        }
        let picked = pick_under_inspector(runtime, x, y)?;
        let elements = runtime.elements();
        let mut idx = elements.iter().position(|el| el.path == picked.path())?;
        let crumbs = ui.crumbs.borrow();
        let mut owner: Option<String> = None;
        let found = loop {
            let el = &elements[idx];
            if let Some(crumb) = el.key.as_deref().and_then(|k| crumbs.get(k)) {
                if let Some(prev) = &owner
                    && prev != &crumb.owner
                {
                    break None;
                }
                owner.get_or_insert_with(|| crumb.owner.clone());
                if let Some(hit) = crumb.layout.clone() {
                    break Some((idx, hit));
                }
                if crumb.boundary {
                    break None;
                }
            }
            let Some(parent) = el.parent else {
                break None;
            };
            idx = parent;
        };
        drop(crumbs);
        let (matched_idx, hit) = found?;
        let obs = {
            let crumbs = ui.crumbs.borrow();
            Self::observe_element_with_crumbs(&elements, matched_idx, Some((x, y)), Some(&*crumbs))
        };
        let ws = ui.workspace();
        Some(ws.explain_causal_hit(&hit, grant, include_private, Some(&obs)))
    }

    /// The node `picked` drew, or the nearest around it that keeps a crumb.
    fn crumb_of(&self, picked: &Picked) -> Option<Crumb> {
        let crumbs = self.crumbs.borrow();
        if let Some(found) = picked.key().and_then(|key| crumbs.get(key)) {
            return Some(found.clone());
        }
        let mut path = picked.path();
        loop {
            if let Some(found) = crumbs.get(path) {
                return Some(found.clone());
            }
            path = &path[..path.rfind('/')?];
        }
    }
}

fn pick_under_inspector(runtime: &rune::Runtime<Ui>, x: f32, y: f32) -> Option<Picked> {
    let picked = runtime.element_at(x, y)?;
    if picked.key() == Some("inspect-layer") {
        let owner = runtime
            .state
            .shows
            .as_deref()
            .unwrap_or(moonframe_core::SHELL);
        let root = format!("{}>{owner}", moonframe_core::SHELL);
        runtime.element_at_in(&root, x, y)
    } else {
        Some(picked)
    }
}

fn is_descendant(elements: &[ElementInfo], mut candidate: usize, ancestor: usize) -> bool {
    while let Some(parent) = elements[candidate].parent {
        if parent == ancestor {
            return true;
        }
        candidate = parent;
    }
    false
}

fn is_text_element(el: &ElementInfo) -> bool {
    el.role == "text" || el.text.is_some() || el.trace_name == Some(STACK_LABEL)
}

fn paints_surface(el: &ElementInfo) -> bool {
    el.fill.a > 0.0
        || el.text.is_some()
        || matches!(el.role, "button" | "dialog" | "popover" | "textbox")
}

fn describe_element(el: &ElementInfo) -> String {
    if let Some(key) = &el.key {
        format!("{} ({key})", el.role)
    } else if let Some(text) = &el.text {
        format!("{} {text:?}", el.role)
    } else {
        el.role.to_owned()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        crate::view,
        moonframe_core::{ActionPermission, ActionScope, SHELL, StyleTier},
        rune::{Env, Runtime},
        std::fs,
    };

    const FRAME: f64 = 1. / 60.;
    const READ: ActionScope<'static> = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };

    fn open_rune(style: &str, main: &str) -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("style.luau"), style).unwrap();
        fs::write(dir.path().join("main.luau"), main).unwrap();
        let mut window = Runtime::new(
            Ui::open(dir.path().to_owned(), None),
            view,
            (400., 300.),
            Env::new(true, 2.),
        );
        window.poll = Some(crate::poll);
        for _ in 0..10 {
            window.frame(FRAME);
        }
        (dir, window)
    }

    #[test]
    fn rune_causal_binds_clipped_bounds_style_winners_and_cause_with_zero_overhead_when_off() {
        let (_dir, mut window) = open_rune(
            r#"return style {
                rules = {
                    [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                    [".clip-box"] = { clip = true },
                },
            }"#,
            r#"return mod {
                init = function() return { active = true, covered = false } end,
                update = function(state, msg)
                    if msg == "toggle" then state.active = not state.active end
                    if msg == "cover" then state.covered = true end
                end,
                view = function(state)
                    return ui.column {
                        ui.row {
                            class = "clip-box",
                            width = 90,
                            height = 28,
                            ui.row {
                                class = "tree-row",
                                width = 200,
                                height = 28,
                                selected = state.active,
                                msg = "toggle",
                                semantic = { action = "row.pick", id = "clipped-row" },
                                ui.text { "Very long unbreakable label text" },
                            },
                        },
                        ui.overlay {
                            open = state.covered,
                            place = "top-start",
                            backdrop = true,
                            content = ui.row {
                                width = 160,
                                height = 60,
                                surface = "secondary",
                                ui.text "Cover",
                            },
                        },
                    }
                end,
            }"#,
        );

        // 1. Inspection off: zero crumbs recorded and causal_at returns None.
        assert!(window.state.crumbs.borrow().is_empty());
        assert!(Ui::causal_at(&window, 20., 14., READ, None, true).is_none());

        // 2. Enable tracing + inspect_for, advance frames so Rune lays out & keys nodes.
        window.update(|ui, _| {
            assert!(ui.workspace_mut().trace_view(SHELL, true));
            ui.workspace_mut().send(SHELL, SHELL, Data::from("toggle"));
            ui.workspace_mut().send(SHELL, SHELL, Data::from("toggle"));
            ui.inspect_for(SHELL);
        });
        for _ in 0..6 {
            window.frame(FRAME);
        }

        // Find the clipped row's visible point.
        let (x, y) = {
            let elements = window.elements();
            let text_el = elements
                .iter()
                .find(|el| {
                    el.text.as_deref() == Some("Very long unbreakable label text") && !el.exiting
                })
                .expect("clipped label drawn");
            (
                text_el.visible[0] + 10.,
                text_el.visible[1] + text_el.visible[3] * 0.5,
            )
        };

        let exp = Ui::causal_at(&window, x, y, READ, None, true)
            .expect("causal hit under inspector")
            .expect("current revision");

        // Actual Rune layout allocation & clipping observed!
        let layout = exp.layout.as_ref().expect("layout observation");
        assert_eq!(layout.renderer, "rune");
        assert!(
            layout.bounds[2] > 150.,
            "allocated width: {:?}",
            layout.bounds
        );
        assert!(
            layout.visible[2] <= 91.,
            "clipped visible width: {:?}",
            layout.visible
        );
        assert!(layout.clipped);
        assert!(layout.clipped_edges.contains(&"right"));
        assert_eq!(layout.label_clipped, Some(true));
        assert_eq!(layout.focused, Some(false));

        // Winning style resolved from stylesheet `.tree-row:selected`.
        let bg = exp
            .style
            .winners
            .iter()
            .find(|w| w.property == "background")
            .expect("background winner");
        assert_eq!(bg.origin.tier, StyleTier::Stylesheet);
        assert_eq!(bg.origin.selector, ".tree-row:selected");
        assert_eq!(bg.value, "accent/20");

        // Cause & update ancestry bound to draw revision.
        assert_eq!(exp.cause.draw_cause_kind, Some("update"));
        assert!(exp.cause.history_recorded);
        assert!(exp.cause.ancestry.iter().any(|s| s.kind == "update"));

        // Strict honesty on Rune: bounds, style, focus, ancestry resolved; presentation remains unknown.
        assert!(!exp.unknown.iter().any(|u| u == "allocated_bounds"));
        assert!(!exp.unknown.iter().any(|u| u == "winning_style"));
        assert!(!exp.unknown.iter().any(|u| u == "focus_state"));
        assert!(!exp.unknown.iter().any(|u| u == "update_ancestry"));
        assert!(exp.unknown.iter().any(|u| u == "presentation"));

        // 3. Mutate state without re-rendering crumbs: stale revision must be rejected!
        window.update(|ui, _| {
            ui.workspace_mut().send(SHELL, SHELL, Data::from("toggle"));
        });
        let stale = Ui::causal_at(&window, x, y, READ, None, true).expect("hit still in old frame");
        assert_eq!(stale, Err(ActionError::Stale));

        // 4. Open an overlay covering the row and verify Rune occlusion detection!
        window.update(|ui, _| {
            ui.workspace_mut().send(SHELL, SHELL, Data::from("cover"));
        });
        for _ in 0..10 {
            window.frame(FRAME);
        }
        let elements = window.elements();
        let row_idx = elements
            .iter()
            .position(|el| {
                el.key
                    .as_deref()
                    .and_then(|k| {
                        window
                            .state
                            .crumbs
                            .borrow()
                            .get(k)
                            .map(|c| c.picked_action.is_some())
                    })
                    .unwrap_or(false)
                    && el.rect[2] > 150.
            })
            .expect("row element");
        let occluded_obs = Ui::observe_element(&elements, row_idx, Some((x, y)));
        assert!(
            occluded_obs.occluded,
            "overlay should occlude row: {occluded_obs:?}"
        );
    }

    #[test]
    fn rune_causal_layout_at_explains_private_clipped_row_bound_to_revision() {
        let (_dir, mut window) = open_rune(
            r#"return style {
                rules = {
                    [".clip-box"] = { clip = true },
                    [".chat-row"] = { background = "card", padding = 6 },
                },
            }"#,
            r#"local MIN = 240
return mod {
    init = function() return 220 end,
    update = function(_, w) return w end,
    view = function(w)
        return ui.row {
            class = "clip-box",
            width = 100,
            height = 30,
            ui.row {
                key = "chat-1",
                class = "chat-row",
                width = w,
                height = 30,
                layout = ui.width_decision {
                    feature = "timestamp", public = true, prop = w,
                    constant = "MIN", minimum = MIN,
                },
                ui.text "Alice message preview",
            },
        }
    end,
}"#,
        );

        window.update(|ui, _| ui.track_layout(true));
        for _ in 0..6 {
            window.frame(FRAME);
        }

        let grant = CaptureGrant {
            owner: SHELL,
            inputs: &[],
        };
        let exp = Ui::causal_layout_at(&window, 20., 15., grant, true)
            .expect("private layout hit")
            .expect("current revision");
        let layout = exp.layout.as_ref().expect("layout observation");
        assert_eq!(layout.renderer, "rune");
        assert!(layout.clipped);
        assert!(layout.clipped_edges.contains(&"right"));
        assert!(
            exp.style
                .winners
                .iter()
                .any(|w| w.property == "background" && w.origin.selector == ".chat-row")
        );
        assert!(!exp.unknown.iter().any(|u| u == "winning_style"));
        assert!(!exp.unknown.iter().any(|u| u == "allocated_bounds"));
        assert!(exp.unknown.iter().any(|u| u == "presentation"));
    }

    #[test]
    fn rune_interactive_answer_pick_attaches_layout_observation_to_report_and_host() {
        let (_dir, mut window) = open_rune(
            r#"return style {
                rules = {
                    [".clip-box"] = { clip = true },
                    [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                },
            }"#,
            r#"return mod {
                subscribe = { "app/inspect" },
                init = function() return { reply = nil } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.topic == "app/inspect" and not msg.value.picking then
                        state.reply = msg.value
                    end
                end,
                view = function()
                    return ui.row {
                        class = "clip-box",
                        width = 90,
                        height = 28,
                        ui.row {
                            class = "tree-row",
                            width = 200,
                            height = 28,
                            selected = true,
                            msg = "noop",
                            semantic = { action = "row.pick", id = "interactive-row" },
                            ui.text "Very long interactive label",
                        },
                    }
                end,
            }"#,
        );

        window.update(|ui, _| ui.inspect_for(SHELL));
        for _ in 0..6 {
            window.frame(FRAME);
        }

        // Click on the clipped row through the live inspector layer.
        // Normal settle_pick must capture the observation automatically with no extra call.
        window.pointer_down(15., 14.);
        window.pointer_up(15., 14.);
        window.frame(FRAME);
        assert!(window.state.inspecting.clicked());

        // Let settle_pick finish answering the pick after the layer leaves.
        for _ in 0..10 {
            window.frame(FRAME);
        }

        let state = window
            .state
            .workspace()
            .slot(SHELL)
            .unwrap()
            .state()
            .unwrap()
            .unwrap();
        let reply = state.get("reply").expect("app/inspect reply delivered");
        assert_eq!(reply.get("picked"), Some(&Data::Bool(true)));
        let report = reply.get("report").and_then(Data::as_str).expect("report");
        assert!(report.contains("drawn at 0,0,"), "{report}");
        assert!(report.contains("×28 px"), "{report}");
        assert!(report.contains("layout (rune):"), "{report}");
        assert!(
            report.contains("visible 0,0 90×28 px (clipped: right), label clipped"),
            "{report}"
        );
        assert!(report.contains(".tree-row:selected"), "{report}");
        assert!(report.contains("presentation"), "{report}");
        assert!(!report.contains("allocated_bounds"), "{report}");

        let layout_field = reply.get("layout").expect("layout data on reply");
        assert_eq!(layout_field.get("clipped"), Some(&Data::Bool(true)));

        let (owner, picked_action, obs) = window
            .state
            .take_last_pick_observation()
            .expect("host observation stored");
        assert_eq!(owner, SHELL);
        assert_eq!(
            picked_action.as_ref().map(|(_, a)| a.id.as_str()),
            Some("interactive-row")
        );
        assert!(obs.clipped);
        assert_eq!(obs.focused, Some(false));
    }
}
