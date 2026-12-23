//! Registered entries (such as received chat windows) reconciled into Rune's
//! workspace when native providers add or remove them from background threads.

use {
    crate::Ui,
    moonframe_core::entries::Entries,
    rune::Waker,
    std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Watches an [`Entries`] registry and wakes Rune whenever it mutates.
pub(crate) struct EntryWatch {
    entries: Entries,
    dirty: Arc<AtomicBool>,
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
        }
    }

    /// Publishes the registry to native providers (if not already set) and
    /// attaches `wake` so mutations trigger a workspace reconciliation.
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

    fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

impl Ui {
    /// Applies any newly added or removed entries to the workspace roots.
    pub(crate) fn reconcile_entries(&mut self) -> bool {
        if !self.entries.take_dirty() {
            return false;
        }
        let roots = self
            .entries
            .entries()
            .apply(self.workspace().roots().clone());
        if &roots == self.workspace().roots() {
            return false;
        }
        {
            let mut workspace = self.shared.workspace_mut();
            self.shared
                .before_load
                .borrow_mut()
                .extend(workspace.take_requests());
            workspace.set_roots(roots.clone());
        }
        crate::icons::reload_app_folders(roots.clone(), self.icon_wakers());
        if let Some(running) = &mut self.providers {
            let before: Vec<String> = running.names().map(str::to_owned).collect();
            running.set_roots(roots);
            let gone: Vec<String> = before
                .into_iter()
                .filter(|name| !running.names().any(|now| now == name.as_str()))
                .collect();
            let found: Vec<String> = running.discovered().map(str::to_owned).collect();
            let before_len = self.run_states.len();
            self.run_states.retain(|name, _| found.contains(name));
            let forgot = self.run_states.len() != before_len;
            let states = moonframe_core::Data::Map(self.run_states.clone());
            let mut workspace = self.workspace_mut();
            for name in &gone {
                workspace.clear_host(name, None);
            }
            if forgot {
                workspace.set_host("providers", states);
            }
        }
        if self.watching.is_some()
            && let Some(waker) = self.waker.as_ref().cloned()
        {
            self.watching = crate::watch::watching(self, waker);
        }
        self.touched.set(true);
        self.shared.loaded.set(true);
        true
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
        },
    };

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
        window.frame(crate::tests::FRAME);
        assert!(crate::tests::shows(&window, "from copy"));

        entries.remove_entry(RECEIVED, "c1");
        window.frame(crate::tests::FRAME);
        assert!(crate::tests::shows(&window, "no received"));
    }
}
