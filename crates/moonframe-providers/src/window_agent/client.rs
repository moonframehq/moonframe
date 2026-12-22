//! A client for one private, picked-window connection. Use [inspect] for a
//! read-only explanation, [propose] for a public intent or [undo] on a fresh
//! host-authorized pick. Only the host can review, approve and publish.
//!
//! Each call takes a synchronous JSON exchange. Run blocking transports off
//! the UI thread. Return an error object with an `error.code` on transport
//! failure. Never retry a proposal automatically after a lost reply.

// keep-sorted start
mod causal;
mod diagnosis;
#[cfg(test)]
mod tests;
// keep-sorted end

pub use {
    causal::{
        AllocatedBounds, CausalSummary, CauseAncestry, CauseStep, Rect, StyleProvenance,
        StyleWinner,
    },
    diagnosis::{
        EditOffer, LayoutDiagnosis, LoadedVerification, OfferMode, OutcomeStatus, PublicChoice,
    },
};

use {
    serde_json::{Value, json},
    std::collections::BTreeSet,
};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("stale revision or receipt, a new pick is required")]
    Stale,
    #[error("ambiguous target or public choice")]
    Ambiguous,
    #[error("window request refused: {0}")]
    Refused(String),
    #[error("no matching public intent")]
    NoMatch,
    #[error("invalid window protocol response: {0}")]
    Invalid(&'static str),
}

#[derive(Debug)]
pub struct Inspection {
    pub description: Value,
    pub status: Value,
    pub picked: Value,
    pub explanation: Value,
}

impl Inspection {
    /// Current revision token observed during inspection.
    pub fn revision(&self) -> Result<&str, Error> {
        field(&self.picked, "revision")
    }

    /// Public layout diagnosis derived strictly from the inspected explanation.
    pub fn layout_diagnosis(&self) -> LayoutDiagnosis {
        diagnosis::diagnose_layout(&self.explanation)
    }

    /// Structured causal explanation summary (`allocated_bounds`, `winning_style`,
    /// `cause` ancestry, and explicit `unknown` list), compatible with v1 and v2.
    pub fn causal_summary(&self) -> CausalSummary {
        causal::parse_causal(&self.explanation)
    }

    /// Public edit offer advertised by the host, if any.
    pub fn edit_offer(&self) -> Result<Option<EditOffer>, Error> {
        diagnosis::parse_offer(&self.description)
    }

    /// Propose one advertised choice key on this inspected revision without
    /// re-inspecting blindly. Call only after deciding an edit is warranted.
    pub fn propose_choice(
        &self,
        choice_key: &str,
        send: impl FnMut(Value) -> Value,
    ) -> Result<Proposal, Error> {
        submit_proposal(self, ProposalKind::ChoiceKey(choice_key), send)
    }

    /// Propose the host-authorized undo for this inspected revision.
    pub fn propose_undo(&self, send: impl FnMut(Value) -> Value) -> Result<Proposal, Error> {
        submit_proposal(self, ProposalKind::Undo, send)
    }
}

/// Public evidence from discovery through queueing. Acknowledgement alone
/// says nothing about approval. Keep the connection for [Self::outcome].
#[derive(Debug)]
pub struct Proposal {
    pub description: Value,
    pub status: Value,
    pub picked: Value,
    pub explanation: Value,
    pub ack: Value,
    // Keep requests and expectations independent of the caller's evidence.
    receipt: Value,
    query: Value,
    confirmation: Option<Value>,
}

