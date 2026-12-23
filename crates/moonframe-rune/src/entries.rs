//! Registered entries (such as received chat windows) reconciled into Rune's
//! workspace when native providers add or remove them from background threads.
//!
//! File reads and provider discovery run on a background thread (`ReadAhead`
//! and `Discovery`) so the window thread never waits on the filesystem.

use {
    crate::Ui,
    moonframe_core::{ReadAhead, entries::Entries},
    moonframe_providers::Discovery,
    rune::Waker,
    std::sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

struct Prepared {
    ahead: ReadAhead,
    discovery: Option<Discovery>,
}

struct ClearPreparing(Arc<AtomicBool>);

impl Drop for ClearPreparing {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Watches an [`Entries`] registry, reads updated roots off the UI thread, and
/// wakes Rune once ready to apply.
pub(crate) struct EntryWatch {
    entries: Entries,
    dirty: Arc<AtomicBool>,
    preparing: Arc<AtomicBool>,
    has_ready: Arc<AtomicBool>,
    ready: Arc<Mutex<Option<Prepared>>>,
}

impl Default for EntryWatch {
    fn default() -> Self {
        Self::new(Entries::default())
    }
}

impl EntryWatch {
    pub(crate) fn new(entries: Entries) -> Self {
        Self {
            entries,
            dirty: Arc::new(AtomicBool::new(true)),
            preparing: Arc::new(AtomicBool::new(false)),
            has_ready: Arc::new(AtomicBool::new(false)),
            ready: Arc::new(Mutex::new(None)),
        }
    }

    /// Publishes the registry to native providers (if not already set) and
    /// attaches `wake` so mutations trigger an off-thread read.
    pub(crate) fn install(&mut self, wake: Waker) {
        moonframe_providers::set_entries(self.entries.clone());
        if let Some(active) = moonframe_providers::entries() {
            self.entries = active;
        }
        let dirty = Arc::clone(&self.dirty);
        self.entries.on_change(move || {
            dirty.store(true, Ordering::Release);
            wake();
        });
        self.dirty.store(true, Ordering::Release);
    }

    pub(crate) fn entries(&self) -> &Entries {
        &self.entries
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    fn take_ready(&self) -> Option<Prepared> {
        if !self.has_ready.swap(false, Ordering::AcqRel) {
            return None;
        }
        self.ready
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn start_prepare(&self) -> bool {
        if !self.dirty.load(Ordering::Acquire) {
            return false;
        }
        if self
            .preparing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        if !self.dirty.swap(false, Ordering::AcqRel) {
            self.preparing.store(false, Ordering::Release);
            return false;
        }
        true
    }
}

impl Ui {
    /// Applies entry changes read off the UI thread, or starts a background
    /// read when registered entries differ from the workspace's roots.
    pub(crate) fn reconcile_entries(&mut self) -> bool {
        let mut applied = false;
        if let Some(prepared) = self.entries.take_ready() {
            let current = self
                .entries
                .entries()
                .apply(self.workspace().roots().clone());
            let still_current = prepared.ahead.roots() == &current
                && self.workspace().is_current(&prepared.ahead)
                && match (&self.providers, &prepared.discovery) {
                    (Some(running), Some(discovery)) => running.is_current(discovery),
                    (None, None) => true,
                    _ => false,
                };
            if !still_current {
                self.entries.mark_dirty();
            } else if prepared.ahead.roots() != self.workspace().roots() {
                let roots = prepared.ahead.roots().clone();
                {
                    let mut workspace = self.shared.workspace_mut();
                    self.shared
                        .before_load
                        .borrow_mut()
                        .extend(workspace.take_requests());
                    workspace.set_roots_read(prepared.ahead);
                }
                crate::icons::reload_app_folders(roots, self.icon_wakers());
                if let (Some(running), Some(discovery)) = (&mut self.providers, prepared.discovery)
                {
                    let before: Vec<String> = running.names().map(str::to_owned).collect();
                    running.set_discovery(discovery);
                    let gone: Vec<String> = before
                        .into_iter()
                        .filter(|name| !running.names().any(|now| now == name.as_str()))
                        .collect();
                    let found: Vec<String> = running.discovered().map(str::to_owned).collect();
                    let before_len = self.run_states.len();
                    self.run_states.retain(|name, _| found.contains(name));
                    let forgot = self.run_states.len() != before_len;
                    let states = moonframe_core::Data::Map(self.run_states.clone());
                    let mut workspace = self.shared.workspace_mut();
                    for name in &gone {
                        workspace.clear_host(name, None);
                    }
                    if forgot {
                        workspace.set_host("providers", states);
                    }
                }
                self.touched.set(true);
                self.shared.loaded.set(true);
                applied = true;
            }
        }
        if self.entries.start_prepare() {
            let target = self
                .entries
                .entries()
                .apply(self.workspace().roots().clone());
            if &target == self.workspace().roots() {
                self.entries.preparing.store(false, Ordering::Release);
            } else {
                let read = self.workspace().reader();
                let find = self.providers.as_ref().map(|running| running.finder());
                let wake = self.waker.clone();
                let ready = Arc::clone(&self.entries.ready);
                let has_ready = Arc::clone(&self.entries.has_ready);
                let preparing = Arc::clone(&self.entries.preparing);
                let dirty = Arc::clone(&self.entries.dirty);
                let spawned = std::thread::Builder::new()
                    .name("rune-entries".to_owned())
                    .spawn(move || {
                        let _clear = ClearPreparing(preparing);
                        let ahead = read(target.clone());
                        let discovery = find.map(|find| find(target));
                        *ready.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(Prepared { ahead, discovery });
                        has_ready.store(true, Ordering::Release);
                        drop(_clear);
                        if let Some(wake) = wake {
                            wake();
                        }
                    });
                if spawned.is_err() {
                    dirty.store(true, Ordering::Release);
                    self.entries.preparing.store(false, Ordering::Release);
                }
            }
        }
        applied
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_core::entries::RECEIVED,
        std::{
            fs,
            sync::atomic::{AtomicUsize, Ordering},
            time::{Duration, Instant},
        },
    };

    fn wait_for(window: &mut rune::Runtime<Ui>, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            window.frame(crate::tests::FRAME);
            if crate::tests::shows(window, text) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for `{text}` in Rune window"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn received_entries_mount_and_unmount_in_rune_workspace() {
        let dir = crate::tests::folder(
            r#"return mod {
                view = function(_, app)
                    if table.find(app.mods, "received:c1") ~= nil then
                        return ui.mount { "received:c1", id = "shown" }
                    end
                    return ui.text("no received")
                end,
            }"#,
        );
        let received = tempfile::tempdir().unwrap();
        fs::write(
            received.path().join("main.luau"),
            r#"return mod { view = function() return ui.text("from copy") end }"#,
        )
        .unwrap();

        let entries = Entries::default();
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = Arc::clone(&wakes);
        let mut window = crate::tests::open(dir.path());
        window.poll = Some(crate::poll);
        window.state.entries = EntryWatch::new(entries.clone());
        let dirty = Arc::clone(&window.state.entries.dirty);
        entries.on_change(move || {
            dirty.store(true, Ordering::Release);
            woken.fetch_add(1, Ordering::Relaxed);
        });

        window.frame(crate::tests::FRAME);
        assert!(crate::tests::shows(&window, "no received"));

        entries.add_received("c1", received.path()).unwrap();
        assert!(wakes.load(Ordering::Relaxed) >= 1);
        wait_for(&mut window, "from copy");

        entries.remove_entry(RECEIVED, "c1");
        wait_for(&mut window, "no received");
    }
}
