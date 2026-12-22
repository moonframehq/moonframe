//! Host-defined, manifest-gated calls from sandboxed providers.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

/// Identity supplied by the loader, never by guest arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub provider: String,
    pub folder: PathBuf,
    pub root: PathBuf,
    pub namespace: Option<String>,
    pub capabilities: Vec<String>,
}

pub trait HostCapability: Send + Sync + 'static {
    fn call(&self, caller: &Caller, method: &str, args: &str) -> Result<String, String>;
}

#[cfg(feature = "tokio")]
pub trait AsyncHostCapability: Send + Sync + 'static {
    fn call(
        &self,
        caller: &Caller,
        method: &str,
        args: &str,
    ) -> impl Future<Output = Result<String, String>> + Send;
}

/// Host-call limits are independent of the guest's Wasm fuel.
#[derive(Clone, Copy, Debug)]
pub struct HostCallLimits {
    pub max_bytes: usize,
    pub timeout: Duration,
    /// Bounds outstanding synchronous calls, including ones that timed out.
    pub max_in_flight: usize,
}

impl Default for HostCallLimits {
    fn default() -> Self {
        Self {
            max_bytes: 1024 * 1024,
            timeout: Duration::from_secs(5),
            max_in_flight: 32,
        }
    }
}

/// The capabilities Moonframe itself gives providers, under `moonframe.`:
/// a provider.toml may list them in any app, and an app cannot take their
/// names.
pub const MOONFRAME_CAPABILITIES: &[&str] = &[
    // keep-sorted start
    "moonframe.page",
    "moonframe.view",
    // keep-sorted end
];

/// Private per-load dispatch identity for a running provider instance.
/// Never exposed on public [`Caller`] or supplied by guest arguments.
#[derive(Clone)]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) struct DispatchContext {
    pub(crate) epoch: u64,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) alive: Arc<AtomicBool>,
    pub(crate) inbox: mpsc::Sender<crate::Message>,
}

impl DispatchContext {
    pub(crate) fn is_active(&self) -> bool {
        !self.stop.load(Ordering::Acquire) && self.alive.load(Ordering::Acquire)
    }
}

#[derive(Clone, Default)]
pub struct Capabilities {
    handlers: BTreeMap<String, Registered>,
    detach_hooks: Vec<DetachHook>,
    pub limits: HostCallLimits,
    active: Arc<AtomicUsize>,
}

type Handler = Arc<
    dyn Fn(&Caller, Option<&DispatchContext>, &str, &str, Duration) -> Result<String, String>
        + Send
        + Sync,
>;
type DetachHook = Arc<dyn Fn(u64) + Send + Sync>;

/// A capability's handler, and the bounds its calls have when not the
/// host's [`HostCallLimits`].
#[derive(Clone)]
struct Registered {
    handler: Handler,
    bounds: Option<Bounds>,
}

/// How long one of a capability's calls may take and how large its answer
/// may be, when its work needs other bounds than the app's other calls
/// (a page that loads, a picture that comes back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub max_bytes: usize,
    pub timeout: Duration,
}

impl Capabilities {
    /// Registers a namespaced capability, for example `acme.entities`.
    /// Unprefixed names and the `moonframe` namespace belong to the host.
    pub fn capability(&mut self, name: &str, cap: impl HostCapability) -> Result<(), String> {
        self.insert(
            name,
            Arc::new(move |caller, _, method, args, _| cap.call(caller, method, args)),
        )
    }

