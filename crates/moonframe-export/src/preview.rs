//! The staged app, open for its creator to try.

use {
    crate::{
        Error, Staged,
        cancel::{Running, last},
        check::player,
    },
    std::{
        io::Read,
        process::Stdio,
        sync::{Arc, mpsc},
        thread,
    },
};

/// A running preview, which owns its process and its store. Dropped, it stops.
#[derive(Debug)]
pub struct Preview {
    running: Arc<Running>,
    /// Ends once the process is reaped and its store is gone.
    ended: mpsc::Receiver<()>,
}

/// How a preview ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Exit {
    pub ok: bool,
    /// The last it said, for one that did not open.
    pub said: String,
}

impl Preview {
    /// Opens the staged app on a store that is thrown away. `on_exit` is told
    /// once, from a thread of its own, when it ended for whatever reason.
    pub fn start(
        staged: &Staged,
        on_exit: impl FnOnce(Exit) + Send + 'static,
    ) -> Result<Self, Error> {
        let store = staged.scratch("preview-")?;
        // Kept until the process is gone: it runs from there.
        let folder = staged.folder.clone();
        let mut child = player(staged, store.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Error::Tool {
                tool: "the preview".to_owned(),
                said: error.to_string(),
            })?;
        let said = child.stderr.take();
        let running = Arc::new(Running::new(child));
        let (ending, ended) = mpsc::channel();
        let waited = running.clone();
        thread::spawn(move || {
            let said = said.map(tail).unwrap_or_default();
            let ok = waited.reap().is_some_and(|status| status.success());
            drop(store);
            drop(folder);
            // Before `on_exit`, which may want what the one stopping it holds.
            drop(ending);
            on_exit(Exit { ok, said });
        });
        Ok(Self { running, ended })
    }

    pub fn is_running(&self) -> bool {
        self.running.is_running()
    }

    /// Ends it and waits until nothing is left of it.
    pub fn stop(&self) {
        self.running.kill();
        let _ = self.ended.recv();
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The end of what `from` says until it closes.
fn tail(mut from: impl Read) -> String {
    const KEPT: usize = 4096;
    let mut all = Vec::new();
    let mut buffer = [0; KEPT];
    while let Ok(size @ 1..) = from.read(&mut buffer) {
        all.extend_from_slice(&buffer[..size]);
        all.drain(..all.len().saturating_sub(KEPT));
    }
    last(&all)
}
