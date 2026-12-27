//! Hearing at once that a launcher was started again, which shows or hides
//! it: other apps look for that a few times a second, too late here.

use {
    crate::panes::POLL,
    futures::{
        FutureExt as _, StreamExt as _,
        channel::mpsc::{UnboundedReceiver, unbounded},
        select_biased,
    },
    gpui_kit::AsyncApp,
    notify::{RecommendedWatcher, RecursiveMode, Watcher as _},
    std::path::Path,
};

/// What wakes the app to read its inbox.
pub(crate) struct Again(Option<(RecommendedWatcher, UnboundedReceiver<()>)>);

impl Again {
    /// Watches `inbox` when the app is a launcher; it is looked at now and
    /// then all the same.
    pub(crate) fn new(inbox: &Path) -> Self {
        if !super::on() || cfg!(test) {
            return Self(None);
        }
        Self(
            watch(inbox)
                .inspect_err(|error| tracing::warn!("launcher: cannot watch its inbox: {error}"))
                .ok(),
        )
    }

    /// Waits until the inbox is worth reading.
    pub(crate) async fn wait(&mut self, cx: &AsyncApp) {
        let mut later = cx.background_executor().timer(POLL).fuse();
        let Some((_, changes)) = &mut self.0 else {
            later.await;
            return;
        };
        select_biased! {
            _ = changes.next() => {},
            () = later => {},
        }
    }
}

fn watch(inbox: &Path) -> notify::Result<(RecommendedWatcher, UnboundedReceiver<()>)> {
    std::fs::create_dir_all(inbox)?;
    let (sender, changes) = unbounded();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let left = event.is_ok_and(|event| {
            !event.kind.is_access()
                && event
                    .paths
                    .iter()
                    .any(|path| path.extension().is_some_and(|kind| kind == "json"))
        });
        if left {
            let _ = sender.unbounded_send(());
        }
    })?;
    watcher.watch(inbox, RecursiveMode::NonRecursive)?;
    Ok((watcher, changes))
}