    /// Registers one of Moonframe's own capabilities, one of
    /// [`MOONFRAME_CAPABILITIES`], with the bounds its calls have.
    pub fn moonframe(
        &mut self,
        name: &str,
        cap: impl HostCapability,
        bounds: Bounds,
    ) -> Result<(), String> {
        if !MOONFRAME_CAPABILITIES.contains(&name) {
            return Err(format!("`{name}` is not one of Moonframe's capabilities"));
        }
        self.register(name, Registered {
            handler: Arc::new(move |caller, _, method, args, _| cap.call(caller, method, args)),
            bounds: Some(bounds),
        })
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn register_scoped_pair(
        &mut self,
        first: (&str, Handler, Bounds),
        second: (&str, Handler, Bounds),
        detach: DetachHook,
    ) -> Result<(), String> {
        for name in [first.0, second.0] {
            if !valid_name(name) {
                return Err(format!(
                    "capability `{name}` needs a non-reserved namespace, e.g. acme.entities"
                ));
            }
            if self.handlers.contains_key(name) {
                return Err(format!("capability `{name}` is already registered"));
            }
        }
        self.handlers.insert(first.0.to_owned(), Registered {
            handler: first.1,
            bounds: Some(first.2),
        });
        self.handlers.insert(second.0.to_owned(), Registered {
            handler: second.1,
            bounds: Some(second.2),
        });
        self.detach_hooks.push(detach);
        Ok(())
    }

    /// Notifies scoped host capabilities that the loaded provider instance for
    /// `epoch` has stopped or unloaded.
    pub(crate) fn detach_instance(&self, epoch: u64) {
        for hook in &self.detach_hooks {
            hook(epoch);
        }
    }

    fn insert(&mut self, name: &str, handler: Handler) -> Result<(), String> {
        if !valid_name(name) {
            return Err(format!(
                "capability `{name}` needs a non-reserved namespace, e.g. acme.entities"
            ));
        }
        self.register(name, Registered {
            handler,
            bounds: None,
        })
    }

    fn register(&mut self, name: &str, registered: Registered) -> Result<(), String> {
        if self.handlers.contains_key(name) {
            return Err(format!("capability `{name}` is already registered"));
        }
        self.handlers.insert(name.to_owned(), registered);
        Ok(())
    }

    #[cfg(feature = "tokio")]
    pub fn capability_async(
        &mut self,
        name: &str,
        cap: impl AsyncHostCapability,
    ) -> Result<(), String> {
        self.insert(
            name,
            Arc::new(move |caller, _, method, args, timeout| {
                crate::runtime().block_on(async {
                    tokio::time::timeout(timeout, cap.call(caller, method, args))
                        .await
                        .map_err(|_| "host-call timed out".to_owned())?
                })
            }),
        )
    }

    /// Whether a provider may list `name`: [`crate::BUILTIN`], Moonframe's own
    /// (known to every check, even one without the app's registry), and
    /// those registered here.
    pub fn contains(&self, name: &str) -> bool {
        crate::BUILTIN.contains(&name)
            || MOONFRAME_CAPABILITIES.contains(&name)
            || self.handlers.contains_key(name)
    }

    /// Dispatch used by tests and callers without per-instance context.
    #[cfg(test)]
    pub(crate) fn call(
        &self,
        caller: &Caller,
        busy: &Arc<AtomicBool>,
        capability: &str,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        self.call_with_context(caller, None, busy, capability, method, args)
    }

    /// Dispatch used by the Wasm import and portable native adapter. Each
    /// instance has its own `busy` flag and private [`DispatchContext`], so a
    /// timed-out guest cannot keep spawning host work.
    pub(crate) fn call_with_context(
        &self,
        caller: &Caller,
        dispatch: Option<&DispatchContext>,
        busy: &Arc<AtomicBool>,
        capability: &str,
        method: &str,
        args: &str,
    ) -> Result<String, String> {
        if !caller.capabilities.iter().any(|name| name == capability) {
            return Err(format!("undeclared capability `{capability}`"));
        }
        let Registered { handler, bounds } = self
            .handlers
            .get(capability)
            .cloned()
            .ok_or_else(|| format!("unknown host capability `{capability}`"))?;
        let mut limits = self.limits;
        if let Some(bounds) = bounds {
            limits.max_bytes = bounds.max_bytes;
            limits.timeout = bounds.timeout;
        }
        if args.len() > limits.max_bytes || method.len() > limits.max_bytes {
            return Err(format!(
                "host-call arguments exceed {} bytes",
                limits.max_bytes
            ));
        }
        serde_json::from_str::<serde_json::Value>(args)
            .map_err(|e| format!("host-call arguments are not JSON: {e}"))?;
        if busy.swap(true, Ordering::AcqRel) {
            return Err("previous host call is still running".into());
        }
        let count = self
            .active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.limits.max_in_flight).then_some(n + 1)
            });
        if count.is_err() {
            busy.store(false, Ordering::Release);
            return Err("too many host calls in flight".into());
        }
        let permit = Permit {
            active: self.active.clone(),
            busy: busy.clone(),
        };
        let (caller, dispatch, method, args) = (
            caller.clone(),
            dispatch.cloned(),
            method.to_owned(),
            args.to_owned(),
        );
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("host-capability".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handler(&caller, dispatch.as_ref(), &method, &args, limits.timeout)
                }))
                .unwrap_or_else(|_| Err("host capability panicked".into()));
                let result = match result {
                    Ok(text) if text.len() > limits.max_bytes => Err(format!(
                        "host-call result exceeds {} bytes",
                        limits.max_bytes
                    )),
                    Ok(text) => serde_json::from_str::<serde_json::Value>(&text)
                        .map(|_| text)
                        .map_err(|e| format!("host-call result is not JSON: {e}")),
                    Err(text) if text.len() > limits.max_bytes => {
                        Err("host-call error exceeds size limit".into())
                    },
                    Err(text) => Err(text),
                };
                drop(permit);
                let _ = send.send(result);
            })
            .map_err(|e| format!("cannot start host call: {e}"))?;
        receive.recv_timeout(limits.timeout).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => "host-call timed out".to_owned(),
            mpsc::RecvTimeoutError::Disconnected => "host-call worker stopped".to_owned(),
        })?
    }
}

