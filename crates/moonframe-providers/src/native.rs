//! Native providers: Rust compiled into the app, for what needs the user's
//! own access and real libraries (git, forges, herdr-core) rather than a
//! script. A folder with `kind = "native"` runs the one the app registered
//! under the folder's name, so the app's folders still decide what runs and
//! a build without it says so.
//!
//! A native provider gets a [`Handle`] it may clone into its own threads: a
//! push that waits on a hardware key runs there while the provider keeps
//! answering. Besides publishing, it can send a message to a mod, which is
//! how actions answer the mod that asked (`{ reply = id, ok = ... }`).

use {
    crate::{Context, Event, json},
    moonframe_core::{Data, Error},
    std::{
        cell::RefCell,
        collections::BTreeMap,
        panic::{AssertUnwindSafe, catch_unwind},
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, RecvTimeoutError},
        },
        thread,
        time::{Duration, Instant},
    },
};

mod access;

#[derive(Debug)]
pub(crate) struct Dispatch {
    pub(crate) ticket: crate::correlation::Ticket,
    pub(crate) window: Option<u64>,
    pub(crate) sequence: Option<std::num::NonZeroU64>,
}

thread_local! {
    /// The window whose message the provider on this thread is handling,
    /// which what it sends meanwhile answers.
    static ANSWERING: RefCell<Option<Dispatch>> = const { RefCell::new(None) };
}

pub(crate) fn dispatch_sequence() -> Option<std::num::NonZeroU64> {
    ANSWERING.with_borrow(|current| current.as_ref()?.sequence)
}

/// Snapshot both fields from one receive. Count even a refresh toward
/// fan-out, though it never carries a request token itself.
pub(crate) fn job_dispatch() -> (Option<std::num::NonZeroU64>, crate::correlation::Ticket) {
    ANSWERING.with_borrow(|current| match current {
        Some(dispatch) => (
            dispatch.sequence,
            crate::correlation::Proof::claim(&dispatch.ticket),
        ),
        None => (None, None),
    })
}

/// Which of the app's windows a message came from, kept by a native
/// provider to answer it later ([`Handle::origin`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Origin(Option<u64>);

impl From<Option<u64>> for Origin {
    /// The window `id` names, for a provider's own tests.
    fn from(id: Option<u64>) -> Self {
        Self(id)
    }
}

impl Origin {
    /// The window that sent the message, or `None` outside a multi-window dispatch.
    pub fn window(self) -> Option<u64> {
        self.0
    }
}

/// A provider written in Rust and built into the app.
///
/// Every call runs on the provider's own thread; a panic stops the provider
/// and reports it, never the app. Dropping it is its stop: it has a couple
/// of seconds for that, as the app quits or it is replaced, for programs it
/// started to leave.
pub trait Native: Send {
    /// Called once, before anything else.
    fn start(&mut self, host: &Handle) -> Result<(), String>;

    /// Return false when only a message can make work available. The worker
    /// then sleeps until a message or shutdown. Checked after `start`,
    /// `receive` and `tick`; keep true while awaiting background results.
    fn needs_tick(&self) -> bool {
        true
    }

    /// How long to sleep before the next `tick`, for a provider that knows
    /// better than provider.toml's `interval` (None). Checked with
    /// `needs_tick`, which can still say there is no next one.
    fn next_tick(&self) -> Option<Duration> {
        None
    }

    /// Called every `interval` seconds of provider.toml while ticking, or
    /// after `next_tick`.
    fn tick(&mut self, host: &Handle);

    /// A message from the mod `from`.
    fn receive(&mut self, host: &Handle, from: &str, message: Data);

    /// The app quits, so nothing takes over from this one: called last, just
    /// before it is dropped, and within the same couple of seconds. Not
    /// called as it is replaced, nor after it failed.
    fn quit(&mut self, _host: &Handle) {}
}

/// Makes a native provider; the app registers one per name, and it is
/// called each time the provider starts.
pub type Factory = Arc<dyn Fn() -> Box<dyn Native> + Send + Sync>;

/// The native providers this build has, by name.
pub type Natives = BTreeMap<String, Factory>;

#[derive(Clone)]
struct Wake {
    inbox: mpsc::Sender<crate::Message>,
    pending: Arc<AtomicBool>,
}

