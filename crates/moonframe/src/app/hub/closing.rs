//! A window closing: what the providers that keep something for each window
//! are told.

use {super::Hub, moonframe_core::Data};

/// The providers told `{ closed = true }`, from no mod: the files a window
/// follows, looks through or measures, the drafts in it that hold a chat's
/// Auto, and the metrics it shows.
const TOLD: &[&str] = &["chat", "diskmap", "files", "folders", "metrics"];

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
                if self.latest.contains_key(*name) {
                    let closed = Data::map([("closed", Data::Bool(true))]);
                    let _ = self.providers.send_for(name, "", member.id, closed);
                }
            }
        }
        self.windows.retain(|member| member.window != id);
    }
}
