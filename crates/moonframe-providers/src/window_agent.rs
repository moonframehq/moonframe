//! A trusted host hands one agent the other end of a private connection.
//! The first Inspect Element pick decides the session. No front-window lookup,
//! global registry, provider capability or routing by client-supplied names.

// keep-sorted start
mod actions;
pub mod client;
mod edit;
mod host;
mod outcome;
pub mod proposal;
pub mod review;
mod transport;
// keep-sorted end

pub use {
    actions::{PrefixMode, SiteMode, attach_timeline, projection_description},
    edit::EditPermission,
    outcome::Loaded,
    transport::AgentClient,
};

use {
    crate::{to_json, window_agent::transport::Endpoint},
    moonframe_core::{CaptureError, CaptureGrant, CapturePicker, ComponentCapture, Workspace},
    serde_json::{Value, json},
    std::{
        cell::RefCell,
        rc::Rc,
        sync::{Arc, atomic::Ordering},
    },
};

/// UI half of one session, read-only by default. Keep this with the installed window.
/// Dropping the window discards the capture and closes the connection.
pub struct WindowAgent {
    endpoint: Endpoint,
    local: Option<Box<host::Local>>,
    actions: Option<Box<actions::Actions>>,
    edit: Option<Box<edit::Edit>>,
    proposals: Option<Box<proposal::Proposals>>,
    state: Rc<RefCell<State>>,
    owner: String,
    inputs: Vec<String>,
}

enum State {
    New,
    Waiting,
    Rejected(CaptureError),
    Ready(Box<ComponentCapture>),
    Released,
}

impl WindowAgent {
    /// The host authorizes the owner and its input names out of band. Give
    /// the client to a trusted worker. It never sees the private snapshot.
    pub fn new(grant: CaptureGrant<'_>) -> (Self, AgentClient) {
        let (endpoint, client) = transport::channel();
        let agent = Self {
            endpoint,
            local: None,
            actions: None,
            edit: None,
            proposals: None,
            state: Rc::new(RefCell::new(State::New)),
            owner: grant.owner.into(),
            inputs: grant.inputs.iter().map(|key| (*key).into()).collect(),
        };
        (agent, client)
    }

    /// Arm exactly one pick. Reinstalling cannot redirect the session.
    /// The waker schedules a call to [Self::drain_live] on this window's UI thread.
    pub fn install(&mut self, ws: &mut Workspace, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(local) = &mut self.local {
            local.install(wake);
            return;
        }
        if !matches!(*self.state.borrow(), State::New) || self.endpoint.disconnected() {
            return;
        }
        self.prepare_actions();
        self.state.replace(State::Waiting);
        let state = Rc::downgrade(&self.state);
        let connected = self.endpoint.connected_flag();
        let active = state.clone();
        let inputs = self.inputs.iter().map(String::as_str).collect::<Vec<_>>();
        let grant = CaptureGrant {
            owner: &self.owner,
            inputs: &inputs,
        };
        let picker = CapturePicker::new(grant, move |result| {
            if let Some(state) = state.upgrade() {
                state.replace(match result {
                    Ok(capture) => State::Ready(Box::new(capture)),
                    Err(error) => State::Rejected(error),
                });
            }
        })
        .while_active(move || connected.load(Ordering::Acquire) && active.strong_count() != 0);
        let picker = if self
            .actions
            .as_ref()
            .is_some_and(|actions| actions.can_discover())
        {
            picker.with_action()
        } else {
            picker
        };
        ws.arm_capture(picker);
        self.endpoint.bind(wake);
    }

    /// Handle one wake without running Luau or requesting a new frame.
    /// Use [Self::drain_live] for a window that supports edits or actions.
    pub fn drain(&mut self, ws: &Workspace) {
        if let Some(local) = &mut self.local {
            local.drain(ws);
            return;
        }
        if self.edit.is_some() || self.actions.is_some() {
            self.endpoint.drain(|_| error("live_window_required"));
            return;
        }
        if self.endpoint.disconnected() {
            self.state.replace(State::Released);
            self.endpoint.drain(|_| error("disconnected"));
            return;
        }
        self.endpoint.drain(|input| {
            let inputs = self.inputs.iter().map(String::as_str).collect::<Vec<_>>();
            let grant = CaptureGrant {
                owner: &self.owner,
                inputs: &inputs,
            };
            self.state.borrow_mut().request(ws, grant, &input)
        });
    }
}

fn error(code: &str) -> Value {
    json!({"error":{"code":code}})
}

impl State {
    fn request(&mut self, ws: &Workspace, grant: CaptureGrant<'_>, input: &Value) -> Value {
        let Some(fields) = input.as_object() else {
            return error("invalid_request");
        };
        let method = input.get("method").and_then(Value::as_str);
        match (
            method,
            fields.len(),
            input.get("revision").and_then(Value::as_str),
        ) {
            (Some("describe"), 1, None) => json!({
                "version":1, "permission":"read", "scope":"picked_owner",
                "requests":[{"method":"describe"},{"method":"status"},
                            {"method":"verify","revision":"string"},
                            {"method":"release","revision":"string"}]
            }),
            (Some("status"), 1, None) => match self {
                Self::New | Self::Waiting => json!({"state":"waiting"}),
                Self::Rejected(reason) => {
                    json!({"state":"rejected","error":{"code":reason.code()}})
                },
                Self::Released => json!({"state":"released"}),
                Self::Ready(saved) => json!({
                    "state":"ready","revision":saved.revision(),
                    "current":ws.component_revision(grant.owner,grant).as_deref()==Ok(saved.revision()),
                    "summary":to_json(&saved.summary())
                }),
            },
            (Some(op @ ("verify" | "release")), 2, Some(token)) => {
                let Self::Ready(saved) = self else {
                    return error("no_capture");
                };
                if saved.revision() != token {
                    return error("stale");
                }
                if op == "release" {
                    *self = Self::Released;
                    return json!({"released":true});
                }
                match saved.matches_live(ws, grant) {
                    Ok(matches) => json!({"matches":matches,"revision":token,
                        "current":ws.component_revision(grant.owner,grant).as_deref()==Ok(token)}),
                    Err(reason) => error(reason.code()),
                }
            },
            _ if actions::Request::parse(input).is_some() => error("unauthorized"),
            _ => error("invalid_request"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