impl Wake {
    fn trigger(&self) {
        if self
            .pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let _ = self.inbox.send(crate::Message {
                from: String::new(),
                data: Data::Nil,
                origin: None,
                desktop_event: None,
            });
        }
    }
}

fn is_wake(message: &crate::Message) -> bool {
    message.from.is_empty()
        && message.data == Data::Nil
        && message.origin.is_none()
        && message.desktop_event.is_none()
}

/// What a native provider can do with the app, from any of its threads.
#[derive(Clone)]
pub struct Handle {
    name: String,
    dir: PathBuf,
    settings: Data,
    events: crate::Events,
    publisher: crate::Publisher,
    /// The host calls provider.toml grants; none for a handle a test makes.
    access: Option<Arc<access::Access>>,
    /// Coalescing wake signal to run `tick` immediately on the provider thread.
    wake: Option<Wake>,
}

impl Handle {
    /// A handle for the provider `name` in `dir`, whose events go to
    /// `events`: what the host makes, and what a native provider's own
    /// tests make to drive it.
    pub fn new(name: &str, dir: &Path, settings: Data, events: crate::Events) -> Self {
        Self::with_publish(name, dir, settings, events, crate::Publish::All)
    }

    /// Like a provider launched with the specified manifest delivery policy.
    pub fn with_publish(
        name: &str,
        dir: &Path,
        settings: Data,
        events: crate::Events,
        publish: crate::Publish,
    ) -> Self {
        Self {
            name: name.to_owned(),
            dir: dir.to_owned(),
            settings,
            publisher: crate::Publisher::new(name.to_owned(), Arc::clone(&events), publish),
            events,
            access: None,
            wake: None,
        }
    }

    /// Its name: `app.<name>` in views, `provider:<name>` to mods.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its folder, where provider.toml is.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The `[settings]` table of provider.toml.
    pub fn settings(&self) -> &Data {
        &self.settings
    }

    /// Shares `data` as `app.<name>`.
    pub fn publish(&self, data: Data) {
        moonframe_core::perf::mark("publish", &self.name);
        self.publisher.publish(data);
    }

    /// A replaceable answer. With publish = "latest" a superseded result
    /// can still be rejected when its event reaches the foreground.
    pub fn publish_revision(&self, data: Data, revision: crate::latest::Revision) {
        moonframe_core::perf::mark("publish", &self.name);
        self.publisher.publish_revision(data, Some(revision));
    }

    /// Shares JSON as `app.<name>`, bounded like a process provider's; one
    /// past the bounds stops nothing but is reported.
    pub fn publish_json(&self, value: &serde_json::Value) {
        match json::from_json(value) {
            Ok(data) => self.publish(data),
            Err(problem) => self.fail(problem.to_string()),
        }
    }

    /// Shares `data` as `app.<name>` in the main window numbered `window`
    /// alone ([`Origin::window`]), for what each window shows its own of. A
    /// window hears nothing of the others', one that opens later included,
    /// so publish to each as it opens. Every one is delivered, whatever
    /// `publish` in provider.toml says.
    pub fn publish_to(&self, window: u64, data: Data) {
        moonframe_core::perf::mark("publish", &self.name);
        (self.events)(Event::PublishedTo {
            provider: self.name.clone(),
            window,
            data,
        });
    }

    /// [`Self::publish_to`] for JSON, bounded as [`Self::publish_json`] is.
    pub fn publish_json_to(&self, window: u64, value: &serde_json::Value) {
        match json::from_json(value) {
            Ok(data) => self.publish_to(window, data),
            Err(problem) => self.fail(problem.to_string()),
        }
    }

    /// Sends `msg` to the mod `to`, whose `update` gets it as any message.
    pub fn send(&self, to: &str, msg: Data) {
        (self.events)(Event::Sent {
            provider: self.name.clone(),
            to: to.to_owned(),
            msg,
            origin: self.origin().0,
        });
    }

    /// The window whose message this provider is handling now, to answer
    /// later with [`Handle::send_to_origin`]: a reply that comes after
    /// `receive` returns (each tick, say) still reaches only that window's
    /// mod. Outside `receive` it is every window.
    pub fn origin(&self) -> Origin {
        Origin(ANSWERING.with_borrow(|current| current.as_ref()?.window))
    }

