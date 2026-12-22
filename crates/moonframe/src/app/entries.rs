//! Registry changes arrive from arbitrary embedder threads, then reload on
//! the window's thread just like file changes.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Notice {
    /// Sent once at launch to catch embedder mutations that landed between
    /// initial `Workspace` load and `on_change` registration.
    Initial,
    /// Sent by `entries.on_change` when the registry actually mutated.
    Changed,
}

pub(super) fn listen(entries: moonframe_core::entries::Entries, cx: &mut App) {
    moonframe_core::perf::startup::mark("gpui_hub_installed");
    let (send, mut changes) = futures::channel::mpsc::unbounded();
    let notify = send.clone();
    entries.on_change(move || {
        let _ = notify.unbounded_send(Notice::Changed);
    });
    // Check once after registering `on_change` so changes made between
    // workspace creation and now are reconciled without an unconditional
    // filesystem `folders.roots()` scan when no external entries differ.
    let _ = send.unbounded_send(Notice::Initial);
    cx.spawn(async move |cx| {
        while let Some(mut notice) = changes.next().await {
            while let Ok(next) = changes.try_recv() {
                if next == Notice::Changed {
                    notice = Notice::Changed;
                }
            }
            let current = (notice == Notice::Initial).then(|| entries.state_snapshot());
            cx.update(|cx| {
                for app in hub::every(cx) {
                    let needs_reload = match &current {
                        Some((snapshot, on_mount)) => {
                            let roots = app.read(cx).workspace.roots();
                            roots.external_entries() != snapshot || roots.on_mount() != on_mount
                        },
                        None => true,
                    };
                    if needs_reload {
                        app.update(cx, |app, cx| {
                            app.reload_packages(cx);
                        });
                    }
                }
            });
        }
    })
    .detach();
}
