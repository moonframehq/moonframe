//! `app:variants`: a live variant opened from the Variants tab's Try live.
//! A mod may mount its own copy of the tab's mod and send what the tab
//! sends, so the window never opens one on a mod's word alone: it asks the
//! user first, in a system dialog no mod can answer, one at a time and at
//! most two in ten seconds.

use {
    super::*,
    moonframe_core::TryVariant,
    std::sync::atomic::{AtomicBool, Ordering},
};

/// A dialog is up: what else arrives meanwhile is refused, not queued.
static ASKING: AtomicBool = AtomicBool::new(false);

impl MoonframeApp {
    pub(super) fn variants_request(
        &mut self,
        from: &str,
        asked: TryVariant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = self.folders.own();
        let refuse = |this: &mut Self, problem: String| {
            this.workspace
                .refuse(from, Error::new(format!("`app:variants`: {problem}")));
        };
        let label =
            match crate::variants::check_try(from, &asked.dir, &asked.variant, own.as_deref()) {
                Ok(label) => label,
                Err(problem) => return refuse(self, problem),
            };
        // One dialog at a time, and only a few in a while, however often
        // a mod asks.
        if !self.alerts.may_ask_to_try() {
            return refuse(
                self,
                "asked too often; try again in a few seconds".to_owned(),
            );
        }
        if ASKING.swap(true, Ordering::SeqCst) {
            return refuse(
                self,
                "the user is already being asked to open one".to_owned(),
            );
        }
        let answers = &["Open", "Cancel"];
        let detail = format!(
            "It runs this app as that version, from {}, in a window of its own that keeps nothing.",
            asked.dir
        );
        let answer = window.prompt(
            PromptLevel::Info,
            &format!("Open variant {label} live?"),
            Some(&detail),
            answers,
            cx,
        );
        let from = from.to_owned();
        cx.spawn(async move |this, cx| {
            let open = answer.await.ok() == Some(0);
            ASKING.store(false, Ordering::SeqCst);
            if !open {
                return;
            }
            let opened =
                crate::variants::try_from_window(&from, &asked.dir, &asked.variant, own.as_deref());
            if let Err(problem) = opened {
                let _ = this.update(cx, |this, _| {
                    this.workspace
                        .refuse(&from, Error::new(format!("`app:variants`: {problem}")));
                });
            }
        })
        .detach();
    }
}
