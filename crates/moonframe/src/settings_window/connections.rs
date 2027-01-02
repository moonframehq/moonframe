//! Settings' page of connections: each one the user added at the left, and at
//! the right what it is, who may read it, and how to end it. What could be
//! added shows only once they press Add. With none yet, examples show instead.

use {
    crate::{connection_access::one_line, window_bar},
    futures::{
        StreamExt as _,
        channel::{mpsc::unbounded, oneshot},
    },
    gpui_kit::{
        component::{
            ActiveTheme as _, Colorize as _, Disableable as _, Icon, Sizable as _,
            button::{Button, ButtonVariants as _},
            switch::Switch,
        },
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_connections::{Act, Connection, Connections, Listed, Reader, State, Who},
    std::collections::HashMap,
};

// keep-sorted start
mod adding;
mod disk;
mod empty;
mod reading;
mod tools;
// keep-sorted end

/// What the page asks of the window: to show what can be added, or no longer.
pub(super) enum AddAsked {
    Done,
    Open,
}

impl EventEmitter<AddAsked> for ConnectionsPage {}

/// A connection by its service and its own id.
type Key = (String, String);

/// Why an act failed, and on which connection.
struct Problem {
    key: Key,
    /// It was to add it: Add says so even if it is among the added ones now,
    /// as one whose choice could not be saved is.
    adding: bool,
    why: String,
}

pub(super) struct ConnectionsPage {
    connections: Connections,
    /// The window has a bar that names this page.
    barred: bool,
    /// The services there are, in the order they show.
    services: Vec<String>,
    /// What each that answered has, in that order.
    listed: Vec<Listed>,
    selected: Option<Key>,
    /// The services being read, and whether to read each again after.
    reading: HashMap<String, bool>,
    /// How much disk space each takes.
    disk: disk::Disk,
    tools: tools::Panel,
    /// The first read took long enough to say so.
    slow: bool,
    /// Other apps here have some to import, as last looked, and whether that
    /// is being looked at now.
    importable: bool,
    looking: bool,
    /// A switch the user turned, until its service was read again.
    turned: Option<(Key, Act)>,
    /// An act is under way: one at a time.
    busy: bool,
    /// Asks whether to disconnect the selected one.
    confirm: bool,
    /// Why the last act failed, and on which.
    problem: Option<Problem>,
}

impl ConnectionsPage {
    pub(super) fn new(connections: Connections, barred: bool, cx: &mut Context<Self>) -> Self {
        let (wake, mut woken) = unbounded();
        let watching = connections.watch(move || {
            let _ = wake.unbounded_send(());
        });
        cx.spawn(async move |this, cx| {
            let _watching = watching;
            while woken.next().await.is_some() {
                if this.update(cx, Self::read).is_err() {
                    return;
                }
            }
        })
        .detach();
        Self::say_if_slow(cx);
        Self {
            connections,
            barred,
            services: Vec::new(),
            listed: Vec::new(),
            selected: None,
            reading: HashMap::new(),
            disk: disk::Disk::default(),
            tools: tools::Panel::default(),
            slow: false,
            importable: false,
            looking: false,
            turned: None,
            busy: false,
            confirm: false,
            problem: None,
        }
    }

    /// The list or Add takes the window: what failed before is over, and what
    /// each connection is may have changed.
    pub(super) fn enter(&mut self, cx: &mut Context<Self>) {
        self.disk.hidden = false;
        self.problem = None;
        self.read(cx);
    }

    /// [`Self::enter`], for Add.
    pub(super) fn enter_add(&mut self, cx: &mut Context<Self>) {
        self.enter(cx);
        self.disk.hidden = true;
    }

    /// Runs `work` on a thread of its own: it may wait for minutes on the
    /// user, which would hold up the app's few background threads. `then`
    /// draws the page again if it changed.
    fn on_thread<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut Self, Option<T>, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) {
        let (finish, finished) = oneshot::channel();
        let started = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                let _ = finish.send(work());
            });
        if let Err(error) = started {
            tracing::warn!("cannot read the connections: {error}");
        }
        cx.spawn(async move |this, cx| {
            let done = finished.await.ok();
            let _ = this.update(cx, |this, cx| then(this, done, cx));
        })
        .detach();
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        if let Some(key) = self.selected.clone() {
            self.act_on(key, act, cx);
        }
    }

    fn act_on(&mut self, (service, id): Key, act: Act, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.confirm = false;
        self.problem = None;
        let connections = self.connections.clone();
        let key = (service.clone(), id.clone());
        let adding = act == Act::Connect;
        let turned = self.turned(&key, &act);
        self.on_thread(
            move || connections.act(&service, &id, act),
            move |this, done, cx| {
                this.busy = false;
                this.problem = done
                    .unwrap_or_else(|| Err("it stopped before it was done".to_owned()))
                    .err()
                    .map(|why| Problem { key, adding, why });
                // An earlier switch may still wait for its service to be read.
                if turned && this.problem.is_some() {
                    this.turn_back();
                }
                // A service that says nothing of its change shows it too.
                this.read(cx);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    /// Closes the question, if one is open.
    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        std::mem::take(&mut self.confirm)
    }

    fn list(&self, named: bool, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let rows = added(&self.listed)
            .enumerate()
            .map(|(index, (key, connection))| {
                let shown = self.selected.as_ref() == Some(&key);
                let (line, tone) = summary(connection);
                div()
                    .id(("connection", index))
                    .debug_selector(move || format!("connection-{index}"))
                    .p(px(10.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(10.))
                    .when(shown, |row| row.bg(theme.list_active))
                    .when(!shown, |row| row.hover(|row| row.bg(theme.list_hover)))
                    .child(tile(connection, 36., cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(connection.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(if tone {
                                        theme.warning
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(line),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(key.clone());
                        this.confirm = false;
                        this.problem = None;
                        cx.notify();
                    }))
            });
        // A service that does not answer says so where its rows would be.
        let silent = self.listed.iter().filter_map(|listed| {
            let problem = listed.connections.as_ref().err()?;
            Some(
                div()
                    .debug_selector(|| "service-problem".to_owned())
                    .p(px(10.))
                    .text_sm()
                    .text_color(theme.warning)
                    .child(problem.clone()),
            )
        });
        div()
            .flex_none()
            .w(px(264.))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(theme.border)
            .child(
                // The button ends where the rows' highlight does.
                div()
                    .flex_none()
                    .pl(px(18.))
                    .pr_2()
                    .pt_4()
                    .pb_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    // The window's bar names the page, where it has one.
                    .child(div().when(named, |title| {
                        title
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Connections")
                    }))
                    .child(
                        Button::new("add-connection")
                            .debug_selector(|| "add-connection".to_owned())
                            .small()
                            .outline()
                            .label("Add")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(AddAsked::Open))),
                    ),
            )
            .child(
                div()
                    .id("connections-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows)
                    .children(silent)
                    .when(self.slow && self.unanswered(), |rows| {
                        rows.child(
                            div()
                                .debug_selector(|| "connections-slow".to_owned())
                                .p(px(10.))
                                .child(muted("Still reading your connections…", cx)),
                        )
                    }),
            )
    }

    fn details(&self, connection: &Connection, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let about = [
            connection.account.clone(),
            (connection.read_only).then(|| "Read only".to_owned()),
        ];
        let about: Vec<String> = about.into_iter().flatten().collect();
        div()
            .id("connection-details")
            .size_full()
            .overflow_y_scroll()
            .p_5()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(tile(connection, 44., cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child(connection.title.clone()),
                            )
                            .child(muted(about.join(" · "), cx)),
                    )
                    .children(connection.on.map(|on| {
                        div()
                            .flex_none()
                            .debug_selector(|| "connection-on".to_owned())
                            .child(
                                Switch::new("connection-on")
                                    .checked(on)
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        this.act(Act::Turn(*on), cx);
                                    })),
                            )
                    })),
            )
            .child(
                div()
                    .pt_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        (connection.facts.iter())
                            .map(|fact| fact_row(fact.label.clone(), fact.value.clone(), cx)),
                    )
                    .child(
                        fact_row("Disk space".to_owned(), self.disk_words(), cx)
                            .debug_selector(|| "connection-disk".to_owned()),
                    ),
            )
            .when_some(self.trouble(connection), |page, trouble| {
                page.child(
                    div()
                        .debug_selector(|| "connection-problem".to_owned())
                        .pt_4()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(trouble),
                )
            })
            .when_some(connection.tools.as_ref(), |page, tools| {
                page.child(self.tool_settings(connection, tools, cx))
            })
            .when(for_everyone(connection), |page| {
                page.child(
                    div()
                        .pt_5()
                        .child("Every chat can use it")
                        .child(muted("Without asking you", cx)),
                )
            })
            .when(!connection.readers.is_empty(), |page| {
                page.child(
                    div()
                        .pt_5()
                        .pb_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child("Can use it"),
                )
                .children(
                    (connection.readers.iter().enumerate())
                        .map(|(index, reader)| self.reader(index, reader, cx)),
                )
            })
            .child(div().flex_1().min_h(px(16.)))
            .child(self.ending(connection, cx))
    }

    /// What is wrong with the one that shows: why the last act on it failed,
    /// or its own trouble, which was there before.
    fn trouble(&self, connection: &Connection) -> Option<String> {
        self.failed().or_else(|| match &connection.state {
            State::Failed(why) => Some(why.clone()),
            _ => None,
        })
    }

    /// Why the last act on the selected one failed.
    fn failed(&self) -> Option<String> {
        (self.problem.as_ref())
            .filter(|problem| self.selected.as_ref() == Some(&problem.key))
            .map(|problem| problem.why.clone())
    }

    /// Beside the list while none of it shows.
    fn nothing(&self, cx: &Context<Self>) -> Div {
        let unread = (self.listed.iter()).any(|listed| listed.connections.is_err());
        div()
            .p_5()
            .flex()
            .flex_col()
            .gap_2()
            // The one it was on may be of a service that can't be read now.
            .when_some(self.failed(), |side, why| {
                side.child(
                    div()
                        .debug_selector(|| "connection-problem".to_owned())
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(why),
                )
            })
            .map(|side| {
                if unread {
                    // The list says why, where they would be.
                    let text = muted("Not all connections could be read.", cx);
                    return side.child(
                        div()
                            .debug_selector(|| "connections-unread".to_owned())
                            .child(text),
                    );
                }
                side
            })
    }

    fn reader(&self, index: usize, reader: &Reader, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let (icon, title, detail) = match &reader.who {
            Who::Agents => (
                "icons/sparkles.svg",
                format!("{}'s agents", crate::title()),
                "What they read goes to the company that runs their model".to_owned(),
            ),
            Who::Part(name) => {
                // A mod picks its own title, so its name is there too.
                let chat = crate::app::plugins::chat_title(name, cx);
                let (title, detail) = match (chat, crate::app::plugins::mod_title(name, cx)) {
                    (Some(title), _) => (one_line(&title), format!("Chat, {name}")),
                    (None, Some(title)) => (one_line(&title), format!("The window named {name}")),
                    (None, None) => (one_line(name), "A window of this app".to_owned()),
                };
                ("icons/layout-grid.svg", title, detail)
            },
        };
        let (who, allowed) = (reader.who.clone(), reader.allowed);
        div()
            .py(px(7.))
            .flex()
            .items_center()
            .gap_3()
            .child(
                Icon::default()
                    .path(icon)
                    .size(px(16.))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .child(muted(detail, cx)),
            )
            .child(
                div()
                    .flex_none()
                    .debug_selector(move || format!("reader-{index}"))
                    .child(
                        Switch::new(("reader", index))
                            .checked(allowed)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                let who = who.clone();
                                this.act(Act::Allow { who, allowed: *on }, cx);
                            })),
                    ),
            )
    }

    /// The buttons at the end: to connect it, or to disconnect it, which
    /// asks first.
    fn ending(&self, connection: &Connection, cx: &Context<Self>) -> Div {
        let row = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .when(self.busy, |row| {
                row.debug_selector(|| "connection-busy".to_owned())
            });
        let button = |name: &'static str, label: &'static str| {
            Button::new(name)
                .debug_selector(move || name.to_owned())
                .small()
                .label(label)
                .disabled(self.busy)
        };
        if self.confirm {
            return row
                .child(div().flex_1().child(muted(
                    if connection.everyone {
                        "It goes from every chat, with its sign-in."
                    } else {
                        "Nothing in this app will use it until you allow it again."
                    },
                    cx,
                )))
                .child(
                    button("disconnect-no", "Cancel")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dismiss(cx);
                        })),
                )
                .child(
                    button(
                        "disconnect-yes",
                        if connection.everyone {
                            "Remove"
                        } else {
                            "Disconnect"
                        },
                    )
                    .danger()
                    .on_click(cx.listener(|this, _, _, cx| this.act(Act::Disconnect, cx))),
                );
        }
        let connect = |act: Act, label| {
            button("connect", label)
                .primary()
                .on_click(cx.listener(move |this, _, _, cx| this.act(act.clone(), cx)))
        };
        let ends = connection.state == State::Connected
            || connection.state == State::SignIn
            || connection.everyone
            || !connection.readers.is_empty();
        let form = connection.form;
        row.when(ends, |row| {
            row.child(
                button(
                    "disconnect",
                    if connection.everyone {
                        "Remove…"
                    } else {
                        "Disconnect…"
                    },
                )
                .outline()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm = true;
                    cx.notify();
                })),
            )
        })
        .when(connection.state == State::Available, |row| {
            row.child(connect(Act::Connect, "Connect"))
        })
        .when(connection.state == State::SignIn, |row| {
            if !form {
                return row.child(connect(Act::SignIn, "Sign In"));
            }
            row.child(
                button("connect", "Sign In")
                    .primary()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AddAsked::Open))),
            )
        })
    }
}

