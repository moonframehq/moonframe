//! The newer release an automatic check found, offered in a small pill at
//! the top of the window, over the title bar rather than in the layout: it
//! moves nothing and takes no focus, and stays until the user takes the
//! update or says Later. The look is `components/update-pill`'s, which an
//! app draws for an offer of its own.

use {
    super::{super::problems::icon, *},
    gpui_kit::component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
};

/// Over the shell and its popovers, under overlays and the inspector, as the
/// problems' pill.
const PRIORITY: usize = 2;

impl MoonframeApp {
    /// Offers `release` in the pill, unless the user said Later to it.
    pub(crate) fn offer_update(&mut self, release: crate::update::Release, cx: &mut Context<Self>) {
        let known = self.updating.offer.as_ref() == Some(&release);
        // One may be installing already, taken from the pill as this check ran.
        let installing = matches!(self.updating.step, Step::Installing { .. });
        if known || installing || crate::update::put_off(&release.version) {
            return;
        }
        self.updating.offer = Some(release);
        cx.notify();
    }

    /// Puts `version` off until a newer one is out, or with `None` offers
    /// any again.
    pub(super) fn put_off_update(&mut self, version: Option<String>, cx: &mut Context<Self>) {
        let keep = crate::update::later(version);
        cx.background_executor()
            .spawn(async move { keep() })
            .detach();
        cx.notify();
    }

    /// The pill, while there is an update to offer; `lower` where the
    /// problems' pill has the top.
    pub(in crate::app) fn update_pill(
        &self,
        lower: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let release = self.updating.offer.as_ref()?;
        let source = crate::update::source();
        // Later in another window, or in the dialog, answers for this one.
        if crate::update::put_off(&release.version) {
            return None;
        }
        let theme = cx.theme();
        let text = format!("{} {} is available", crate::title(), release.version);
        let page = release.page.clone();
        let version = release.version.clone();
        let taken = release.clone();
        let take = if let Some(source) = source.filter(|source| release.installable(source)) {
            Some(
                Button::new("update-install")
                    .label("Update")
                    .tooltip("Download it, then start again")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.install_update(taken.clone(), source.clone(), cx);
                    })),
            )
        } else {
            release.asset.as_ref().map(|asset| {
                let url = asset.url.clone();
                Button::new("update-download")
                    .label("Download")
                    .on_click(move |_, _, cx| cx.open_url(&url))
            })
        };
        let pill = div()
            .id("update-pill")
            .debug_selector(|| "update-pill".into())
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .pl_2p5()
            .pr_1()
            .py_0p5()
            .rounded_full()
            .border_1()
            .border_color(theme.primary.opacity(0.4))
            .bg(theme.background)
            .shadow_md()
            .text_xs()
            .text_color(theme.foreground)
            .child(icon("rocket").xsmall().text_color(theme.primary))
            .child(div().whitespace_nowrap().child(text))
            .child(
                Button::new("update-notes")
                    .xsmall()
                    .ghost()
                    .label("What's new")
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
            .children(take.map(|take| take.xsmall().primary().rounded_full()))
            .child(
                Button::new("update-later")
                    .debug_selector(|| "update-later".into())
                    .xsmall()
                    .ghost()
                    .rounded_full()
                    .icon(icon("close"))
                    .tooltip("Later")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.updating.offer = None;
                        this.put_off_update(Some(version.clone()), cx);
                    })),
            )
            .child(crate::browser::cover());
        Some(
            deferred(
                div()
                    .absolute()
                    .top(px(if lower {
                        34.
                    } else {
                        5.
                    }))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(pill),
            )
            .with_priority(PRIORITY)
            .into_any_element(),
        )
    }
}
