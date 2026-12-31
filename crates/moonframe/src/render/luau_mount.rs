//! `ui.luau`: a component run from source text. It draws what the component
//! last drew, as if a mod of its own (`<mod>/luau:<id>`) drew it, so its
//! controls reach only the component; or, until the mod trusts or the
//! person runs it, its source with a Run button.

use {
    super::{styling::*, *},
    gpui_kit::component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    moonframe_core::{LuauMount, luau_mount::Shown},
};

/// The tallest the source shows before it scrolls.
const CODE_HEIGHT: f32 = 240.;

impl<'w> Draw<'w> for LuauMount {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Luau, &self.look, false, place);
        let theme = cx.theme();
        let frame = div()
            .id(place.id())
            .flex()
            .flex_col()
            .min_w_0()
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        match painter.workspace.luau(place.owner, self) {
            Shown::Drawn { key, tree } => {
                let root = place.mounted(key);
                // Clipped to its box: nothing it floats covers, or takes
                // clicks meant for, the page around it.
                frame
                    .overflow_hidden()
                    .child(tree.draw(painter, &root, cx))
                    .into_any_element()
            },
            // Brief, and nothing yet to lay out: an empty box until it draws.
            Shown::Starting => frame.into_any_element(),
            Shown::Code => {
                let owner = place.owner.to_owned();
                let mount = self.clone();
                let run = Button::new(SharedString::from(format!("{}/run", place.path)))
                    .small()
                    .primary()
                    .label("Run")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.luau_run(&owner, &mount, cx);
                    }));
                frame
                    .gap_1()
                    .child(bar(
                        "Not run yet: press Run to run this component.",
                        run,
                        theme,
                    ))
                    .child(code(&self.source, place, theme))
                    .into_any_element()
            },
            Shown::Failed { key, error } => frame
                .gap_1()
                .child(bar(error, again(key, "Run again", place, cx), theme))
                .into_any_element(),
            Shown::Paused { key } => frame
                .child(bar(
                    "Paused to make room for others.",
                    again(key, "Resume", place, cx),
                    theme,
                ))
                .into_any_element(),
        }
    }
}

/// A line saying what is going on, with its button at the end.
fn bar(text: &str, button: Button, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text.to_owned()),
        )
        .child(button)
}

/// Starts the component at `key` over.
fn again(key: &str, label: &'static str, place: &Place, cx: Cx) -> Button {
    let key = key.to_owned();
    Button::new(SharedString::from(format!("{}/again", place.path)))
        .small()
        .outline()
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| this.luau_restart(&key, cx)))
}

/// The source, as code, scrolling past [`CODE_HEIGHT`].
fn code(source: &str, place: &Place, theme: &Theme) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{}/code", place.path)))
        .max_h(px(CODE_HEIGHT))
        .overflow_y_scroll()
        .p_2()
        .rounded(theme.radius)
        .bg(theme.muted)
        .font_family(theme.mono_font_family.clone())
        .text_xs()
        .whitespace_normal()
        .child(source.to_owned())
}