/// Every connection with its key, in the order the services came.
fn all(listed: &[Listed]) -> impl Iterator<Item = (Key, &Connection)> {
    listed.iter().flat_map(|listed| {
        (listed.connections.iter().flatten())
            .map(|connection| ((listed.service.clone(), connection.id.clone()), connection))
    })
}

/// Those the user added.
fn added(listed: &[Listed]) -> impl Iterator<Item = (Key, &Connection)> {
    all(listed).filter(|(_, connection)| connection.added())
}

/// Whether every chat can use it as it is now.
fn for_everyone(connection: &Connection) -> bool {
    connection.tools.is_none()
        && connection.everyone
        && connection.on != Some(false)
        && connection.state == State::Connected
}

/// A row's second line, and whether it wants the user's attention.
fn summary(connection: &Connection) -> (String, bool) {
    if connection.on == Some(false) {
        return ("Off".to_owned(), false);
    }
    match &connection.state {
        State::Available => ("Not connected".to_owned(), false),
        State::SignIn => ("Needs sign-in".to_owned(), true),
        State::Failed(_) => ("Not working".to_owned(), true),
        State::Connected if connection.tools.is_some() => ("MCP server".to_owned(), false),
        State::Connected if connection.everyone => ("Every chat".to_owned(), false),
        State::Connected => {
            let agents = connection
                .readers
                .iter()
                .any(|reader| reader.allowed && reader.who == Who::Agents);
            let parts = connection.allowed() - usize::from(agents);
            let parts = match parts {
                0 => None,
                1 => Some("1 window".to_owned()),
                many => Some(format!("{many} windows")),
            };
            let line = match (parts, agents) {
                (Some(parts), true) => format!("{parts} and the agents"),
                (Some(parts), false) => parts,
                (None, true) => "The agents".to_owned(),
                (None, false) => {
                    (connection.account.clone()).unwrap_or_else(|| "Asks for each chat".to_owned())
                },
            };
            (line, false)
        },
    }
}

