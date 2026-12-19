//! Report workspace changes even when the window is behind another one.
//! Only active inspector picks need to keep tracking independently drawn frames.

use {super::*, crate::live::TICK};

impl MoonframeApp {
    pub(super) fn schedule_report(&mut self, cx: &mut Context<Self>) {
        let inspecting = self.inspector.selected.is_some() && !self.inspector.superseded;
        if !self.live.schedule(inspecting) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TICK).await;
            let _ = this.update(cx, |this, cx| {
                let retry = this.live.retry_needed(&this.workspace);
                if this.refresh_selection() {
                    cx.notify();
                }
                if retry || (this.inspector.selected.is_some() && !this.inspector.superseded) {
                    this.schedule_report(cx);
                }
            });
        })
        .detach();
    }
}
