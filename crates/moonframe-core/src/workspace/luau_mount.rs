//! The workspace's side of `ui.luau` components ([`crate::luau_mount`]):
//! what each shows, the messages their controls send, and what they send
//! their mods.

use {
    super::*,
    crate::{
        Action, LuauMount,
        luau_mount::{Shown, Waker},
    },
};

impl Workspace {
    /// What the `ui.luau` `mount`, drawn by `owner`, shows this frame. A
    /// new one loads after the frame ([`Self::luau_after_frame`]).
    pub fn luau(&self, owner: &str, mount: &LuauMount) -> Shown<'_> {
        self.luau.show(owner, mount)
    }

    /// Starts what the last frame's `ui.luau` components asked for; true
    /// when there was any.
    pub fn luau_after_frame(&mut self) -> bool {
        if !self.luau.wants_frame_work() {
            return false;
        }
        self.luau.after_frame(&self.stylesheet);
        true
    }

    /// Called from the worker thread when a component drew or sent: the
    /// app then calls [`Self::luau_poll`].
    pub fn set_luau_waker(&mut self, waker: Waker) {
        self.luau.set_waker(waker);
    }

    /// Applies what the components did since the last poll, delivering what
    /// they sent their mods; true when the window should draw again.
    pub fn luau_poll(&mut self) -> bool {
        let (drawn, sent) = self.luau.poll();
        let delivered = !sent.is_empty();
        for delivery in sent {
            self.send(&delivery.from, &delivery.to, delivery.msg);
        }
        drawn || delivered
    }

    /// The person pressed Run on a component `owner` draws: its hash runs
    /// there this session, and `owner` hears its `run` message, with `hash`
    /// added, to keep the approval.
    pub fn luau_run(&mut self, owner: &str, mount: &LuauMount) {
        self.luau.approve(owner, &mount.hash);
        if let Some(run) = &mount.run {
            let hash = BTreeMap::from([("hash".to_owned(), Data::from(mount.hash.as_str()))]);
            self.send(owner, owner, crate::with_fields(run, hash));
        }
    }

    /// Runs the component at `key` again from the start.
    pub fn luau_restart(&mut self, key: &str) {
        self.luau.restart(key, &self.stylesheet);
    }

    /// A control in the component at `key` was used: only a message to the
    /// component itself goes anywhere. It runs no app command, opens no
    /// window and drives no browser.
    pub(super) fn luau_control(&mut self, key: &str, action: &Action) {
        match action {
            Action::Send { to, msg } if to.as_deref().is_none_or(|to| to == key) => {
                self.luau.message(key, msg.clone());
            },
            _ => tracing::debug!(%key, "a ui.luau control's action was refused"),
        }
    }

    /// A message for the component at `key`: from itself, or from the mod
    /// that drew it. Anyone else's is dropped.
    pub(super) fn luau_message(&mut self, from: &str, key: &str, msg: Data) {
        if from == key || self.luau.owner_of(key) == Some(from) {
            self.luau.message(key, msg);
        }
    }
}