    /// Sends `msg` to the mod `to` in the window `origin` names, as
    /// [`Handle::send`] does from within `receive`.
    pub fn send_to_origin(&self, origin: Origin, to: &str, msg: Data) {
        (self.events)(Event::Sent {
            provider: self.name.clone(),
            to: to.to_owned(),
            msg,
            origin: origin.0,
        });
    }

    /// A folder for files of its own that must be on disk, by the profile's
    /// other provider data and protected as it is; not made yet. None when
    /// the app keeps nothing, or for a handle a test makes.
    #[cfg(feature = "secrets")]
    pub fn files_dir(&self) -> Option<PathBuf> {
        self.access.as_ref()?.files.clone()
    }

    /// Whether the `secrets` capability keeps this provider's in the system's
    /// keyring: a macOS development build has only a private file, which any
    /// program of the user's can read.
    #[cfg(feature = "secrets")]
    pub fn secrets_in_keyring(&self) -> bool {
        self.access
            .as_ref()
            .is_some_and(|access| access.secrets_in_keyring())
    }

    /// Calls a host capability listed under `capabilities` in provider.toml,
    /// JSON text in and out, with the limits a wasm provider's calls have.
    pub fn host_call(&self, capability: &str, method: &str, args: &str) -> Result<String, String> {
        match &self.access {
            Some(access) => access.host_call(capability, method, args),
            None => Err(format!("undeclared capability `{capability}`")),
        }
    }

    /// This machine's load, as the `system` capability gives it to a wasm
    /// provider; provider.toml must list `capabilities = ["system"]`.
    pub fn system_load(&self) -> Result<serde_json::Value, String> {
        match &self.access {
            Some(access) => access.system_load(),
            None => Err("needs `capabilities = [\"system\"]` in provider.toml".to_owned()),
        }
    }

    /// Says what is wrong; it keeps running.
    pub fn fail(&self, problem: impl Into<String>) {
        (self.events)(Event::Failed {
            provider: self.name.clone(),
            problem: Error::new(problem),
        });
    }

    /// Wakes the provider thread immediately so `Native::tick` runs without
    /// waiting for `provider.toml`'s polling interval. Multiple concurrent
    /// wakes coalesce into a single wakeup. Safe to call from any worker thread.
    pub fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake.trigger();
        }
    }
}

/// How long the worker sleeps before `provider` ticks again, if it does.
fn next_wait(provider: &dyn Native, interval: Duration) -> Option<Duration> {
    provider
        .needs_tick()
        .then(|| provider.next_tick().unwrap_or(interval))
}

