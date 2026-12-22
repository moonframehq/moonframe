//! Typed guest wrappers for the optional `desktop.objects` and `desktop.actions`
//! host capabilities over the unchanged WIT `host-call` import.
//!
//! All handles (`object`, `offer`, `op`, `subscription`) are opaque aliases
//! scoped to this loaded provider instance. Treat `desktop_event` notifications
//! arriving in [`crate::Provider::receive`] as hints and call [`status`] for
//! authoritative state.

mod wire;

use {
    crate::host::host_call_raw,
    serde_json::Value,
    std::fmt,
    wire::{
        decode_description, decode_envelope, decode_event, decode_offers, decode_snapshot,
        decode_unwatch, decode_watch, encode_request, valid_id,
    },
};

/// Manifest capability name for describing authorized desktop objects.
pub const OBJECTS_CAPABILITY: &str = "desktop.objects";
/// Manifest capability name for discovering, invoking and watching desktop actions.
pub const ACTIONS_CAPABILITY: &str = "desktop.actions";
/// Wire protocol version required on every desktop host-call.
pub const VERSION: u64 = 1;
/// Maximum control JSON payload size (64 KiB).
pub const CONTROL_LIMIT: usize = 64 * 1024;

/// A desktop capability call failure: either a typed domain code or a WIT
/// loader/transport failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Typed domain failure returned inside the v1 JSON envelope (`ok = false`).
    Code(String),
    /// Loader denial, unregistered capability, transport error, or invalid wire data.
    Host(String),
}

impl Error {
    /// The stable domain error code when this is a typed domain failure.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Code(code) => Some(code.as_str()),
            Self::Host(_) => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => f.write_str(code),
            Self::Host(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

/// Whether an offered command is currently enabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Enabled,
    Disabled,
}

impl Availability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
        }
    }
}

/// Operation lifecycle state reported by [`invoke`], [`status`], [`cancel`],
/// [`watch`] and [`DesktopEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationState {
    Accepted,
    Running,
    Completed,
    Failed,
    Cancelled,
    Unknown,
}

impl OperationState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unknown => "unknown",
        }
    }

    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

/// Permission-filtered description of an authorized object alias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub kind: String,
    pub label: String,
    pub representations: Vec<String>,
}

/// An eligible opaque command offer returned by [`discover`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub offer: String,
    pub title_key: String,
    pub availability: Availability,
    pub representation: Option<String>,
}

/// Current snapshot of an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub op: String,
    pub seq: u64,
    pub state: OperationState,
    pub code: Option<String>,
    pub progress: Option<u16>,
}

/// Active subscription handle and immediate snapshot returned by [`watch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub subscription: String,
    pub snapshot: Snapshot,
}

/// A host-originated `desktop_event` notification delivered to `receive`.
/// Treat as a hint and call [`status`] for authoritative state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEvent {
    pub subscription: String,
    pub op: String,
    pub seq: u64,
    pub state: OperationState,
    pub code: Option<String>,
    pub progress: Option<u16>,
}

/// Describes an authorized `object` alias (`desktop.objects` · `describe`).
pub fn describe(object: &str) -> Result<Description, Error> {
    check_id(object, "object")?;
    let value = call(OBJECTS_CAPABILITY, "describe", &[(
        "object",
        Value::from(object),
    )])?;
    decode_description(value)
}

/// Lists eligible opaque action offers for `object` (`desktop.actions` · `discover`).
pub fn discover(object: &str) -> Result<Vec<Offer>, Error> {
    check_id(object, "object")?;
    let value = call(ACTIONS_CAPABILITY, "discover", &[(
        "object",
        Value::from(object),
    )])?;
    decode_offers(value)
}

/// Invokes `offer` on `object` with idempotency token `request` (`desktop.actions` · `invoke`).
pub fn invoke(request: &str, offer: &str, object: &str) -> Result<Snapshot, Error> {
    check_id(request, "request")?;
    check_id(offer, "offer")?;
    check_id(object, "object")?;
    let value = call(ACTIONS_CAPABILITY, "invoke", &[
        ("request", Value::from(request)),
        ("offer", Value::from(offer)),
        ("object", Value::from(object)),
    ])?;
    decode_snapshot(value)
}

/// Queries the authoritative snapshot of `op` (`desktop.actions` · `status`).
pub fn status(op: &str) -> Result<Snapshot, Error> {
    check_id(op, "op")?;
    let value = call(ACTIONS_CAPABILITY, "status", &[("op", Value::from(op))])?;
    decode_snapshot(value)
}

