//! A window closing: what the providers that keep something for each window
//! are told.

use {super::Hub, moonframe_core::Data};

/// Running providers that own per-window state, including private ones
/// that never publish a snapshot.
const TOLD: &[&str] = &[
    // keep-sorted start
    "chat",
    "data_sources",
    "diskmap",
    "edit",
    "files",
    "folders",
    "library",
    "metrics",
    "planner",
    // keep-sorted end
];

impl Hub {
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
