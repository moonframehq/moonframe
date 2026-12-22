//! One opt-in semantic cursor for the picked instance. Only the workspace
//! resolves a public action and id to a local click.
// keep-sorted start
mod causal;
mod prefix;
mod timeline;
// keep-sorted end
pub use {
    prefix::{PrefixMode, SiteMode},
    timeline::attach_timeline,
};

use {
    crate::{
        to_json,
        window_agent::{State, WindowAgent, error, proposal::Proposals, transport::Replay},
    },
    moonframe_core::{
        ActionPermission, ActionScope, ActionSubscription, CaptureGrant, ComponentCapture,
        SemanticAction, Workspace,
    },
    serde_json::{Value, json},
};

/// Shared discovery metadata for hosts offering the public projection.
/// The action grant is independent of any capture or edit permission.
pub fn projection_description(permission: ActionPermission) -> Value {
    // Every v1 field is required, including a null parent at the root.
    let object = |properties: Value| {
        let required = properties
            .as_object()
            .map(|fields| fields.keys().collect::<Vec<_>>());
        json!({"type": "object", "required": required, "properties": properties})
    };
    let item = object(json!({
        "action": {"type": "string"},
        "id": {"type": "string"},
        "role": {"type": "string"},
        "parent": {"type": ["integer", "null"], "minimum": 0,
            "description": "Zero-based index of the nearest public ancestor in actions, or null."},
        "selected": {"type": "boolean"},
        "disabled": {"type": "boolean"},
        "supported": {"type": "boolean"},
        "ambiguous": {"type": "boolean"},
        "available": {"type": "boolean"}
    }));
    json!({
        "version": 1,
        "permission": permission.as_str(),
        "requires": "read or operate, authorized owner (ready pick on a window) and current revision from actions",
        "coverage": "Built public controls for this owner in catalog order. Visibility is unknown.",
        "availability": "Available means supported, enabled and unambiguous. Dispatch still requires operate and a current revision.",
        "schema": object(json!({
            "version": {"const": 1},
            "owner": {"type": "string"},
            "revision": {"type": "string"},
            "permission": {"enum": ["read", "operate"]},
            "coverage": {"const": "built"},
            "actions": {"type": "array", "items": item}
        }))
    })
}

pub(super) struct Actions {
    permission: ActionPermission,
    discover: bool,
    inspect: bool,
    causal: bool,
    layout: Option<causal::AttachedLayout>,
    guard_input: Option<(SemanticAction, String)>,
    watch: Option<ActionSubscription>,
    offer: Option<Box<prefix::Offer>>,
    pub(super) receipt: Option<crate::window_agent::outcome::Receipt>,
}

impl WindowAgent {
    // Builder order is immaterial. An offer alone grants no action reads.
    // Both proposal paths require independent discovery and inspection.
    pub(super) fn prepare_actions(&mut self) {
        self.actions = self.actions.take().filter(|a| a.discover || a.inspect);
        if let Some(actions) = &mut self.actions {
            if actions.discover && actions.inspect {
                return;
            }
            actions.offer = None;
        }
        self.proposals = None;
    }

    /// Authorize the picked owner's public controls before installation.
    /// This discloses the owner key, public semantic identifiers and
    /// which public control was picked while its draw remains current.
    /// Choose owners with shareable identifiers only. Operate includes read
    /// and can run the control's normal live effects.
    #[must_use]
    pub fn with_actions(mut self, permission: ActionPermission) -> Self {
        if matches!(*self.state.borrow(), State::New) {
            let actions = self.actions.get_or_insert_with(Default::default);
            actions.permission = permission;
            actions.discover = true;
        }
        self
    }

    /// Authorize redacted explanations and reads for a known owner.
    /// Only [Self::with_actions] permits discovering the owner itself.
    #[must_use]
    pub fn with_inspection(mut self) -> Self {
        if matches!(*self.state.borrow(), State::New) {
            self.actions.get_or_insert_with(Default::default).inspect = true;
        }
        self
    }

    /// Permit one named boolean argument on the exact picked action, only
    /// for its initial draw. The host chooses both values before installation.
    /// This does not grant inspection or change the client's request shape.
    #[must_use]
    pub fn with_guard_input(mut self, target: SemanticAction, name: &str) -> Self {
        if matches!(*self.state.borrow(), State::New) {
            self.actions
                .get_or_insert_with(Default::default)
                .guard_input = Some((target, name.to_owned()));
        }
        self
    }
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            permission: ActionPermission::Read,
            discover: false,
            inspect: false,
            causal: false,
            layout: None,
            guard_input: None,
            watch: None,
            offer: None,
            receipt: None,
        }
    }
}

// Keep the wire shapes closed, including on the direct submit path.
pub(super) struct Request<'a> {
    method: &'a str,
    owner: Option<&'a str>,
    target: Option<(&'a str, &'a str)>,
    revision: Option<&'a str>,
    change: Option<&'a str>,
}