pub(crate) fn run(
    context: &Context,
    factory: Option<Factory>,
    starting: Option<crate::starting::Starting>,
) {
    let Some(factory) = factory else {
        let problem = format!(
            "this build has no native `{}` provider; enable its feature",
            context.name
        );
        context.ended(problem, crate::RunEnd::Failed, false);
        return;
    };
    // Tie desktop/instance cleanup to this worker's exit rather than the last
    // `Handle` clone, which background threads may retain past worker exit.
    struct WorkerExit(Arc<access::Access>);
    impl WorkerExit {
        fn detach(&self) {
            self.0.detach();
        }
    }
    impl Drop for WorkerExit {
        fn drop(&mut self) {
            self.detach();
        }
    }
    let access = Arc::new(access::Access::of(context));
    let taking = Arc::clone(&access);
    let exit = WorkerExit(Arc::clone(&access));
    let wake_pending = Arc::new(AtomicBool::new(false));
    let host = Handle {
        name: context.name.clone(),
        dir: context.dir.clone(),
        settings: json::from_json(&context.manifest.settings).unwrap_or(Data::Nil),
        events: Arc::clone(&context.events),
        publisher: crate::Publisher::of(context),
        access: Some(access),
        wake: Some(Wake {
            inbox: context.inbox.clone(),
            pending: Arc::clone(&wake_pending),
        }),
    };
    // A panic in the provider is its own failure; the app goes on.
    let guarded = |call: &mut dyn FnMut() -> Result<(), String>| {
        catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|panic| {
            let what = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".to_owned());
            Err(format!("stopped: {what}"))
        })
    };
    // Bounded: a slow one is given up on, as it would be at shutdown.
    if let Some(left) = &context.replaces {
        let started = Instant::now();
        while !left.load(Ordering::Relaxed) && started.elapsed() < crate::NATIVE_GRACE {
            thread::sleep(Duration::from_millis(5));
        }
    }
    let mut provider = factory();
    // Until the next tick; None while only a message can bring work.
    let interval = context.manifest.interval;
    let mut wait = Some(interval);
    if let Err(problem) = guarded(&mut || {
        provider.start(&host)?;
        wait = next_wait(&*provider, interval);
        Ok(())
    }) {
        exit.detach();
        context.ended(format!("start: {problem}"), crate::RunEnd::Failed, false);
        return;
    }
    drop(starting);
    tracing::info!(provider = %context.name, "running");
    context.status(moonframe_core::entries::EntryState::Ok, None);
    let guards_http = context.builtin.guards_http;
    let guards_desktop = context.builtin.guards_desktop;
    loop {
        if context.stopped() {
            break;
        }
        // Running::drop wakes either wait even if a callback owns a sender.
        let next = match wait {
            Some(wait) => context.messages.recv_timeout(wait),
            None => context
                .messages
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        // Neither the shutdown wake nor queued work can reach the provider
        // once the worker observes cancellation.
        if context.stopped() {
            break;
        }
        let result = match next {
            Ok(message) if is_wake(&message) => {
                // Clear before calling `tick` so a completion arriving while
                // `tick` runs can schedule another immediate wake.
                wake_pending.store(false, Ordering::Release);
                let _span =
                    moonframe_core::span!("provider.wake", provider = host.name()).entered();
                guarded(&mut || {
                    provider.tick(&host);
                    wait = next_wait(&*provider, interval);
                    Ok(())
                })
            },
            Ok(message) if guards_http && crate::http_access::forged(&message) => {
                tracing::warn!(provider = %context.name, from = %message.from, "dropped a mod's message shaped as an http answer");
                continue;
            },
            Ok(message) if guards_desktop && crate::capability::forged_desktop_event(&message) => {
                tracing::warn!(provider = %context.name, from = %message.from, "dropped a mod's message shaped as a desktop_event");
                continue;
            },
            Ok(message)
                if guards_desktop
                    && crate::capability::stale_desktop_event(&message, context.instance_epoch) =>
            {
                tracing::debug!(provider = %context.name, epoch = context.instance_epoch, "dropped stale desktop_event");
                continue;
            },
            Ok(message) => {
                taking.taking(&message);
                // `guarded` takes an `FnMut`; the message is moved in once.
                let mut data = Some(message.data);
                ANSWERING.set(message.origin);
                let span = moonframe_core::span!(
                    "provider.receive",
                    provider = host.name(),
                    from = message.from.as_str(),
                    flow_step = dispatch_sequence().map(std::num::NonZeroU64::get)
                )
                .entered();
                let result = guarded(&mut || {
                    if let Some(data) = data.take() {
                        moonframe_core::perf::mark("receive", host.name());
                        tracing::trace!(target: "moonframe::interaction", stage="receive",
                            at_us=%moonframe_core::perf::unix_micros(), provider=%host.name().escape_debug(),
                            dispatch=?dispatch_sequence(), "provider dispatch");
                        provider.receive(&host, &message.from, data);
                        wait = next_wait(&*provider, interval);
                    }
                    Ok(())
                });
                drop(span);
                if let Some(dispatch) = ANSWERING.take()
                    && result.is_ok()
                {
                    crate::correlation::Proof::finish(&dispatch.ticket);
                }
                result
            },
            Err(RecvTimeoutError::Timeout) => {
                let _span =
                    moonframe_core::span!("provider.tick", provider = host.name()).entered();
                guarded(&mut || {
                    provider.tick(&host);
                    wait = next_wait(&*provider, interval);
                    Ok(())
                })
            },
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if let Err(problem) = result {
            exit.detach();
            context.ended(problem, crate::RunEnd::Trapped, false);
            return;
        }
    }
    if !context.quitting.load(Ordering::Acquire) {
        return;
    }
    if let Err(problem) = guarded(&mut || {
        provider.quit(&host);
        Ok(())
    }) {
        tracing::warn!(provider = %context.name, "as the app quit: {problem}");
    }
}

#[cfg(all(test, feature = "http", feature = "secrets", feature = "storage"))]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unused_io_amount
)]
mod builtin_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            Event,
            native::{ANSWERING, Dispatch, Handle},
        },
        moonframe_core::Data,
        std::{
            path::Path,
            sync::{Arc, Mutex, atomic::Ordering},
        },
    };

    #[test]
    fn a_kept_origin_answers_its_window_after_receive() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let events: crate::Events = {
            let sent = Arc::clone(&sent);
            Arc::new(move |event| {
                if let Event::Sent { origin, .. } = event {
                    sent.lock().unwrap().push(origin);
                }
            })
        };
        let host = Handle::new("p", Path::new("."), Data::Nil, events);
        ANSWERING.set(Some(Dispatch {
            ticket: None,
            window: Some(3),
            sequence: std::num::NonZeroU64::new(1),
        }));
        let origin = host.origin();
        ANSWERING.set(None);
        // Later, on a tick: the plain send is for every window.
        host.send_to_origin(origin, "peek", Data::Nil);
        host.send("peek", Data::Nil);
        assert_eq!(*sent.lock().unwrap(), [Some(3), None]);
    }

    #[test]
    fn a_publish_answering_a_dispatch_carries_it_to_the_main_thread_while_tracing() {
        use moonframe_core::perf::answers;
        let host = Handle::new("answering", Path::new("."), Data::Nil, Arc::new(|_| {}));
        let answer = || {
            ANSWERING.set(Some(Dispatch {
                ticket: None,
                window: None,
                sequence: std::num::NonZeroU64::new(9),
            }));
            host.publish(Data::Nil);
            ANSWERING.set(None);
        };
        // Nothing records spans: nothing is kept.
        answer();
        assert_eq!(answers::take("answering"), None);
        // With one subscriber, `tracing` asks the thread first to reach a
        // callsite whether anyone listens, and keeps its answer for all: that
        // may be another test's, with none. With two it asks both of them.
        let _second = tracing::Dispatch::new(
            tracing_subscriber::fmt()
                .with_max_level(tracing::level_filters::LevelFilter::OFF)
                .finish(),
        );
        let tracing = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(std::io::sink)
            .finish();
        tracing::subscriber::with_default(tracing, || {
            answer();
            assert_eq!(answers::take("answering"), Some(9));
            assert_eq!(answers::take("answering"), None);
        });
    }

    #[test]
    fn publish_passes_virtual_list_without_scanning_rows() {
        use std::sync::atomic::AtomicUsize;

        #[derive(Debug)]
        struct Counting(AtomicUsize);

        impl moonframe_core::ListSource for Counting {
            fn len(&self) -> usize {
                100_000
            }

            fn revision(&self) -> u64 {
                1
            }

            fn get(&self, _index: usize) -> Option<Data> {
                self.0.fetch_add(1, Ordering::SeqCst);
                None
            }
        }

        let published = Arc::new(Mutex::new(Vec::new()));
        let events: crate::Events = {
            let published = Arc::clone(&published);
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    published.lock().unwrap().push(data);
                }
            })
        };
        let host = Handle::new("mail", Path::new("."), Data::Nil, events);
        let source = Arc::new(Counting(AtomicUsize::new(0)));
        let list = moonframe_core::SharedList::new(source.clone());
        host.publish(Data::map([("rows", Data::VirtualList(list.clone()))]));

        assert_eq!(source.0.load(Ordering::SeqCst), 0);
        let seen = published.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].get("rows"), Some(&Data::VirtualList(list)));
    }

    #[test]
    fn a_provider_may_choose_its_own_wait() {
        use std::time::Duration;

        struct Waits(bool, Option<Duration>);
        impl crate::Native for Waits {
            fn start(&mut self, _: &Handle) -> Result<(), String> {
                Ok(())
            }

            fn needs_tick(&self) -> bool {
                self.0
            }

            fn next_tick(&self) -> Option<Duration> {
                self.1
            }

            fn tick(&mut self, _: &Handle) {}

            fn receive(&mut self, _: &Handle, _: &str, _: Data) {}
        }
        let interval = Duration::from_secs(1);
        let own = Duration::from_secs(600);
        assert_eq!(
            super::next_wait(&Waits(true, None), interval),
            Some(interval)
        );
        assert_eq!(
            super::next_wait(&Waits(true, Some(own)), interval),
            Some(own)
        );
        assert_eq!(super::next_wait(&Waits(false, Some(own)), interval), None);
    }

    #[test]
    fn wake_runs_tick_immediately_and_coalesces_bursts() {
        use {
            crate::{Natives, Providers},
            std::{
                sync::{atomic::AtomicUsize, mpsc},
                time::{Duration, Instant},
            },
        };

        struct WakeProvider {
            ticks: Arc<AtomicUsize>,
            ready: mpsc::Sender<Handle>,
            ticked: mpsc::Sender<usize>,
        }

        impl crate::Native for WakeProvider {
            fn start(&mut self, host: &Handle) -> Result<(), String> {
                let _ = self.ready.send(host.clone());
                Ok(())
            }

            fn needs_tick(&self) -> bool {
                // Even when parked without periodic ticking, `wake()` must run `tick()`.
                false
            }

            fn tick(&mut self, _host: &Handle) {
                let n = self.ticks.fetch_add(1, Ordering::SeqCst) + 1;
                let _ = self.ticked.send(n);
            }

            fn receive(&mut self, _host: &Handle, _from: &str, _message: Data) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let pdir = dir.path().join("providers/waker");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("provider.toml"),
            "kind = \"native\"\ninterval = 60\nstart = \"always\"\n",
        )
        .unwrap();

        let ticks = Arc::new(AtomicUsize::new(0));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (ticked_tx, ticked_rx) = mpsc::channel();
        let mut natives = Natives::new();
        {
            let ticks = Arc::clone(&ticks);
            natives.insert(
                "waker".to_owned(),
                Arc::new(move || {
                    Box::new(WakeProvider {
                        ticks: Arc::clone(&ticks),
                        ready: ready_tx.clone(),
                        ticked: ticked_tx.clone(),
                    })
                }),
            );
        }
        let events: crate::Events = Arc::new(|_| {});
        let _providers = Providers::start_with(
            moonframe_core::Roots::from(dir.path()),
            dir.path().join("build"),
            events,
            natives,
        );
        let handle = ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let started = Instant::now();
        // A burst of concurrent wakes must coalesce and run promptly.
        for _ in 0..16 {
            handle.wake();
        }
        let first = ticked_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first, 1);
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "wake took {:?}",
            started.elapsed()
        );
        // A follow-up wake after tick completes must also fire immediately.
        let started = Instant::now();
        handle.wake();
        let second = ticked_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(second >= 2);
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "second wake took {:?}",
            started.elapsed()
        );
    }

    /// Says how it left, and as which one of those there were.
    struct Leaves(usize, std::sync::mpsc::Sender<(usize, &'static str)>);

    impl super::Native for Leaves {
        fn start(&mut self, _: &Handle) -> Result<(), String> {
            let _ = self.1.send((self.0, "started"));
            Ok(())
        }

        fn needs_tick(&self) -> bool {
            false
        }

        fn tick(&mut self, _: &Handle) {}

        fn receive(&mut self, _: &Handle, _: &str, _: Data) {}

        fn quit(&mut self, _: &Handle) {
            let _ = self.1.send((self.0, "quit"));
        }
    }

    impl Drop for Leaves {
        fn drop(&mut self) {
            let _ = self.1.send((self.0, "dropped"));
        }
    }

    #[test]
    fn only_the_app_quitting_tells_a_provider_so() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("providers/leaves");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("provider.toml"), "kind = 'native'\n").unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let count = std::sync::atomic::AtomicUsize::new(0);
        let factory: super::Factory =
            Arc::new(move || Box::new(Leaves(count.fetch_add(1, Ordering::Relaxed), tell.clone())));
        let mut providers = crate::Providers::start_with(
            dir.path().into(),
            dir.path().join("build"),
            Arc::new(|_| {}),
            crate::Natives::from([("leaves".to_owned(), factory)]),
        );
        let next = || {
            told.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        };
        assert_eq!(next(), (0, "started"));
        providers.restart("leaves").unwrap();
        // The next one starts once the last left.
        assert_eq!([next(), next()], [(0, "dropped"), (1, "started")]);
        providers.shutdown();
        assert_eq!([next(), next()], [(1, "quit"), (1, "dropped")]);
    }
}