fn fact_row(label: String, value: String, cx: &App) -> Div {
    div()
        .flex()
        .text_sm()
        .child(
            div()
                .flex_none()
                .w(px(92.))
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().min_w_0().child(value))
}

fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn tile(connection: &Connection, side: f32, cx: &App) -> Div {
    let color = (connection.color.as_deref())
        .and_then(|color| Hsla::parse_hex(color).ok())
        .unwrap_or(cx.theme().primary);
    div()
        .flex_none()
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(color.opacity(0.16))
        .child(
            Icon::default()
                .path(format!("icons/{}.svg", connection.icon))
                .size(px(side * 0.45))
                .text_color(color),
        )
}

impl Render for ConnectionsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let named = !window_bar::shown(self.barred, window);
        // Either the list or the examples, so neither shows only to give way.
        if self.undecided() {
            return div().size_full();
        }
        if self.empty() {
            return div().size_full().child(self.examples(named, cx));
        }
        let side = div().flex_1().min_w_0().h_full();
        div()
            .size_full()
            .flex()
            .child(self.list(named, cx))
            .child(match self.shown() {
                Some(connection) => side.child(self.details(connection, cx)),
                None => side.child(self.nothing(cx)),
            })
    }
}

#[cfg(test)]
mod tests {
    // Not all of them: GPUI has a `test` of its own.
    use super::{Connection, Reader, State, Who, for_everyone, summary};