fn field<'a>(value: &'a Value, key: &'static str) -> Result<&'a str, Error> {
    value[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(Error::Invalid(key))
}

fn reply(value: Value) -> Result<Value, Error> {
    if let Some(error) = value.get("error") {
        return Err(match field(error, "code")? {
            "stale" => Error::Stale,
            "ambiguous" => Error::Ambiguous,
            code => Error::Refused(code.into()),
        });
    }
    Ok(value)
}

// Compare the whole advertised request shape. Never echo arbitrary methods
// or extra fields from discovery into a privileged connection.
fn advertised(description: &Value, request: &Value) -> Result<(), Error> {
    let mut shape = request.clone();
    for (key, value) in shape.as_object_mut().ok_or(Error::Invalid("request"))? {
        if key != "method" {
            *value = json!("string");
        }
    }
    let requests = description["requests"]
        .as_array()
        .ok_or(Error::Invalid("requests"))?;
    let mut matching = requests
        .iter()
        .filter(|entry| entry["method"] == request["method"]);
    match matching.next() {
        Some(_) if matching.next().is_some() => Err(Error::Ambiguous),
        Some(entry) if *entry == shape => Ok(()),
        Some(_) => Err(Error::Invalid("request shape")),
        None => Err(Error::Refused(format!(
            "{} unavailable",
            field(request, "method")?
        ))),
    }
}

fn query(snapshot: &Value) -> Result<Value, Error> {
    let item = &snapshot["item"];
    if item["ambiguous"] == true {
        return Err(Error::Ambiguous);
    }
    if item["ambiguous"] != false {
        return Err(Error::Invalid("ambiguous"));
    }
    Ok(json!({
        "method":"query", "owner":field(snapshot, "owner")?,
        "action":field(item, "action")?, "id":field(item, "id")?
    }))
}

/// Discover and explain the current pick even when no edit is offered.
pub fn inspect(mut send: impl FnMut(Value) -> Value) -> Result<Inspection, Error> {
    let description = reply(send(json!({"method":"describe"})))?;
    let layout = description["scope"] == "picked_layout";
    if description["version"] != 1 || (!layout && description["scope"] != "picked_owner") {
        return Err(Error::Invalid("version or scope"));
    }
    let mut ask = |request: Value| {
        advertised(&description, &request)?;
        reply(send(request))
    };
    let status = ask(json!({"method":"status"}))?;
    let state = field(&status, "state")?;
    if state != "ready" {
        return Err(Error::Refused(state.into()));
    }
    if status["current"] != true {
        return Err(Error::Stale);
    }
    let permitted = match description["action_permission"].as_str() {
        Some("none") => layout,
        Some("read" | "operate") => !layout,
        _ => false,
    };
    if description["inspection_enabled"] != true || !permitted {
        return Err(Error::Refused("inspection unavailable".into()));
    }
    let revision = field(&status, "revision")?;
    let picked = ask(json!({"method":"picked"}))?;
    if picked["permission"] != description["action_permission"]
        || (layout && picked["scope"] != "picked_layout")
    {
        return Err(Error::Invalid("permission"));
    }
    if picked["revision"] != revision {
        return Err(Error::Stale);
    }
    let mut request = if layout {
        json!({})
    } else {
        query(&picked)?
    };
    request["method"] = json!("explain");
    request["revision"] = json!(revision);
    let explanation = ask(request)?;
    if !diagnosis::valid_explanation(&explanation) {
        return Err(Error::Invalid("explanation"));
    }
    Ok(Inspection {
        description,
        status,
        picked,
        explanation,
    })
}

/// Request one choice by its complete public description or the host's
/// exact public request on a single picked layout. Ignore surrounding
/// whitespace and ASCII case. Never infer intent from a key or its position.
pub fn propose(intent: &str, send: impl FnMut(Value) -> Value) -> Result<Proposal, Error> {
    request(Some(intent), send)
}

/// Request the one undo authorized for a new pick. No previous client
/// state or source is needed. The host retains the exact inverse.
pub fn undo(send: impl FnMut(Value) -> Value) -> Result<Proposal, Error> {
    request(None, send)
}

fn choice(site: &Value, intent: &str) -> Result<Value, Error> {
    let intents = site["intents"].as_object().ok_or(Error::NoMatch)?;
    let choices = site["choices"]
        .as_array()
        .ok_or(Error::Invalid("choices"))?;
    let mut seen = BTreeSet::new();
    let mut selected = None;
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
        if purpose.trim().eq_ignore_ascii_case(intent.trim()) {
            if selected.is_some() {
                return Err(Error::Ambiguous);
            }
            selected = Some(json!({"site":site["site"],"change":change,"intent":purpose}));
        }
    }
    if choices.len() != intents.len() {
        return Err(Error::Invalid("intents"));
    }
    selected.ok_or(Error::NoMatch)
}