/// Requests cancellation of `op` (`desktop.actions` · `cancel`).
pub fn cancel(op: &str) -> Result<Snapshot, Error> {
    check_id(op, "op")?;
    let value = call(ACTIONS_CAPABILITY, "cancel", &[("op", Value::from(op))])?;
    decode_snapshot(value)
}

/// Subscribes to host-originated `desktop_event` notifications for `op` after
/// sequence `after` (`desktop.actions` · `watch`).
pub fn watch(op: &str, after: u64) -> Result<Watch, Error> {
    check_id(op, "op")?;
    let value = call(ACTIONS_CAPABILITY, "watch", &[
        ("op", Value::from(op)),
        ("after", Value::from(after.to_string())),
    ])?;
    decode_watch(value)
}

/// Cancels a `subscription` returned by [`watch`] (`desktop.actions` · `unwatch`).
/// Returns whether an active subscription was closed.
pub fn unwatch(subscription: &str) -> Result<bool, Error> {
    check_id(subscription, "subscription")?;
    let value = call(ACTIONS_CAPABILITY, "unwatch", &[(
        "subscription",
        Value::from(subscription),
    )])?;
    decode_unwatch(value)
}

/// Parses a `{ "desktop_event": { ... } }` notification passed to `receive`.
/// Returns `Ok(None)` for ordinary messages that do not carry `desktop_event`.
pub fn parse_event(message: &Value) -> Result<Option<DesktopEvent>, Error> {
    decode_event(message)
}

fn check_id(value: &str, name: &str) -> Result<(), Error> {
    if !valid_id(value) {
        return Err(Error::Host(format!("invalid `{name}` identifier")));
    }
    Ok(())
}