    #[test]
    fn a_row_says_who_reads_and_what_needs_the_user() {
        let mut connection = Connection::new("mac", "calendar", "Calendars");
        assert_eq!(summary(&connection), ("Not connected".to_owned(), false));
        connection.state = State::Connected;
        assert_eq!(summary(&connection).0, "Asks for each chat");
        let reader = |who, allowed| Reader { who, allowed };
        connection.readers = vec![
            reader(Who::Agents, true),
            reader(Who::Part("a".to_owned()), true),
            reader(Who::Part("b".to_owned()), false),
        ];
        assert_eq!(summary(&connection).0, "1 window and the agents");
        connection.state = State::SignIn;
        assert!(summary(&connection).1);
        connection.on = Some(false);
        assert_eq!(summary(&connection), ("Off".to_owned(), false));
    }

    #[test]
    fn every_chat_can_use_only_one_that_works_and_is_on() {
        let mut connection = Connection::new("linear", "mcp", "linear");
        connection.state = State::Connected;
        assert!(!for_everyone(&connection));
        connection.everyone = true;
        connection.on = Some(true);
        assert!(for_everyone(&connection));
        connection.on = Some(false);
        assert!(!for_everyone(&connection));
        connection.on = None;
        connection.state = State::Failed("Approve it".to_owned());
        assert!(!for_everyone(&connection));
    }
}