enum ProposalKind<'a> {
    Intent(&'a str),
    ChoiceKey(&'a str),
    Undo,
}

fn choice_by_key(site: &Value, key: &str) -> Result<Value, Error> {
    let intents = site["intents"].as_object().ok_or(Error::NoMatch)?;
    let choices = site["choices"]
        .as_array()
        .ok_or(Error::Invalid("choices"))?;
    let mut seen = BTreeSet::new();
    let mut selected = None;
    for entry in choices {
        let change = entry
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
        if change == key {
            selected = Some(json!({"site":site["site"],"change":change,"intent":purpose}));
        }
    }
    if choices.len() != intents.len() {
        return Err(Error::Invalid("intents"));
    }
    selected.ok_or(Error::NoMatch)
}

fn request(intent: Option<&str>, mut send: impl FnMut(Value) -> Value) -> Result<Proposal, Error> {
    let inspection = inspect(&mut send)?;
    let kind = match intent {
        Some(goal) => ProposalKind::Intent(goal),
        None => ProposalKind::Undo,
    };
    submit_proposal(&inspection, kind, send)
}

fn submit_proposal(
    inspection: &Inspection,
    kind: ProposalKind<'_>,
    mut send: impl FnMut(Value) -> Value,
) -> Result<Proposal, Error> {
    let description = inspection.description.clone();
    let status = inspection.status.clone();
    let picked = inspection.picked.clone();
    let explanation = inspection.explanation.clone();
    let site = &description["edit_site"];
    let is_apply = !matches!(kind, ProposalKind::Undo);
    let (mode, method) = if is_apply {
        ("apply", "propose_site")
    } else {
        ("undo", "propose_site_undo")
    };
    if site["mode"] != mode || site["method"] != method {
        return Err(Error::Refused(format!("no {mode} offer")));
    }
    field(site, "site")?;
    field(site, "field")?;
    let layout = description["scope"] == "picked_layout";
    let confirmation = match kind {
        ProposalKind::Undo => None,
        ProposalKind::Intent(goal) => {
            // A picked layout has exactly one threshold. Even for its alternate
            // wording, bind the receipt to the canonical advertised intent.
            let matched = if layout
                && site.get("request").is_some()
                && field(site, "request")?
                    .trim()
                    .eq_ignore_ascii_case(goal.trim())
            {
                choice(site, field(&site["intents"], "threshold")?)?
            } else {
                choice(site, goal)?
            };
            Some(matched)
        },
        ProposalKind::ChoiceKey(key) => Some(choice_by_key(site, key)?),
    };
    if !description["outcome"]["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|v| v == "loaded"))
    {
        return Err(Error::Invalid("missing load contract"));
    }
    if confirmation.is_some() && !description["outcome"]["confirmation"].is_string() {
        return Err(Error::Invalid("missing confirmation contract"));
    }
    // On a private layout connection the pick and the single numeric
    // alternative are fixed by the host. No target identifiers are sent.
    let query = if layout {
        if site["field"] != "threshold"
            || site["site"] != explanation["declared"]["layout"]["feature"]
            || (is_apply && site["choices"] != json!(["threshold"]))
        {
            return Err(Error::Invalid("layout offer"));
        }
        json!({"method":"query"})
    } else {
        query(&picked)?
    };
    let mut proposal = query.clone();
    proposal["method"] = json!(method);
    proposal["revision"] = picked["revision"].clone();
    if !layout && let Some(expected) = &confirmation {
        proposal["change"] = expected["change"].clone();
    }
    // Check the ability to verify the result before spending the offer.
    let mut receipt = json!({"method":"outcome","proposal":"string","revision":picked["revision"]});
    for request in [&proposal, &receipt, &query] {
        advertised(&description, request)?;
    }
    let ack = reply(send(proposal))?;
    if ack["proposed"] != true || ack["revision"] != picked["revision"] {
        return Err(Error::Invalid("proposal acknowledgement"));
    }
    receipt["proposal"] = json!(field(&ack, "proposal")?);
    Ok(Proposal {
        description,
        status,
        picked,
        explanation,
        ack,
        receipt,
        query,
        confirmation,
    })
}

impl Proposal {
    fn check_receipt(
        &self,
        mut send: impl FnMut(Value) -> Value,
    ) -> Result<(Value, Option<Value>), Error> {
        let result = reply(send(self.receipt.clone()))?;
        if result["proposal"] != self.receipt["proposal"]
            || result["revision"] != self.receipt["revision"]
        {
            return Err(Error::Stale);
        }
        let state = field(&result, "state")?;
        let written = result["written"]
            .as_bool()
            .ok_or(Error::Invalid("written"))?;
        if result["presentation"] != "unsupported"
            || !(result["draw"] == "unobserved"
                || (state == "loaded" && result["draw"] == "observed"))
        {
            return Err(Error::Invalid("draw or presentation"));
        }
        match state {
            "queued" | "denied" | "conflict" if !written => {},
            "written" | "load_failed" if written => {},
            "superseded" => {},
            "loaded" if written => {
                let revision = field(&result, "loaded_revision")?;
                if self.receipt["revision"] == revision {
                    return Err(Error::Stale);
                }
                if result.get("confirmation") != self.confirmation.as_ref() {
                    return Err(Error::Invalid("confirmation"));
                }
                let live = reply(send(self.query.clone()))?;
                let same_pick = if self.query == json!({"method":"query"}) {
                    live["permission"] == "none" && live["scope"] == "picked_layout"
                } else {
                    query(&live)? == self.query
                };
                if live["revision"] != revision || !same_pick {
                    return Err(Error::Stale);
                }
                return Ok((result, Some(live)));
            },
            _ => return Err(Error::Invalid("outcome state")),
        }
        if result.get("confirmation").is_some() || !result["loaded_revision"].is_null() {
            return Err(Error::Invalid("premature confirmation"));
        }
        Ok((result, None))
    }

    /// Read once on the original connection. Refusal after queueing is a
    /// receipt state (`denied`, `conflict`, `superseded` or `load_failed`).
    /// Only `loaded` checks the live target and, for apply, its exact public
    /// confirmation. A draw observation still cannot establish presentation.
    pub fn outcome(&self, send: impl FnMut(Value) -> Value) -> Result<Value, Error> {
        self.check_receipt(send).map(|(result, _)| result)
    }

    /// Check the receipt and, when `loaded`, also fetch and validate `explain`
    /// on the newly loaded revision through the same public connection.
    pub fn check_outcome(
        &self,
        mut send: impl FnMut(Value) -> Value,
    ) -> Result<OutcomeStatus, Error> {
        let (result, live) = self.check_receipt(&mut send)?;
        let Some(live) = live else {
            return Ok(match field(&result, "state")? {
                "queued" | "written" => OutcomeStatus::Pending(result),
                _ => OutcomeStatus::Rejected(result),
            });
        };
        let revision = field(&result, "loaded_revision")?;
        let mut explain = if self.query == json!({"method":"query"}) {
            json!({})
        } else {
            self.query.clone()
        };
        explain["method"] = json!("explain");
        explain["revision"] = json!(revision);
        advertised(&self.description, &explain)?;
        let explanation = reply(send(explain))?;
        if !diagnosis::valid_explanation(&explanation) {
            return Err(Error::Invalid("explanation"));
        }
        Ok(OutcomeStatus::Loaded(LoadedVerification {
            outcome: result,
            live,
            explanation,
        }))
    }
}
