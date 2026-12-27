//! What can be connected: what the app's services offer, drawn here as no mod
//! is told of it, then the app's own page.

use super::*;

impl ConnectionsPage {
    /// The page, with `content` the app's own below what the services offer.
    pub(in crate::settings_window) fn adding(
        &self,
        content: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let listed = self.listed.as_deref().unwrap_or_default();
        let nothing = content.is_none() && available(listed).next().is_none();
        let problem = self.problem.as_ref().and_then(|(failed, why)| {
            available(listed)
                .any(|(key, _)| key == *failed)
                .then(|| why.clone())
        });
        let rows = available(listed)
            .enumerate()
            .map(|(index, (key, connection))| self.offered(index, key, connection, cx));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("add-back")
                            .debug_selector(|| "add-back".to_owned())
                            .small()
                            .ghost()
                            .icon(Icon::default().path("icons/chevron-left.svg"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AddAsked::Done))),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Add a connection"),
                    ),
            )
            .when(available(listed).next().is_some(), |page| {
                page.child(
                    div()
                        .flex_none()
                        // As the app's page below pads its own rows.
                        .px(px(16.))
                        .pb_2()
                        .child(
                            div()
                                .px(px(12.))
                                .pt_1()
                                .pb_1()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("On this computer"),
                        )
                        .children(rows),
                )
            })
            .when_some(problem, |page, problem| {
                page.child(
                    div()
                        .debug_selector(|| "connection-problem".to_owned())
                        .flex_none()
                        .px(px(28.))
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(problem),
                )
            })
            .when(nothing, |page| {
                page.child(
                    div()
                        .px(px(28.))
                        .child(muted("There is nothing else to connect.", cx)),
                )
            })
            .children(
                content.map(|content| div().flex_1().min_h_0().flex().flex_col().child(content)),
            )
    }

    fn offered(&self, index: usize, key: Key, connection: &Connection, cx: &Context<Self>) -> Div {
        div()
            .px(px(12.))
            .py(px(9.))
            .rounded(px(10.))
            .hover(|row| row.bg(cx.theme().list_hover))
            .flex()
            .items_center()
            .gap_3()
            .child(tile(connection, 32., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(connection.title.clone()),
            )
            .child(
                Button::new(("offered", index))
                    .debug_selector(move || format!("offered-{index}"))
                    .small()
                    .h(px(28.))
                    .px(px(10.))
                    .outline()
                    .label("Add")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act_on(key.clone(), Act::Connect, cx);
                    })),
            )
    }
}

/// Those the user could add.
fn available(listed: &[Listed]) -> impl Iterator<Item = (Key, &Connection)> {
    all(listed).filter(|(_, connection)| !connection.added())
}
