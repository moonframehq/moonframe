//! `app:window-state` on Rune: answers the shell (or a component it drew) with
//! a mod's saved and live state, reading saved states on a background thread so
//! the window thread never waits on SQLite or disk.

use {
    moonframe_core::{Data, Error, SHELL, WindowStateRequest, Workspace},
    rune::Waker,
    std::{
        collections::BTreeMap,
        sync::mpsc::{Receiver, Sender, channel},
        thread,
    },
};

struct Ready {
    from: String,
    request: WindowStateRequest,
    saved: BTreeMap<String, Data>,
}

/// Pending `app:window-state` reads running off the UI thread.
pub(crate) struct WindowStates {
    sender: Sender<Ready>,
    receiver: Receiver<Ready>,
}

impl Default for WindowStates {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self { sender, receiver }
    }
}

impl WindowStates {
    /// Starts reading saved state for `request` off the UI thread, or answers
    /// immediately when no background store is attached. Returns whether the
    /// workspace changed immediately.
    pub(crate) fn ask(
        &self,
        workspace: &mut Workspace,
        from: &str,
        request: WindowStateRequest,
        waker: Option<Waker>,
    ) -> bool {
        if from.split('/').next() != Some(SHELL) {
            workspace.refuse(
                from,
                Error::new("`app:window-state`: only the shell may read what a mod keeps"),
            );
            return false;
        }
        let Some(read_saved) = workspace.window_state_reader() else {
            let state = workspace.window_state_with_saved(&request.of, BTreeMap::new());
            let sketch = request
                .sketch
                .then(|| workspace.window_sketch(&request.of, request.id.as_deref()))
                .flatten();
            workspace.send(from, from, request.answer(state, sketch));
            return true;
        };
        let sender = self.sender.clone();
        let from_owned = from.to_owned();
        let prefix = Workspace::window_state_prefix(&request.of);
        let fallback = request.clone();
        let spawned = thread::Builder::new()
            .name("rune-window-state".to_owned())
            .spawn(move || {
                let saved = read_saved(&prefix);
                if sender
                    .send(Ready {
                        from: from_owned,
                        request,
                        saved,
                    })
                    .is_ok()
                    && let Some(wake) = waker
                {
                    wake();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!("rune: cannot read saved window state off thread: {error}");
            let state = workspace.window_state_with_saved(&fallback.of, BTreeMap::new());
            let sketch = fallback
                .sketch
                .then(|| workspace.window_sketch(&fallback.of, fallback.id.as_deref()))
                .flatten();
            workspace.send(from, from, fallback.answer(state, sketch));
            return true;
        }
        false
    }

    /// Delivers any completed background reads, merging them with current live
    /// state on the UI thread.
    pub(crate) fn take_ready(&self, workspace: &mut Workspace) -> bool {
        let mut changed = false;
        while let Ok(ready) = self.receiver.try_recv() {
            let state = workspace.window_state_with_saved(&ready.request.of, ready.saved);
            let sketch = ready
                .request
                .sketch
                .then(|| workspace.window_sketch(&ready.request.of, ready.request.id.as_deref()))
                .flatten();
            workspace.send(
                &ready.from,
                &ready.from,
                ready.request.answer(state, sketch),
            );
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_core::{Persist, PrefixReader},
        std::{fs, sync::Arc, time::Duration},
    };

    struct Store(Arc<BTreeMap<String, Data>>);

    impl Persist for Store {
        fn state(&self, key: &str) -> Option<Data> {
            self.0.get(key).cloned()
        }

        fn states_with_prefix(&self, prefix: &str) -> BTreeMap<String, Data> {
            self.0
                .iter()
                .filter(|(k, _)| k.starts_with(prefix))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        }

        fn prefix_reader(&self) -> Option<PrefixReader> {
            let map = Arc::clone(&self.0);
            Some(Box::new(move |prefix| {
                map.iter()
                    .filter(|(k, _)| k.starts_with(prefix))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            }))
        }

        fn save_state(&self, _: &str, _: &Data) {}

        fn topics(&self) -> BTreeMap<String, Data> {
            BTreeMap::new()
        }

        fn save_topic(&self, _: &str, _: &Data) {}
    }

    #[test]
    fn shell_reads_saved_and_live_state_and_other_mods_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r##"return mod {
                init = function() return { got = nil } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.kept then state.got = msg.state end
                end,
                view = function(state) return ui.text(tostring(state.got and state.got["#shown"] and state.got["#shown"].done)) end,
            }"##,
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("mods/other")).unwrap();
        fs::write(
            dir.path().join("mods/other/main.luau"),
            "return mod { view = function() return ui.text('hi') end }",
        )
        .unwrap();
        let saved = Arc::new(BTreeMap::from([(
            "mod:window-1#shown".to_owned(),
            Data::map([("done", Data::Integer(4))]),
        )]));
        let mut ws = Workspace::open_with(dir.path(), false, Some(Box::new(Store(saved))));
        let states = WindowStates::default();
        let request = WindowStateRequest {
            of: "window-1".into(),
            id: Some("shown".into()),
            sketch: false,
            reply: Data::map([("kept", Data::Bool(true))]),
        };
        assert!(!states.ask(&mut ws, "other", request.clone(), None));
        assert!(ws.slot("other").unwrap().error().is_some());

        assert!(!states.ask(&mut ws, SHELL, request, None));
        let mut delivered = false;
        for _ in 0..100 {
            if states.take_ready(&mut ws) {
                delivered = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(delivered);
        let drawn = format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap());
        assert!(drawn.contains('4'), "{drawn}");
    }

    #[cfg(unix)]
    #[test]
    fn idle_poll_with_no_window_state_replies_does_not_redraw() {
        let dir =
            crate::tests::folder(r#"return mod { view = function() return ui.text("idle") end }"#);
        let mut window = crate::tests::open(dir.path());
        window.poll = Some(crate::poll);
        window.frame(crate::tests::FRAME);
        assert!(!window.update_if(|ui, tx| crate::poll(ui, 0.125, tx)));
        assert!(!window.state.touched.get());
    }
}