struct Permit {
    active: Arc<AtomicUsize>,
    busy: Arc<AtomicBool>,
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
        self.busy.store(false, Ordering::Release);
    }
}

fn valid_name(name: &str) -> bool {
    name.len() <= 128
        && name.contains('.')
        && !name.starts_with("moonframe.")
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
        })
}

pub(crate) const DESKTOP_EVENT_KEY: &str = "desktop_event";
pub(crate) const DESKTOP_OBJECTS: &str = "desktop.objects";
pub(crate) const DESKTOP_ACTIONS: &str = "desktop.actions";

struct DesktopEventInner {
    epoch: u64,
    active: Arc<dyn Fn() -> bool + Send + Sync>,
    _permit: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// Internal verification and backpressure tag for host-only `desktop_event`
/// queue notifications. Never serialized or constructible from mods.
#[derive(Clone)]
pub(crate) struct DesktopEventTag(Arc<DesktopEventInner>);

impl std::fmt::Debug for DesktopEventTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopEventTag")
            .field("epoch", &self.0.epoch)
            .finish()
    }
}

impl DesktopEventTag {
    #[cfg(feature = "desktop")]
    pub(crate) fn new(
        epoch: u64,
        active: Arc<dyn Fn() -> bool + Send + Sync>,
        permit: Option<Arc<dyn std::any::Any + Send + Sync>>,
    ) -> Self {
        Self(Arc::new(DesktopEventInner {
            epoch,
            active,
            _permit: permit,
        }))
    }

    pub(crate) fn matches(&self, epoch: u64) -> bool {
        self.0.epoch == epoch && (self.0.active)()
    }
}

pub(crate) fn has_desktop_event_key(message: &crate::Message) -> bool {
    matches!(&message.data, moonframe_core::Data::Map(fields) if fields.contains_key(DESKTOP_EVENT_KEY))
}

/// Whether `message`, from a mod, looks like a host `desktop_event`:
/// a provider declaring `desktop.actions` never receives it.
pub(crate) fn forged_desktop_event(message: &crate::Message) -> bool {
    !message.from.is_empty() && has_desktop_event_key(message)
}

/// Whether a host-originated `desktop_event` lacks a live matching epoch tag.
pub(crate) fn stale_desktop_event(message: &crate::Message, epoch: u64) -> bool {
    message.from.is_empty()
        && has_desktop_event_key(message)
        && !message
            .desktop_event
            .as_ref()
            .is_some_and(|tag| tag.matches(epoch))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
