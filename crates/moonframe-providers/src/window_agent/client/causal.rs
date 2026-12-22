//! Typed parser for Track 3's v2 causal explanation fields (`allocated_bounds`,
//! `winning_style`, `cause`, and explicit `unknown`), remaining 100% compatible
//! with v1 `explain` payloads.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AllocatedBounds {
    pub renderer: Option<String>,
    pub bounds: Rect,
    pub visible: Rect,
    pub clipped: bool,
    pub clipped_edges: Vec<String>,
    pub visible_fraction: Option<f64>,
    pub occluded: bool,
    pub occluded_by: Option<String>,
    pub label_clipped: Option<bool>,
    pub opacity: Option<f64>,
    pub exiting: Option<bool>,
    pub focused: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleWinner {
    pub property: String,
    pub tier: String,
    pub selector: String,
    pub value: String,
    pub inherited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleProvenance {
    pub part: Option<String>,
    pub classes: Vec<String>,
    pub classes_omitted: bool,
    pub selected: Option<bool>,
    pub focus: Option<bool>,
    pub disabled: Option<bool>,
    pub named_state: Option<String>,
    pub winners: Vec<StyleWinner>,
    pub has_hover_rules: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CauseStep {
    pub kind: String,
    pub cause_kind: Option<String>,
    pub cause: Option<String>,
    pub succeeded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CauseAncestry {
    pub draw_cause_kind: Option<String>,
    pub draw_cause: Option<String>,
    pub history_recorded: bool,
    pub ancestry: Vec<CauseStep>,
    pub provider_inputs: Vec<String>,
}

/// Structured causal summary extracted from a v1 or v2 `explain` reply.
/// Absent layers remain `None`; unobserved facts stay explicitly in `unknown`.
#[derive(Debug, Clone, PartialEq)]
pub struct CausalSummary {
    pub version: u64,
    pub allocated_bounds: Option<AllocatedBounds>,
    pub winning_style: Option<StyleProvenance>,
    pub cause: Option<CauseAncestry>,
    pub unknown: Vec<String>,
}

impl CausalSummary {
    pub fn is_clipped(&self) -> Option<bool> {
        self.allocated_bounds.as_ref().map(|b| b.clipped)
    }

    pub fn is_unknown(&self, fact: &str) -> bool {
        self.unknown.iter().any(|item| item == fact)
    }
}

fn opt_str(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn opt_f64(value: &Value, key: &str) -> Option<f64> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

fn parse_rect(value: &Value) -> Option<Rect> {
    Some(Rect {
        x: opt_f64(value, "x")?,
        y: opt_f64(value, "y")?,
        width: opt_f64(value, "width")?,
        height: opt_f64(value, "height")?,
    })
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_allocated_bounds(value: &Value) -> Option<AllocatedBounds> {
    let bounds = parse_rect(value.get("bounds")?)?;
    let visible = parse_rect(value.get("visible")?)?;
    Some(AllocatedBounds {
        renderer: opt_str(value, "renderer"),
        bounds,
        visible,
        clipped: value
            .get("clipped")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        clipped_edges: string_list(value.get("clipped_edges")),
        visible_fraction: opt_f64(value, "visible_fraction"),
        occluded: value
            .get("occluded")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        occluded_by: opt_str(value, "occluded_by"),
        label_clipped: value.get("label_clipped").and_then(Value::as_bool),
        opacity: opt_f64(value, "opacity"),
        exiting: value.get("exiting").and_then(Value::as_bool),
        focused: value.get("focused").and_then(Value::as_bool),
    })
}

fn parse_winning_style(value: &Value) -> Option<StyleProvenance> {
    let obj = value.as_object()?;
    let states = obj.get("states");
    let mut winners = Vec::new();
    if let Some(map) = obj.get("winners").and_then(Value::as_object) {
        for (prop_key, entry) in map {
            let Some(tier) = opt_str(entry, "tier") else {
                continue;
            };
            let Some(selector) = opt_str(entry, "selector") else {
                continue;
            };
            let Some(val) = opt_str(entry, "value") else {
                continue;
            };
            let property = opt_str(entry, "property").unwrap_or_else(|| prop_key.clone());
            let inherited = entry
                .get("inherited")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            winners.push(StyleWinner {
                property,
                tier,
                selector,
                value: val,
                inherited,
            });
        }
    }
    let has_hover_rules = obj
        .get("hover_rules")
        .and_then(Value::as_array)
        .is_some_and(|rules| !rules.is_empty());
    Some(StyleProvenance {
        part: opt_str(value, "part"),
        classes: string_list(obj.get("classes")),
        classes_omitted: obj
            .get("classes_omitted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        selected: states
            .and_then(|s| s.get("selected"))
            .and_then(Value::as_bool),
        focus: states.and_then(|s| s.get("focus")).and_then(Value::as_bool),
        disabled: states
            .and_then(|s| s.get("disabled"))
            .and_then(Value::as_bool),
        named_state: opt_str(value, "named_state"),
        winners,
        has_hover_rules,
    })
}

fn parse_cause(value: &Value) -> Option<CauseAncestry> {
    let obj = value.as_object()?;
    let ancestry = obj
        .get("ancestry")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .filter_map(|step| {
                    Some(CauseStep {
                        kind: opt_str(step, "kind")?,
                        cause_kind: opt_str(step, "cause_kind"),
                        cause: opt_str(step, "cause"),
                        succeeded: step
                            .get("succeeded")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let provider_inputs = obj
        .get("provider_inputs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| opt_str(item, "key"))
                .collect()
        })
        .unwrap_or_default();
    Some(CauseAncestry {
        draw_cause_kind: opt_str(value, "draw_cause_kind"),
        draw_cause: opt_str(value, "draw_cause"),
        history_recorded: obj
            .get("history_recorded")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ancestry,
        provider_inputs,
    })
}

pub(super) fn parse_causal(explanation: &Value) -> CausalSummary {
    let version = explanation["version"].as_u64().unwrap_or(0);
    let observed = explanation.get("observed");
    let allocated_bounds = observed
        .and_then(|o| o.get("allocated_bounds"))
        .and_then(parse_allocated_bounds);
    let winning_style = observed
        .and_then(|o| o.get("winning_style"))
        .and_then(parse_winning_style);
    let cause = observed.and_then(|o| o.get("cause")).and_then(parse_cause);
    let unknown = string_list(explanation.get("unknown"));
    CausalSummary {
        version,
        allocated_bounds,
        winning_style,
        cause,
        unknown,
    }
}
