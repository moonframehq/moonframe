//! One private, host-picked width decision. A dedicated endpoint has no
//! action discovery, invocation, general inspection or approval methods.
mod review;
pub use review::LayoutJob;

use {
    crate::window_agent::{
        AgentClient, State, error,
        outcome::{self, Confirmation, Receipt, Reporter, Written},
        proposal::{
            module::{LocalPreview, LocalReview},
            threshold::{numeric_site, valid_intent},
        },
        transport::{self, Endpoint},
    },
    moonframe_core::{
        CaptureError, CaptureGrant, ComponentCapture, Data, MAX_SOURCE, Node, Workspace,
    },
    serde_json::{Value, json},
    std::{path::PathBuf, rc::Rc, sync::Arc},
};

/// The native host resolves a visible hit into this exact checked row.
/// A cloned row, even from an identical draw, cannot stand in for it.
pub struct LayoutPick<'a> {
    pub owner: &'a str,
    pub revision: &'a str,
    pub row: &'a Node,
}

/// Trust the complete component and all future uses. The feature name
/// and short host-authored intent must both be suitable for disclosure.
pub struct LayoutGrant {
    component: String,
    feature: String,
    from: u32,
    to: u32,
    before: String,
    after: String,
    intent: String,
    request: Option<String>,
    inverse: Option<(PathBuf, Rc<ComponentCapture>)>,
}

impl LayoutGrant {
    pub fn new(
        component: &str,
        source: &str,
        feature: &str,
        constant: &str,
        from: u32,
        to: u32,
        intent: &str,
    ) -> Result<Self, CaptureError> {
        let (_, range) = numeric_site(component, source, feature, constant, from)?;
        if from == to || to > 100_000 || !valid_intent(intent) {
            return Err(CaptureError::Unsupported);
        }
        let mut after = source.to_owned();
        after.replace_range(range, &to.to_string());
        if after.len() > MAX_SOURCE {
            return Err(CaptureError::Limit);
        }
        Ok(Self {
            component: component.into(),
            feature: feature.into(),
            from,
            to,
            before: source.into(),
            after,
            intent: intent.into(),
            request: None,
            inverse: None,
        })
    }

    /// Advertise one additional exact public request for this choice.
    /// Use trusted wording only. Neither the pick nor user content belongs
    /// here. The original intent remains the receipt's confirmation.
    pub fn with_request(mut self, request: &str) -> Result<Self, CaptureError> {
        if self.inverse.is_some() || self.request.is_some() || !valid_intent(request) {
            return Err(CaptureError::Unsupported);
        }
        self.request = Some(request.to_owned());
        Ok(self)
    }

    /// Clone an inverse undo grant so a host can preserve undo capability if an
    /// undo review is rejected, stale, or fails before publication. Returns
    /// `None` for forward apply grants.
    pub fn retry_undo(&self) -> Option<Self> {
        let (path, capture) = self.inverse.as_ref()?;
        Some(Self {
            component: self.component.clone(),
            feature: self.feature.clone(),
            from: self.from,
            to: self.to,
            before: self.before.clone(),
            after: self.after.clone(),
            intent: self.intent.clone(),
            request: self.request.clone(),
            inverse: Some((path.clone(), Rc::clone(capture))),
        })
    }

