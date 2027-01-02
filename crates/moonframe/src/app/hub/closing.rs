//! A window closing: what the providers that keep something for each window
//! are told.

use {
    super::{super::MoonframeApp, Hub},
    gpui::Context,
    moonframe_core::{Data, PROVIDER, Slot},
};

/// Running providers that own per-window state, including private ones
/// that never publish a snapshot.
const TOLD: &[&str] = &[
    // keep-sorted start
    "chat",
    "data_sources",
    "diskmap",
    "edit",
    "events",
    "files",
    "folders",
    "jobs",
    "library",
    "metrics",
    "photo",
    "planner",
    // keep-sorted end
];

/// The providers that go on telling a mod: one keeps what it did not hear, for
/// later, the other stops showing it the jobs.
const KEEP: &[&str] = &["events", "jobs"];

/// Tells one of [`KEEP`] `{ gone = "<mod>" }`, from no mod, when what it sent `to` had
/// no one to hear it in this window: a plugin turned off, or a copy of a mod
/// that is no longer drawn.
pub(super) fn unheard(app: &MoonframeApp, from: &str, to: &str, cx: &mut Context<MoonframeApp>) {
    let provider = from.strip_prefix(PROVIDER);
    let Some(provider) = provider.filter(|provider| KEEP.contains(provider)) else {
        return;
    };
    if app.workspace.slot(to).and_then(Slot::meta).is_some() {
        return;
    }
    let gone = Data::map([("gone", Data::from(to))]);
    app.hub.update(cx, |hub, _| {
        let _ = hub.providers.send_for(provider, "", app.id, gone);
    });
}

impl Hub {
    /// The app that ran from the window `from` runs from `to` now.
    pub(in crate::app) fn moved(&mut self, from: gpui::WindowId, to: gpui::WindowId) {
        for member in &mut self.windows {
            if member.window == from {
                member.window = to;
            }
        }
    }

    pub(super) fn window_closed(&mut self, id: gpui::WindowId) {
        if let Some(member) = self.windows.iter().find(|member| member.window == id) {
            if member.local_files {
                let _ = self
                    .providers
                    .send_for("fs", "@window", member.id, "close".into());
            }
            for name in TOLD {
                if self.providers.running(name) {
                    let closed = Data::map([("closed", Data::Bool(true))]);
                    let _ = self.providers.send_for(name, "", member.id, closed);
                }
            }
        }
        self.windows.retain(|member| member.window != id);
    }
}

#[test]
fn window_closure_includes_private_photo_sessions() {
    assert!(TOLD.contains(&"photo"));
}
