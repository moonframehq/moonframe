//! The app's side of `ui.luau` components: woken by their worker thread,
//! it hands their views to the window and what they sent to their mods.

use {
    super::MoonframeApp,
    futures::StreamExt as _,
    gpui_kit::Context,
    moonframe_core::{LuauMount, luau_mount::Waker},
    std::sync::Arc,
};

impl MoonframeApp {
    /// Takes what the components did; draws again when one drew or sent.
    fn luau_poll(&mut self, cx: &mut Context<Self>) {
        if self.workspace.luau_poll() {
            self.flush("luau", cx);
        }
    }

    /// The person pressed Run on a component `owner` draws.
    pub(crate) fn luau_run(&mut self, owner: &str, mount: &LuauMount, cx: &mut Context<Self>) {
        self.workspace.luau_run(owner, mount);
        self.flush(owner, cx);
    }

    /// The person asked a failed or paused component to run again.
    pub(crate) fn luau_restart(&mut self, key: &str, cx: &mut Context<Self>) {
        self.workspace.luau_restart(key);
        cx.notify();
    }
}

/// A callback for the worker: each call polls on the next turn, and a burst
/// of calls polls once.
pub(super) fn wake(cx: &mut Context<MoonframeApp>) -> Waker {
    let (sender, mut woken) = futures::channel::mpsc::unbounded::<()>();
    cx.spawn(async move |this, cx| {
        while woken.next().await.is_some() {
            while woken.try_recv().is_ok() {}
            if this.update(cx, |app, cx| app.luau_poll(cx)).is_err() {
                break;
            }
        }
    })
    .detach();
    Arc::new(move || {
        let _ = sender.unbounded_send(());
    })
}