fn call(capability: &str, method: &str, fields: &[(&str, Value)]) -> Result<Value, Error> {
    let args = encode_request(fields)?;
    let raw = host_call_raw(capability, method, &args).map_err(Error::Host)?;
    decode_envelope(&raw)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::native::{Host, enter},
        serde_json::json,
        std::{cell::RefCell, rc::Rc},
    };

    struct Scripted {
        calls: RefCell<Vec<(String, String, String)>>,
        reply: RefCell<Result<String, String>>,
    }

    impl Scripted {
        fn new(reply: Result<String, String>) -> Rc<Self> {
            Rc::new(Self {
                calls: RefCell::new(Vec::new()),
                reply: RefCell::new(reply),
            })
        }
    }

    impl Host for Scripted {
        fn log(&self, _: &str) {}

        fn system_load(&self) -> Result<String, String> {
            Err("unused".into())
        }

        fn host_call(&self, capability: &str, method: &str, args: &str) -> Result<String, String> {
            self.calls.borrow_mut().push((
                capability.to_owned(),
                method.to_owned(),
                args.to_owned(),
            ));
            self.reply.borrow().clone()
        }
    }

    #[test]
    fn typed_wrappers_roundtrip_v1_envelopes_and_decimal_counters() {
        let host = Scripted::new(Ok(
            r#"{"v":1,"ok":true,"value":{"kind":"audio","label":"Pacific.wav","representations":["audio/wav"]}}"#
                .into(),
        ));
        let desc = enter(host.clone(), || describe("obj-9")).unwrap();
        assert_eq!(desc.kind, "audio");
        assert_eq!(desc.label, "Pacific.wav");
        assert_eq!(desc.representations, ["audio/wav"]);
        {
            let calls = host.calls.borrow();
            let call = &calls[0];
            assert_eq!(call.0, OBJECTS_CAPABILITY);
            assert_eq!(call.1, "describe");
            assert_eq!(
                serde_json::from_str::<Value>(&call.2).unwrap(),
                json!({"v": 1, "object": "obj-9"})
            );
        }

        *host.reply.borrow_mut() = Ok(
            r#"{"v":1,"ok":true,"value":{"offers":[{"offer":"offer-2","title_key":"player.play","availability":"enabled","representation":"audio/wav"}]}}"#
                .into(),
        );
        let offers = enter(host.clone(), || discover("obj-9")).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].availability, Availability::Enabled);

        *host.reply.borrow_mut() =
            Ok(r#"{"v":1,"ok":true,"value":{"op":"op-4","seq":"1","state":"accepted"}}"#.into());
        let snap = enter(host.clone(), || invoke("req-7", "offer-2", "obj-9")).unwrap();
        assert_eq!(snap.op, "op-4");
        assert_eq!(snap.seq, 1);
        assert_eq!(snap.state, OperationState::Accepted);

        *host.reply.borrow_mut() = Ok(
            r#"{"v":1,"ok":true,"value":{"subscription":"sub-1","snapshot":{"op":"op-4","seq":"2","state":"running","progress":250}}}"#
                .into(),
        );
        let watched = enter(host.clone(), || watch("op-4", 1)).unwrap();
        assert_eq!(watched.subscription, "sub-1");
        assert_eq!(watched.snapshot.progress, Some(250));

        *host.reply.borrow_mut() = Ok(r#"{"v":1,"ok":true,"value":{"closed":true}}"#.into());
        assert!(enter(host.clone(), || unwatch("sub-1")).unwrap());
    }

    #[test]
    fn domain_errors_and_strict_wire_rejections_stay_distinct() {
        let host = Scripted::new(Ok(r#"{"v":1,"ok":false,"code":"stale"}"#.into()));
        let err = enter(host.clone(), || invoke("req-7", "offer-2", "obj-9")).unwrap_err();
        assert_eq!(err, Error::Code("stale".into()));
        assert_eq!(err.code(), Some("stale"));

        *host.reply.borrow_mut() = Err("undeclared capability `desktop.actions`".into());
        let err = enter(host.clone(), || status("op-4")).unwrap_err();
        assert!(matches!(err, Error::Host(ref msg) if msg.contains("undeclared")));

        for malformed in [
            r#"{"v":2,"ok":true,"value":{"closed":true}}"#.to_owned(),
            r#"{"v":1,"ok":true,"value":{"closed":true},"extra":1}"#.to_owned(),
            r#"{"v":1,"v":1,"ok":true,"value":{"closed":true}}"#.to_owned(),
            r#"{"v":1,"ok":true,"value":{"closed":true,"closed":false}}"#.to_owned(),
            format!(
                r#"{{"v":1,"ok":true,"value":{{"pad":"{}"}}}}"#,
                "x".repeat(CONTROL_LIMIT)
            ),
        ] {
            *host.reply.borrow_mut() = Ok(malformed);
            let err = enter(host.clone(), || unwatch("sub-1")).unwrap_err();
            assert!(
                matches!(err, Error::Host(_)),
                "expected host rejection: {err:?}"
            );
        }
    }

    #[test]
    fn parser_limit_accepts_large_offer_lists_and_rejects_over_node_limit() {
        // 450 offers (~54 KiB, ~2,255 JSON values) fits under 64 KiB and must decode cleanly.
        let mut offers_json = String::from(r#"{"v":1,"ok":true,"value":{"offers":["#);
        for i in 0..450 {
            if i > 0 {
                offers_json.push(',');
            }
            offers_json.push_str(&format!(
                r#"{{"offer":"offer-{i:04}","title_key":"t{i}","availability":"enabled","representation":"audio/wav"}}"#
            ));
        }
        offers_json.push_str("]}}");
        assert!(offers_json.len() <= CONTROL_LIMIT);
        let host = Scripted::new(Ok(offers_json));
        let offers = enter(host, || discover("obj-9")).unwrap();
        assert_eq!(offers.len(), 450);

        // Over MAX_NODES (8,200 values) under 64 KiB must be rejected.
        let mut reps_json = String::from(
            r#"{"v":1,"ok":true,"value":{"kind":"audio","label":"x","representations":["#,
        );
        for i in 0..8200 {
            if i > 0 {
                reps_json.push(',');
            }
            reps_json.push_str(r#""a""#);
        }
        reps_json.push_str("]}}");
        assert!(reps_json.len() <= CONTROL_LIMIT);
        let host = Scripted::new(Ok(reps_json));
        let err = enter(host, || describe("obj-9")).unwrap_err();
        assert!(
            matches!(err, Error::Host(_)),
            "expected node limit error: {err:?}"
        );
    }

    #[test]
    fn parse_event_reads_versioned_notifications_and_ignores_ordinary_messages() {
        assert_eq!(parse_event(&json!({"hello": "world"})).unwrap(), None);
        let event = parse_event(&json!({
            "desktop_event": {
                "v": 1,
                "subscription": "sub-1",
                "op": "op-4",
                "seq": "3",
                "state": "completed"
            }
        }))
        .unwrap()
        .unwrap();
        assert_eq!(event.subscription, "sub-1");
        assert_eq!(event.op, "op-4");
        assert_eq!(event.seq, 3);
        assert_eq!(event.state, OperationState::Completed);

        assert!(
            parse_event(&json!({
                "desktop_event": {
                    "v": 2,
                    "subscription": "sub-1",
                    "op": "op-4",
                    "seq": "3",
                    "state": "completed"
                }
            }))
            .is_err()
        );
    }
}
