//! The page while nothing is connected: what it looks like in use, faded,
//! and the way to add the first one.

use super::*;

/// Made up, and faded more the further down.
struct Example {
    title: &'static str,
    about: &'static str,
    icon: &'static str,
    color: &'static str,
    /// Who can use it, and the icon beside that.
    who: (&'static str, &'static str),
    opacity: f32,
}

const EXAMPLES: [Example; 3] = [
    Example {
        title: "Fastmail",
        about: "Reads your mail, sends once you approve",
        icon: "mail",
        color: "#3b82f6",
        who: ("Asks for each chat", "icons/message-square.svg"),
        opacity: 0.55,
    },
    Example {
        title: if cfg!(target_os = "macos") {
            "This Mac's calendars"
        } else {
            "Your calendars"
        },
        about: "Shows your events, can't change them",
        icon: "calendar-days",
        color: "#ef4444",
        who: ("The agents", "icons/sparkles.svg"),
        opacity: 0.38,
    },
    Example {
        title: "Linear",
        about: "Tools for your issues and projects",
        icon: "square-kanban",
        color: "#5e6ad2",
        who: ("Every chat", "icons/globe.svg"),
        opacity: 0.22,
    },
];

/// How wide the column of who can use each is.
const WHO: Pixels = px(160.);

impl ConnectionsPage {
    /// Whether every service answered, and the user added nothing. One that
    /// can't be read may have some.
    pub(super) fn empty(&self) -> bool {
        !self.unanswered()
            && self.listed.iter().all(|listed| listed.connections.is_ok())
            && added(&self.listed).next().is_none()
    }

    /// Whether it is too early to tell if the user added any. A read that is
    /// slow says so in the list.
    pub(super) fn undecided(&self) -> bool {
        self.unanswered()
            && !self.slow
            && self.listed.iter().all(|listed| listed.connections.is_ok())
            && added(&self.listed).next().is_none()
    }

    /// Asks, while the page is empty, whether other apps here have something
    /// to import.
    pub(super) fn look_elsewhere(&mut self, cx: &mut Context<Self>) {
        if self.looking || !self.empty() {
            return;
        }
        self.looking = true;
        let connections = self.connections.clone();
        self.on_thread(
            move || connections.importable(),
            |this, found, cx| {
                this.looking = false;
                let found = found.unwrap_or_default();
                if this.importable != found {
                    this.importable = found;
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(super) fn examples(&self, named: bool, cx: &Context<Self>) -> Stateful<Div> {
        let open = |button: Button| {
            button
                .small()
                .h(px(28.))
                .px(px(10.))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(AddAsked::Open)))
        };
        div()
            .id("connections-empty")
            .debug_selector(|| "connections-empty".to_owned())
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .pt_4()
            .pb_6()
            .flex()
            .flex_col()
            // The window's bar names the page, where it has one.
            .when(named, |page| {
                page.child(
                    div()
                        .flex_none()
                        .pb_2()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("Connections"),
                )
            })
            .child(
                muted(
                    "Mail, calendars and tools your chats can use. You are asked before a chat \
                     reads an account; tool servers (MCP) are open to every chat.",
                    cx,
                )
                .flex_none(),
            )
            .child(
                div()
                    .flex_none()
                    .pt_4()
                    .pb(px(6.))
                    .px_2()
                    .flex()
                    .gap_3()
                    .child(muted("Connection", cx).flex_1())
                    .child(muted("Who can use it", cx).flex_none().w(WHO)),
            )
            .children(EXAMPLES.iter().map(|example| row(example, cx)))
            .child(
                div()
                    .flex_none()
                    .pt(px(18.))
                    .flex()
                    .justify_center()
                    .gap_2()
                    .child(
                        open(Button::new("add-connection"))
                            .debug_selector(|| "add-connection".to_owned())
                            .primary()
                            .icon(Icon::default().path("icons/plus.svg"))
                            .label("Add connection"),
                    )
                    // Add lists those first.
                    .when(self.importable, |buttons| {
                        buttons.child(
                            open(Button::new("import-connections"))
                                .debug_selector(|| "import-connections".to_owned())
                                .outline()
                                .icon(Icon::default().path("icons/download.svg"))
                                .label("Import from other apps"),
                        )
                    }),
            )
    }
}

fn row(example: &Example, cx: &App) -> Div {
    let theme = cx.theme();
    let (who, icon) = example.who;
    let shown = Connection {
        icon: example.icon.to_owned(),
        color: Some(example.color.to_owned()),
        ..Connection::default()
    };
    div()
        .flex_none()
        .px_2()
        .py(px(10.))
        .flex()
        .items_center()
        .gap_3()
        .border_t_1()
        .border_color(theme.border)
        .opacity(example.opacity)
        .child(tile(&shown, 34., cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(example.title),
                )
                .child(muted(example.about, cx).truncate()),
        )
        .child(
            div().flex_none().w(WHO).flex().child(
                div()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(7.))
                    .bg(theme.muted_foreground.opacity(0.14))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Icon::default()
                            .path(icon)
                            .size(px(12.))
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    )
                    .child(muted(who, cx)),
            ),
        )
}