impl<'a> Request<'a> {
    pub(super) fn parse(input: &'a Value) -> Option<Self> {
        let fields = input.as_object()?;
        let string = |key: &str| fields.get(key)?.as_str();
        let method = string("method")?;
        let owner = string("owner");
        let revision = string("revision");
        let change = if method == prefix::APPLY {
            string("prefix")
        } else {
            string("change")
        };
        let target = match (method, fields.len(), owner, revision, change) {
            ("actions" | "picked", 1, None, None, None)
            | ("actions" | "changes" | "unsubscribe", 2, Some(_), None, None)
            | ("projection", 3, Some(_), Some(_), None) => None,
            ("query", 4, Some(_), None, None)
            | (
                "invoke" | "explain" | "subscribe" | prefix::UNDO | prefix::SITE_UNDO,
                5,
                Some(_),
                Some(_),
                None,
            )
            | ("propose" | prefix::APPLY | prefix::SITE, 6, Some(_), Some(_), Some(_)) => {
                Some((string("action")?, string("id")?))
            },
            _ => return None,
        };
        Some(Self {
            method,
            owner,
            target,
            revision,
            change,
        })
    }
}

impl Actions {
    pub(super) fn can_discover(&self) -> bool {
        self.discover
    }

    pub(super) fn release(&mut self) {
        self.layout = None;
        self.guard_input = None;
        self.watch = None;
        self.receipt = None;
        self.offer = None;
    }

    pub(super) fn describe(&self, reply: &mut Value, proposals: bool) {
        reply["action_permission"] = json!(self.permission.as_str());
        reply["inspection_enabled"] = json!(self.inspect);
        if self.causal {
            reply["causal_inspection"] = json!(true);
        }
        reply["projection"] = projection_description(self.permission);
        if self.offer.is_some() || self.receipt.is_some() {
            crate::window_agent::outcome::Receipt::describe(reply);
        }
        if let Some(offer) = &self.offer {
            offer.describe(reply);
        }
        if self.discover {
            reply["picked"] = json!({
                "requires": "action discovery and a ready pick on its original draw",
                "returns": "query snapshot with owner, revision, permission, item.action and item.id",
                "missing": "No public control was picked.",
                "stale": "Start a new pick session after a draw change."
            });
        }
        if let Some(requests) = reply["requests"].as_array_mut() {
            if self.discover {
                requests.push(json!({"method":"actions"}));
                requests.push(json!({"method":"picked"}));
            }
            for method in ["actions", "changes", "unsubscribe"] {
                requests.push(json!({"method":method,"owner":"string"}));
            }
            requests.push(json!({"method":"projection","owner":"string","revision":"string"}));
            let query = json!({"method":"query","owner":"string","action":"string","id":"string"});
            requests.push(query);
            let mut guarded = |method: &str| {
                requests.push(json!({"method":method,"owner":"string","action":"string","id":"string","revision":"string"}));
            };
            guarded("subscribe");
            if self.permission == ActionPermission::Operate {
                guarded("invoke");
            }
            if self.inspect {
                guarded("explain");
                if self.discover && proposals {
                    requests.push(json!({"method":"propose","owner":"string","action":"string","id":"string","revision":"string","change":"string"}));
                }
            }
        }
    }

