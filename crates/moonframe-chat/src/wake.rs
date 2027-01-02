//! `[settings] wakes`: a chat whose program ended while the app was closed (the
//! computer restarted) has no transcript to show until its agent's session is
//! loaded again, so it is resumed as the user
//! opens it (`wake = true` beside `focus`: showing it alone starts nothing, as
//! others than the user may ask a mod to show a chat). One that ended while
//! the app ran stays ended, at later launches too, for the user to resume.
use {
    super::{Chats, Phase, lock},
    moonframe_providers::Handle,
};

/// Why a chat did that ran as the app closed, and no longer does at launch.
pub(super) const ASLEEP: &str = "the chat ended while the app was closed";

impl Chats {
    /// Resumes chat `id`, which its starter `owner` shows, if it slept
    /// through the app being closed.
    pub(super) fn wake(&mut self, host: &Handle, owner: &str, id: &str) {
        if !self.wakes || self.program.is_none() {
            return;
        }
        let mut state = lock(&self.state);
        let checking = state.setup.checking_moltis.contains(id);
        let asleep = state.chat(id).is_some_and(|chat| {
            chat.owner == owner
                && chat.session.is_some()
                && (checking || matches!(&chat.phase, Phase::Ended(why) if why == ASLEEP))
        });
        if !asleep {
            return;
        }
        if checking || state.moltis_paused(id) {
            if (checking || state.setup.first_look())
                && !state.setup.wake_moltis.iter().any(|(_, chat)| chat == id)
            {
                state.setup.wake_moltis.push((owner.into(), id.into()));
            }
            return;
        }
        drop(state);
        if let Err(error) = self.resume(host, owner, id) {
            tracing::warn!("chat: cannot resume {id}: {error}");
        }
    }
}
