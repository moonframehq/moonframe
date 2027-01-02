//! A new Lumen session can skip a carried option that disappeared after
//! inventory. Keep the draft here until the live options confirm its route.
use {
    crate::{Chat, Phase, State},
    herdr_chat_protocol::{CommandId, OptionCategory, OptionKind, Status},
    moonframe_providers::Handle,
};

pub(crate) const CHANGED: &str =
    "Lumen could not start on the selected model. Review the model and send again.";

#[derive(PartialEq, Eq)]
pub(crate) enum Route {
    // keep-sorted start
    Changed,
    Ready,
    Starting,
    // keep-sorted end
}

impl Chat {
    pub(crate) fn pinned(&self) -> bool {
        self.settings.as_ref().is_some_and(|s| s.pin.is_some())
    }

    pub(crate) fn startup_route(&self) -> Route {
        let Some(expected) = self.settings.as_ref().and_then(|s| s.pin.as_deref()) else {
            return Route::Ready;
        };
        if self.agent != "moltis" {
            return Route::Changed;
        }
        let Some(t) = &self.transcript else {
            return Route::Starting;
        };
        if self.phase != Phase::Live || t.status == Status::Starting {
            return Route::Starting;
        }
        if t.status != Status::Idle || t.session.is_none() {
            return Route::Changed;
        }
        let matches = t.options.iter().any(|option| {
            option.id == "model"
                && option.category == OptionCategory::Model
                && matches!(&option.kind, OptionKind::Select { current, .. } if current == expected)
        });
        if matches {
            Route::Ready
        } else {
            Route::Changed
        }
    }

    pub(crate) fn reject_start(&mut self, refused: &mut Vec<CommandId>) {
        refused.extend(self.held.iter().map(|(id, _)| *id));
        refused.extend(self.uploading());
        self.drop_waiting();
        self.settings = None;
        self.validation = None;
    }
}

impl State {
    pub(crate) fn cancel_start(&mut self, host: &Handle, id: &str, owner: &str) -> bool {
        let Some(chat) = self.chat_mut(id) else {
            return false;
        };
        if chat.owner != owner || !chat.pinned() || chat.waiting() == 0 {
            return false;
        }
        let mut refused = Vec::new();
        chat.reject_start(&mut refused);
        for id in refused {
            self.refuse(host, id, "Cancelled before the model was confirmed.");
        }
        true
    }
}
