//! Saying why an app cannot open, in a window of its own that has its name.

use gpui_kit::{
    App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window, WindowBounds,
    WindowHandle, WindowOptions,
    component::{ActiveTheme as _, Root, Theme, button::Button},
    div,
    prelude::FluentBuilder as _,
    px, size,
};

/// Why an app cannot open: a sentence for the person, and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    pub fix: Option<String>,
}

impl Problem {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: None,
        }
    }

    pub fn with_fix(self, fix: Option<impl Into<String>>) -> Self {
        Self {
            fix: fix.map(Into::into),
            ..self
        }
    }

    /// As it is shown: in whole sentences, wherever its words came from.
    pub(super) fn shown(self) -> Self {
        Self {
            message: sentence(&self.message),
            fix: self.fix.as_deref().map(sentence),
        }
    }
}

/// `text` from a capital to a period. A first word that is a file or code
/// stays as it is written.
fn sentence(text: &str) -> String {
    let text = text.trim();
    let first = text.split_whitespace().next().unwrap_or_default();
    let plain = first.trim_end_matches([',', ':', ';', '.']);
    let mut rest = text.chars();
    let mut said = match rest.next() {
        Some(letter)
            if plain
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '\'' | '’')) =>
        {
            letter.to_uppercase().chain(rest).collect()
        },
        _ => text.to_owned(),
    };
    if !text.is_empty() && !text.ends_with(['.', '!', '?', '…']) {
        said.push('.');
    }
    said
}

struct Notice(Problem);

impl Render for Notice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let text = div()
            .id("player-problem")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(heading()),
            )
            .child(self.0.message.clone())
            .when_some(self.0.fix.clone(), |text, fix| {
                text.child(div().text_color(muted).child(fix))
            });
        let quit = Button::new("quit")
            .label("Quit")
            .on_click(|_, _, cx| cx.quit());
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(text)
            .child(
                div().flex().justify_end().child(
                    div()
                        .debug_selector(|| "problem-quit".to_owned())
                        .child(quit),
                ),
            )
    }
}

pub(super) fn heading() -> String {
    format!("“{}” cannot open", crate::title())
}

/// Shows `problem`, then hands `opened` the window.
pub(crate) fn show(
    problem: Problem,
    opened: impl FnOnce(gpui_kit::Result<WindowHandle<Root>>, &mut App) + 'static,
    cx: &mut App,
) {
    let mut options = crate::cli::framed(moonframe_core::Chrome::default());
    if let Some(titlebar) = &mut options.titlebar {
        titlebar.title = Some(crate::title().into());
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(460.), px(240.)),
            cx,
        ))),
        window_min_size: Some(size(px(320.), px(180.))),
        focus: !crate::background(),
        app_id: Some(crate::app_id()),
        ..options
    };
    crate::opening::window(
        options,
        move |window, cx| {
            // No stylesheet loaded, so nothing else chose light or dark.
            Theme::sync_system_appearance(Some(window), cx);
            let notice = cx.new(|cx| {
                cx.observe_window_appearance(window, |_, window, cx| {
                    Theme::sync_system_appearance(Some(window), cx);
                })
                .detach();
                Notice(problem)
            });
            cx.new(|cx| Root::new(notice, window, cx))
        },
        opened,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn a_problem_reads_as_sentences() {
        for (given, shown) in [
            (
                "this app is missing LICENSE",
                "This app is missing LICENSE.",
            ),
            (
                "Quit it, then open it again.",
                "Quit it, then open it again.",
            ),
            ("élan", "Élan."),
            (
                "main.luau:1 cannot be shown",
                "main.luau:1 cannot be shown.",
            ),
            ("`view` is missing", "`view` is missing."),
            ("", ""),
        ] {
            assert_eq!(sentence(given), shown);
        }
    }
}
