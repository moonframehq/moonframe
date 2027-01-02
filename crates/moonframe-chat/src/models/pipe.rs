//! One private pipe per request. The client owns the process, protocol
//! version, bounded reads and writes, and the operation deadline.

use {
    super::*,
    sheprd_client::providers::{
        self, Error, Event, LocalAction, Operation, REQUEST_LIMIT, Request,
    },
    std::path::Path,
};

pub(super) fn request(message: &Value) -> Option<Request> {
    let mut body = message.as_object()?.clone();
    for key in ["ticket", "profile", "version", "remote", "authorize"] {
        body.remove(key);
    }
    if let Some(draft) = body.get_mut("draft") {
        let draft = draft.as_object_mut()?;
        // Luau encodes an empty sequence as an empty map.
        if draft
            .get("models")
            .is_some_and(|v| v.as_object().is_some_and(|m| m.is_empty()))
        {
            draft.remove("models");
        }
        if draft
            .get("endpoint")
            .and_then(Value::as_str)
            .is_some_and(|url| url.contains(['@', '?', '#']))
        {
            return None;
        }
    }
    // Consent belongs to the guarded page, separate from the service wire.
    // Only explicit IDs are forwarded. The service owns revision checks
    // and revalidates the entire route against the current accounts.
    let confirmed = body.remove("confirmed").and_then(|v| v.as_bool()) == Some(true);
    let operation: Operation = serde_json::from_value(Value::Object(body)).ok()?;
    match &operation {
        Operation::Import {
            consent,
            audience,
            source,
            ..
        } if !consent
            || !confirmed
            || !audience.starts_with("https://")
            || audience.contains(['@', '?', '#'])
            || source.is_empty() =>
        {
            return None;
        },
        Operation::Auxiliary {
            role,
            choice,
            consent,
            ..
        } if !matches!(role.as_str(), "vision" | "compaction" | "titles")
            || choice
                .as_ref()
                .is_some_and(|id| id.is_empty() || !consent || !confirmed) =>
        {
            return None;
        },
        Operation::Detect {
            billable: false, ..
        } => return None,
        Operation::Local {
            action:
                LocalAction::Search { consent: false, .. }
                | LocalAction::Download { consent: false, .. }
                | LocalAction::Remove { consent: false, .. },
            ..
        } => return None,
        Operation::OauthManual { draft, .. } if draft.kind != "openai-codex" => return None,
        Operation::Tune { choice, tuning, .. } => {
            let routes = &tuning.fallbacks;
            if (!routes.is_empty() && !confirmed) || routes.len() > providers::MAX_FALLBACKS {
                return None;
            }
            for (index, target) in routes.iter().enumerate() {
                if target.is_empty() || target == choice || routes[..index].contains(target) {
                    return None;
                }
            }
            match tuning.stream_transport.as_deref() {
                None | Some("sse") => {},
                Some("websocket" | "auto") if tuning.wire_api.as_deref() == Some("responses") => {},
                _ => return None,
            }
        },
        _ => {},
    }
    Some(Request::new("simple", operation))
}

#[derive(Default)]
pub(super) struct Control {
    pub cancelled: AtomicBool,
    waiting: AtomicBool,
}

impl Control {
    pub(super) fn callback(&self, input: &str) -> bool {
        !input.trim().is_empty()
            && input.len() <= REQUEST_LIMIT
            && self.waiting.swap(false, Ordering::AcqRel)
    }
}

pub(super) enum Destination<'a> {
    Local(&'a Path),
    Remote(&'a remote::Session, bool),
}

pub(super) fn run(
    destination: Destination<'_>,
    input: &Request,
    control: &Control,
    callbacks: &mpsc::Receiver<String>,
    reply: impl Fn(Value),
) {
    let remote = matches!(destination, Destination::Remote(..));
    let manual = matches!(input.op, Operation::OauthManual { .. });
    let cancelled = &control.cancelled;
    let on_event = |event: Event| {
        if let Event::Login { url, .. } = &event {
            if !url.starts_with("https://") {
                cancelled.store(true, Ordering::Release);
                reply(json!({"event":"error","message":"Invalid sign-in link."}));
                return;
            }
            control.waiting.store(manual, Ordering::Release);
        }
        // A remote helper does not get to annotate persisted page state
        // with arbitrary provider text (including credentials).
        if remote && matches!(event, Event::Progress { .. }) {
            reply(json!({"event":"progress","message":"Working on the selected computer…"}));
            return;
        }
        reply(json!(event));
    };
    let result = match destination {
        Destination::Local(program) if manual => {
            providers::run_with_callback(program, input, cancelled, on_event, callbacks)
        },
        Destination::Local(program) => providers::run(program, input, cancelled, on_event),
        Destination::Remote(session, authorize) => session.connect(authorize).and_then(|grant| {
            let mut snapshot = if manual {
                grant.run_with_callback(input, cancelled, on_event, callbacks)
            } else {
                grant.run(input, cancelled, on_event)
            }?;
            if !session.verify() {
                return Err(Error::UntrustedHost);
            }
            snapshot.imports.clear();
            snapshot.supports_local = false;
            snapshot.local = None;
            Ok(snapshot)
        }),
    };
    control.waiting.store(false, Ordering::Release);
    let event = match result {
        Ok(snapshot) if snapshot.profile == "simple" => Event::Result { snapshot },
        Ok(_) => Event::Error {
            code: "scope".into(),
            message: "Provider profile mismatch.".into(),
        },
        Err(Error::Cancelled) if !cancelled.load(Ordering::Acquire) => Event::Error {
            code: "scope".into(),
            message: "The approved host changed. Choose the computer again.".into(),
        },
        Err(error @ (Error::UntrustedHost | Error::RemoteHandshake | Error::Ssh(_))) => {
            Event::Error {
                code: "scope".into(),
                message: error.to_string(),
            }
        },
        Err(Error::Cancelled) => return,
        Err(Error::Operation { .. }) if remote => Event::Error {
            code: "remote".into(),
            message: "The computer could not apply this change. Check the details and reload."
                .into(),
        },
        Err(Error::Operation { code, message }) => Event::Error { code, message },
        Err(error) => Event::Error {
            code: "helper".into(),
            message: error.to_string(),
        },
    };
    reply(json!(event));
}