    fn method(&self) -> &'static str {
        if self.inverse.is_some() {
            "propose_site_undo"
        } else {
            "propose_site"
        }
    }

    fn describe(&self) -> Value {
        let method = self.method();
        let mut reply = json!({
            "version":1, "scope":"picked_layout", "action_permission":"none",
            "inspection_enabled":true,
            "requests":[{"method":"describe"},{"method":"status"},{"method":"picked"},
                        {"method":"explain","revision":"string"},{"method":"query"},
                        {"method":method,"revision":"string"}],
            "edit_site":{"method":method,"mode":"undo","field":"threshold","site":self.feature,"next":self.to},
        });
        Receipt::describe(&mut reply);
        if self.inverse.is_none() {
            reply["edit_site"]["mode"] = json!("apply");
            reply["edit_site"]["choices"] = json!(["threshold"]);
            reply["edit_site"]["intents"] = json!({"threshold":self.intent});
            if let Some(request) = &self.request {
                reply["edit_site"]["request"] = json!(request);
            }
            reply["outcome"]["confirmation"] =
                json!("Verify site, choice and intent after reload.");
        }
        reply
    }

    fn explain(&self, row: &Node) -> Result<Value, CaptureError> {
        let decision = row.public_layout().ok_or(CaptureError::Denied)?;
        let get = |key| decision.get(key).and_then(Data::as_str);
        let width = decision
            .get("width")
            .and_then(Data::as_f64)
            .ok_or(CaptureError::Denied)?;
        let shown = width >= f64::from(self.from);
        if row.semantic_action().is_some()
            || get("feature") != Some(self.feature.as_str())
            || !matches!(get("input"), Some("measured" | "prop"))
            || decision.get("minimum").and_then(Data::as_f64) != Some(f64::from(self.from))
            || decision.get("shown").and_then(Data::as_bool) != Some(shown)
            || shown == (width >= f64::from(self.to))
        {
            return Err(CaptureError::Denied);
        }
        // Explicit projection. Never forward declaration locations, messages,
        // the owner, or future additions to the node's layout report.
        Ok(json!({"version":1,"observed":{},"declared":{"layout":{
            "feature":self.feature,"width":width,"minimum":self.from,"shown":shown,
            "input":get("input"),"comparison":get("comparison")
        }}}))
    }
}

enum Stage {
    Offered,
    Queued(Reporter),
    Checking(Reporter, LocalReview, review::Target),
    Preview(Reporter, LocalPreview, review::Target),
    Approved(Reporter, review::Target),
    Written(Written, review::Target),
    Loaded(String),
    Closed,
}

