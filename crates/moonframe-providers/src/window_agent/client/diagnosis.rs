//! Structured public inspection and post-reload verification helpers for an
//! unfamiliar window-agent client. All fields come strictly from the public
//! wire replies; unknowns stay explicit rather than being inferred.

use {
    super::{
        Error,
        causal::{CausalSummary, parse_causal},
        field,
    },
    serde_json::Value,
    std::collections::BTreeSet,
};

pub(super) fn valid_explanation(explanation: &Value) -> bool {
    matches!(explanation["version"].as_u64(), Some(1 | 2))
        && explanation["observed"].is_object()
        && explanation["declared"].is_object()
}

#[derive(Debug, Clone, PartialEq)]
pub enum LayoutDiagnosis {
    /// A public width decision hides the feature at the current pane width.
    Hidden {
        feature: String,
        width: f64,
        minimum: f64,
        input: Option<String>,
        comparison: Option<String>,
    },
    /// A public width decision already shows the feature at the current pane width.
    Visible {
        feature: String,
        width: f64,
        minimum: f64,
        input: Option<String>,
        comparison: Option<String>,
    },
    /// The row was explained cleanly, but no layout decision was declared on it
    /// (for example, an item whose value is missing so no visibility rule applies).
    MissingValue,
    /// The explanation or layout report is incomplete; preserve unknowns.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferMode {
    Apply,
    Undo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicChoice {
    pub key: String,
    pub intent: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditOffer {
    pub mode: OfferMode,
    pub site: String,
    pub field: String,
    pub choices: Vec<PublicChoice>,
    pub request: Option<String>,
}

/// Verified post-reload state observed through the same public connection.
#[derive(Debug)]
pub struct LoadedVerification {
    pub outcome: Value,
    pub live: Value,
    pub explanation: Value,
}

impl LoadedVerification {
    pub fn layout_diagnosis(&self) -> LayoutDiagnosis {
        diagnose_layout(&self.explanation)
    }

    /// Structured v1/v2 causal summary (bounds/clipping, style winners, cause ancestry, unknowns).
    pub fn causal_summary(&self) -> CausalSummary {
        parse_causal(&self.explanation)
    }

    pub fn loaded_revision(&self) -> Result<&str, Error> {
        field(&self.outcome, "loaded_revision")
    }
}

#[derive(Debug)]
pub enum OutcomeStatus {
    /// Proposal is queued or written, waiting for the window to reload it.
    Pending(Value),
    /// Proposal was rejected, conflicted, superseded, or failed to load.
    Rejected(Value),
    /// Proposal was written, reloaded, and verified via both `query` and `explain`.
    Loaded(LoadedVerification),
}

pub(super) fn diagnose_layout(explanation: &Value) -> LayoutDiagnosis {
    if !valid_explanation(explanation) {
        return LayoutDiagnosis::Unknown;
    }
    let Some(layout) = explanation["declared"].get("layout") else {
        return LayoutDiagnosis::MissingValue;
    };
    if layout.is_null() {
        return LayoutDiagnosis::MissingValue;
    }
    let Some(obj) = layout.as_object() else {
        return LayoutDiagnosis::Unknown;
    };
    let Some(feature) = obj
        .get("feature")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    else {
        return LayoutDiagnosis::Unknown;
    };
    let Some(width) = obj
        .get("width")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
    else {
        return LayoutDiagnosis::Unknown;
    };
    let Some(minimum) = obj
        .get("minimum")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
    else {
        return LayoutDiagnosis::Unknown;
    };
    let Some(shown) = obj.get("shown").and_then(Value::as_bool) else {
        return LayoutDiagnosis::Unknown;
    };
    let input = obj
        .get("input")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let comparison = obj
        .get("comparison")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    if shown {
        LayoutDiagnosis::Visible {
            feature: feature.to_owned(),
            width,
            minimum,
            input,
            comparison,
        }
    } else {
        LayoutDiagnosis::Hidden {
            feature: feature.to_owned(),
            width,
            minimum,
            input,
            comparison,
        }
    }
}

pub(super) fn parse_offer(description: &Value) -> Result<Option<EditOffer>, Error> {
    let Some(site) = description.get("edit_site").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let mode = match field(site, "mode")? {
        "apply" => OfferMode::Apply,
        "undo" => OfferMode::Undo,
        _ => return Err(Error::Invalid("mode")),
    };
    let name = field(site, "site")?.to_owned();
    let kind = field(site, "field")?.to_owned();
    let request = match site.get("request") {
        None | Some(Value::Null) => None,
        Some(_) => Some(field(site, "request")?.to_owned()),
    };
    let mut parsed = Vec::new();
    if mode == OfferMode::Apply {
        let intents = site["intents"]
            .as_object()
            .ok_or(Error::Invalid("intents"))?;
        let choices = site["choices"]
            .as_array()
            .ok_or(Error::Invalid("choices"))?;
        let mut seen = BTreeSet::new();
        for key in choices {
            let change = key
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(Error::Invalid("choice"))?;
            let purpose = intents
                .get(change)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or(Error::Invalid("intent"))?;
            if !seen.insert(change) {
                return Err(Error::Ambiguous);
            }
            parsed.push(PublicChoice {
                key: change.to_owned(),
                intent: purpose.to_owned(),
            });
        }
        if choices.len() != intents.len() {
            return Err(Error::Invalid("intents"));
        }
    }
    Ok(Some(EditOffer {
        mode,
        site: name,
        field: kind,
        choices: parsed,
        request,
    }))
}