    fn scope(&self) -> ActionScope<'static> {
        ActionScope {
            namespace: None,
            permission: self.permission,
        }
    }

    pub(super) fn request(
        &mut self,
        ws: &mut Workspace,
        grant: CaptureGrant<'_>,
        state: &State,
        request: Request<'_>,
        proposals: Option<&mut Proposals>,
        replay: Replay,
    ) -> Value {
        let Request {
            owner,
            method,
            target,
            revision,
            change,
        } = request;
        if matches!(
            method,
            prefix::APPLY | prefix::UNDO | prefix::SITE | prefix::SITE_UNDO
        ) && !self
            .offer
            .as_ref()
            .is_some_and(|offer| offer.method() == method)
        {
            return error("unauthorized");
        }
        if method == "propose" && proposals.is_none() {
            return error("unauthorized");
        }
        if owner.is_none() && !self.discover {
            return error("unauthorized");
        }
        let State::Ready(saved) = state else {
            return error("no_capture");
        };
        // The request can assert a key, never select a workspace target.
        if owner.is_some_and(|key| key != grant.owner)
            || (method == "invoke" && self.permission != ActionPermission::Operate)
        {
            return error("unauthorized");
        }
        let owner = grant.owner;
        if method == "explain" && !self.inspect {
            return error("inspection_disabled");
        }
        if method == "unsubscribe" {
            return if self.watch.take().is_some() {
                json!({"unsubscribed":true})
            } else {
                error("not_subscribed")
            };
        }
        if method == "changes" {
            if self.watch.is_none() {
                return error("not_subscribed");
            }
            return json!({"changes":self.observe(ws, grant, saved)});
        }
        if let Err(reason) = saved.check_owner(ws, grant) {
            return error(reason.code());
        }
        let scope = self.scope();
        let target = target.map(|(action, id)| SemanticAction {
            action: action.into(),
            id: id.into(),
        });
        match (method, target, revision) {
            (
                prefix::APPLY | prefix::UNDO | prefix::SITE | prefix::SITE_UNDO,
                Some(target),
                Some(revision),
            ) => self.request_site(ws, grant, saved, &target, revision, change),
            ("picked", None, None) => {
                // A filter can remove the original target. Expire the pick
                // before looking it up, even if the same ID still exists.
                match ws.component_revision(owner, grant) {
                    Err(reason) => return error(reason.code()),
                    Ok(current) if current != saved.revision() => return error("stale"),
                    Ok(_) => {},
                }
                let Some(target) = saved.picked_action() else {
                    return error("missing");
                };
                ws.query_action(owner, scope, target)
                    .map(|snapshot| to_json(&snapshot.data()))
                    .unwrap_or_else(|reason| error(reason.code()))
            },
            ("actions", None, None) => ws
                .view_actions(owner, scope)
                .map(|catalog| to_json(&catalog.data()))
                .unwrap_or_else(|reason| error(reason.code())),
            ("projection", None, Some(revision)) => ws
                .semantic_projection(owner, scope, revision)
                .map(|data| to_json(&data))
                .unwrap_or_else(|reason| error(reason.code())),
            ("query", Some(target), None) => ws
                .query_action(owner, scope, &target)
                .map(|snapshot| to_json(&snapshot.data()))
                .unwrap_or_else(|reason| error(reason.code())),
            ("explain" | "propose", Some(target), Some(revision)) => {
                let snapshot = match ws.query_action(owner, scope, &target) {
                    Err(reason) => return error(reason.code()),
                    Ok(snapshot) if snapshot.revision != revision => return error("stale"),
                    Ok(snapshot) => snapshot,
                };
                let permitted_input = if method == "explain"
                    && revision == saved.revision()
                    && saved.picked_action() == Some(&target)
                    && let Some((allowed, name)) = &self.guard_input
                    && *allowed == target
                {
                    Some(name.as_str())
                } else {
                    None
                };
                let attached_layout = if method == "explain" {
                    self.layout
                        .as_ref()
                        .filter(|attached| attached.matches(revision, &target))
                        .map(causal::AttachedLayout::observation)
                } else {
                    None
                };
                let mut report =
                    if method == "explain" && (self.causal || attached_layout.is_some()) {
                        match causal::explain_json(
                            ws,
                            owner,
                            scope,
                            &target,
                            revision,
                            permitted_input,
                            attached_layout,
                        ) {
                            Ok(report) => report,
                            Err(reason) => return error(reason.code()),
                        }
                    } else if let Some(name) = permitted_input {
                        match ws.explain_action(owner, scope, &target, revision, Some(name)) {
                            Ok(data) => to_json(&data),
                            Err(reason) => return error(reason.code()),
                        }
                    } else {
                        let Ok(data) = ws.explain_row(owner, &target, false) else {
                            return error("unavailable");
                        };
                        to_json(&data)
                    };
                if method == "explain"
                    && self.causal
                    && let Err(reason) = attach_timeline(&mut report, ws, owner, scope, revision)
                {
                    return error(reason.code());
                }
                if let Some(proposals) = proposals
                    && revision == saved.revision()
                    && snapshot.item.supported
                    && snapshot.item.disabled
                    && proposals.offers(&target, &report)
                {
                    if let Some(change) = change {
                        return proposals.propose(ws, grant, saved, change, replay);
                    }
                    Proposals::describe(&mut report);
                } else if change.is_some() {
                    return error(if revision != saved.revision() {
                        "stale"
                    } else {
                        "denied"
                    });
                }
                report
            },
            ("subscribe", Some(target), Some(revision)) => {
                if self.watch.is_some() {
                    return error("already_subscribed");
                }
                match ws.subscribe_action(owner, scope, &target, revision) {
                    Ok((snapshot, watch)) => {
                        self.watch = Some(watch);
                        let mut reply = to_json(&snapshot.data());
                        reply["subscribed"] = json!(true);
                        reply
                    },
                    Err(reason) => error(reason.code()),
                }
            },
            ("invoke", Some(target), Some(revision)) => {
                if let Err(reason) = ws.invoke_action(owner, scope, &target, revision) {
                    return error(reason.code());
                }
                let mut reply = json!({"dispatched":true});
                let changes = self.observe(ws, grant, saved);
                if !changes.is_empty() {
                    reply["changes"] = Value::Array(changes);
                }
                reply
            },
            _ => error("invalid_request"),
        }
    }

    // Observe only on demand or after dispatch. Recheck the pick even for
    // changes caused by other input, including a remount between requests.
    fn observe(
        &mut self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        saved: &ComponentCapture,
    ) -> Vec<Value> {
        let scope = self.scope();
        let Some(watch) = &mut self.watch else {
            return vec![];
        };
        let result = saved
            .check_owner(ws, grant)
            .map_err(|reason| reason.code())
            .and_then(|()| watch.observe(ws, scope).map_err(|reason| reason.code()));
        match result {
            Ok(None) => vec![],
            Ok(Some(snapshot)) => vec![to_json(&snapshot.data())],
            Err(code) => {
                self.watch = None;
                vec![json!({"owner":grant.owner,"subscribed":false,"error":{"code":code}})]
            },
        }
    }
}