struct Session {
    grant: LayoutGrant,
    path: PathBuf,
    row: Vec<usize>,
    consumers: Vec<(CaptureGrant<'static>, String)>,
    state: State,
    explanation: Value,
    receipt: Option<Receipt>,
    stage: Stage,
}

/// Window-local host adapter. Drop it to revoke the review. Send only
/// the returned AgentClient to the peer and the replay job to a worker.
pub struct LayoutSession {
    endpoint: Endpoint,
    session: Session,
}

impl LayoutSession {
    pub fn open(
        ws: &Workspace,
        pick: LayoutPick<'_>,
        grants: &[CaptureGrant<'static>],
        grant: LayoutGrant,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(Self, AgentClient), CaptureError> {
        let mut consumers =
            ws.component_consumers(&grant.component, pick.owner, pick.revision, grants)?;
        if consumers.len() > 16 {
            return Err(CaptureError::Limit);
        }
        let index = consumers
            .iter()
            .position(|(g, _)| g.owner == pick.owner)
            .ok_or(CaptureError::Denied)?;
        consumers.swap(0, index);
        let root = ws
            .slot(pick.owner)
            .and_then(|s| s.view())
            .ok_or(CaptureError::Missing)?;
        let mut row = Vec::new();
        if !locate(root, pick.row, &mut row) {
            return Err(CaptureError::Denied);
        }
        let explanation = grant.explain(pick.row)?;
        let draws = capture(ws, &consumers)?;
        let path = checked_path(ws, &grant.component, &grant.before, &draws)?;
        let (saved, permission) = draws.into_iter().next().ok_or(CaptureError::Missing)?;
        if let Some((original, prior)) = &grant.inverse {
            if original != &path || prior.owner() != pick.owner {
                return Err(CaptureError::Denied);
            }
            prior.check_owner(ws, permission)?;
        }
        let (mut endpoint, client) = transport::channel();
        endpoint.bind(wake);
        let session = Session {
            grant,
            path,
            row,
            consumers,
            state: State::Ready(Box::new(saved)),
            explanation,
            receipt: None,
            stage: Stage::Offered,
        };
        Ok((Self { endpoint, session }, client))
    }

    /// Decline a queued request or discard a failed replay. Dropping the
    /// reporter lets the original client observe a denial on this connection.
    pub fn reject(&mut self) {
        if matches!(
            self.session.stage,
            Stage::Queued(_) | Stage::Checking(..) | Stage::Preview(..)
        ) {
            self.session.stage = Stage::Closed;
        }
    }

    pub(in crate::window_agent) fn component(&self) -> &str {
        &self.session.grant.component
    }

    pub(in crate::window_agent) fn feature(&self) -> &str {
        &self.session.grant.feature
    }

    pub(in crate::window_agent) fn transition(&self) -> (u32, u32) {
        (self.session.grant.from, self.session.grant.to)
    }

    pub(in crate::window_agent) fn is_undo(&self) -> bool {
        self.session.grant.inverse.is_some()
    }

    pub(in crate::window_agent) fn before(&self) -> &str {
        &self.session.grant.before
    }

    /// Run on wake. No file access, worker waits or Luau evaluation.
    pub fn drain(&mut self, ws: &Workspace) {
        if self.endpoint.disconnected() {
            self.reject();
            return;
        }
        self.endpoint.drain(|input| {
            self.session
                .answer(ws, &input)
                .unwrap_or_else(|e| error(e.code()))
        });
    }
}

fn locate(node: &Node, picked: &Node, path: &mut Vec<usize>) -> bool {
    let Node::Stack(stack) = node else {
        return false;
    };
    if std::ptr::eq(node, picked) {
        return true;
    }
    for (index, child) in stack.children.iter().enumerate() {
        path.push(index);
        if locate(child, picked, path) {
            return true;
        }
        path.pop();
    }
    false
}

type Draw = (ComponentCapture, CaptureGrant<'static>);

fn capture(
    ws: &Workspace,
    consumers: &[(CaptureGrant<'static>, String)],
) -> Result<Vec<Draw>, CaptureError> {
    consumers
        .iter()
        .map(|(grant, revision)| Ok((ws.capture_component(grant.owner, revision, *grant)?, *grant)))
        .collect()
}

fn checked_path(
    ws: &Workspace,
    component: &str,
    source: &str,
    draws: &[Draw],
) -> Result<PathBuf, CaptureError> {
    let evidence: Vec<_> = draws.iter().map(|(draw, grant)| (draw, *grant)).collect();
    ws.checked_component_path(component, source, &evidence)
        .map(PathBuf::from)
}

impl Session {
    fn current(&self, ws: &Workspace) -> Result<(), CaptureError> {
        for (grant, rev) in &self.consumers {
            if ws.component_revision(grant.owner, *grant)? != *rev {
                return Err(CaptureError::Stale);
            }
        }
        Ok(())
    }

    fn answer(&mut self, ws: &Workspace, input: &Value) -> Result<Value, CaptureError> {
        let (picked, revision) = self.consumers.first().ok_or(CaptureError::Missing)?;
        if outcome::valid(input) {
            return Ok(self.receipt.as_mut().ok_or(CaptureError::Denied)?.read(
                ws,
                *picked,
                &self.state,
                input,
            ));
        }
        let fields = input.as_object().ok_or(CaptureError::Denied)?;
        let method = input["method"].as_str().ok_or(CaptureError::Denied)?;
        if method == "query"
            && fields.len() == 1
            && let Stage::Loaded(loaded) = &self.stage
        {
            if ws.component_revision(picked.owner, *picked)? != *loaded {
                return Err(CaptureError::Stale);
            }
            return Ok(json!({"scope":"picked_layout","permission":"none","revision":loaded}));
        }
        self.current(ws)?;
        match (method, fields.len()) {
            ("describe", 1) => Ok(self.grant.describe()),
            ("status", 1) => Ok(json!({"state":"ready","current":true,"revision":revision})),
            ("picked" | "query", 1) => {
                Ok(json!({"scope":"picked_layout","permission":"none","revision":revision}))
            },
            ("explain", 2) if input["revision"] == *revision => Ok(self.explanation.clone()),
            (op, 2) if op == self.grant.method() && matches!(self.stage, Stage::Offered) => {
                if input["revision"] != *revision {
                    return Err(CaptureError::Stale);
                }
                // A new consumer need not change any of the original draws.
                let grants: Vec<_> = self.consumers.iter().map(|(grant, _)| *grant).collect();
                let current =
                    ws.component_consumers(&self.grant.component, picked.owner, revision, &grants)?;
                if current.len() != self.consumers.len() {
                    return Err(CaptureError::Stale);
                }
                let confirmation = self.grant.inverse.is_none().then(|| Confirmation {
                    site: self.grant.feature.clone(),
                    change: "threshold".into(),
                    intent: self.grant.intent.clone(),
                });
                let (receipt, reporter) = Receipt::new(
                    revision,
                    &self.grant.before,
                    &self.grant.after,
                    confirmation,
                );
                let ack = receipt.ack();
                self.receipt = Some(receipt);
                self.stage = Stage::Queued(reporter);
                Ok(ack)
            },
            _ => Err(CaptureError::Denied),
        }
    }
}
