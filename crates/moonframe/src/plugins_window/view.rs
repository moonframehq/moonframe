//! How the Plugins window looks.

use super::*;

impl PluginsWindow {
    fn header(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let tab = |id: &'static str, label: String, tab: Tab| {
            Button::new(id)
                .debug_selector(move || id.to_owned())
                .small()
                .map(|button| {
                    if self.tab == tab {
                        button.secondary()
                    } else {
                        button.ghost()
                    }
                })
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    this.problem = None;
                    cx.notify();
                }))
        };
        let installed = match self.installed.len() {
            0 => "Installed".to_owned(),
            count => format!("Installed ({count})"),
        };
        div()
            .flex_none()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Plugins for {}", crate::title())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(tab(
                        "plugins-available",
                        "Available".to_owned(),
                        Tab::Available,
                    ))
                    .child(tab("plugins-installed", installed, Tab::Installed))
                    .child(div().flex_1())
                    .child(
                        Button::new("plugins-add")
                            .debug_selector(|| "plugins-add".to_owned())
                            .small()
                            .outline()
                            .label("Add from Git…")
                            .disabled(self.busy.is_some() || self.own.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ask_address(window, cx);
                            })),
                    )
                    .child(
                        div().w(px(220.)).child(
                            Input::new(&self.search)
                                .small()
                                .cleanable(true)
                                .focus_bordered(false)
                                .prefix(
                                    Icon::default()
                                        .path("icons/search.svg")
                                        .text_color(theme.muted_foreground),
                                ),
                        ),
                    ),
            )
    }

    /// A plugin's icon, name and lines, with `controls` at the end.
    fn row(
        &self,
        title: &str,
        lines: Vec<AnyElement>,
        controls: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        div()
            .px_4()
            .py_3()
            .flex()
            .items_start()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius)
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(Icon::default().path("icons/plug.svg")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.to_owned()),
                    )
                    .children(lines),
            )
            .child(div().flex_none().child(controls))
    }

    fn note(text: impl Into<SharedString>, cx: &Context<Self>) -> AnyElement {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
            .into_any_element()
    }

    /// What a reviewed plugin reaches, and its repository, to read first.
    fn source(index: usize, listing: &Listing, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let url = format!("https://github.com/{}", listing.repository());
        div()
            .flex()
            .flex_wrap()
            .gap_x_2()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                listing
                    .access
                    .clone()
                    .unwrap_or_else(|| "Runs only inside the app".to_owned()),
            )
            .child("·")
            .child(
                div()
                    .id(("plugin-source", index))
                    .cursor_pointer()
                    .hover(|link| link.text_color(theme.foreground).underline())
                    .child(listing.repository().to_owned())
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            )
            .into_any_element()
    }

    fn available(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let listed = match &self.listed {
            Listed::Loading => return vec![empty("Loading plugins…", "", cx).into_any_element()],
            Listed::Failed(problem) => {
                return vec![
                    empty("The list of plugins did not load", problem, cx)
                        .child(
                            Button::new("plugins-retry")
                                .small()
                                .label("Try Again")
                                .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                        )
                        .into_any_element(),
                ];
            },
            Listed::Ready(listed) => listed,
        };
        if listed.is_empty() {
            let title = crate::title();
            return vec![
                empty(
                    "No plugins here",
                    &format!(
                        "Plugins made for {title} show up here once they are reviewed. Add from \
                         Git installs any other."
                    ),
                    cx,
                )
                .into_any_element(),
            ];
        }
        let rows: Vec<AnyElement> = listed
            .iter()
            .enumerate()
            .filter(|(_, listing)| {
                matches(query, &[
                    &listing.title,
                    &listing.description,
                    listing.repository(),
                ])
            })
            .map(|(index, listing)| {
                let id = listing.id();
                let controls = if self.is_installed(&id) {
                    Self::note("Installed", cx)
                } else {
                    let install = listing.clone();
                    Button::new(("plugin-install", index))
                        .debug_selector(move || format!("plugin-install-{index}"))
                        .small()
                        .primary()
                        .label("Install")
                        .loading(self.busy.as_ref() == Some(&id))
                        .disabled(self.busy.is_some() || self.own.is_none())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.install(install.clone(), cx)),
                        )
                        .into_any_element()
                };
                let lines = vec![
                    Self::note(listing.description.clone(), cx),
                    Self::source(index, listing, cx),
                ];
                self.row(&listing.title, lines, controls, cx)
                    .into_any_element()
            })
            .collect();
        or_none_match(rows, cx)
    }

    fn installed(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.installed.is_empty() {
            let hint = if self.own.is_some() {
                "Plugins you install show up here."
            } else {
                "This run has no folder of yours to keep plugins in."
            };
            return vec![empty("No plugins installed", hint, cx).into_any_element()];
        }
        let rows: Vec<AnyElement> = self
            .installed
            .iter()
            .enumerate()
            .filter_map(|(index, plugin)| {
                let listing = self.listing(plugin);
                let title = listing.map_or(plugin.name.as_str(), |listing| &listing.title);
                let about = listing.map_or("", |listing| &listing.description);
                matches(query, &[title, about, &plugin.id])
                    .then(|| self.installed_row(index, plugin, title, about, cx))
            })
            .collect();
        or_none_match(rows, cx)
    }

    fn installed_row(
        &self,
        index: usize,
        plugin: &Plugin,
        title: &str,
        about: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut lines = Vec::new();
        if !about.is_empty() {
            lines.push(Self::note(about.to_owned(), cx));
        }
        lines.push(Self::note(
            if plugin.link {
                format!("{}, a folder on this computer", plugin.id)
            } else {
                plugin.id.clone()
            },
            cx,
        ));
        if let Some(problem) = &plugin.problem {
            lines.push(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(problem.clone())
                    .into_any_element(),
            );
        }
        if plugin.needed {
            let note = Self::note(format!("Part of {}", crate::title()), cx);
            return self.row(title, lines, note, cx).into_any_element();
        }
        let busy = self.busy.is_some();
        let turn = (plugin.id.clone(), title.to_owned());
        let remove = (plugin.id.clone(), title.to_owned(), plugin.link);
        let controls = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .debug_selector(move || format!("plugin-on-{index}"))
                    .child(
                        Switch::new(("plugin-on", index))
                            .checked(plugin.enabled)
                            .disabled(busy)
                            .accessibility_label(format!("{title} is on"))
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.turn(turn.0.clone(), turn.1.clone(), *on, cx);
                            })),
                    ),
            )
            .child(
                Button::new(("plugin-remove", index))
                    .debug_selector(move || format!("plugin-remove-{index}"))
                    .small()
                    .ghost()
                    .label("Remove")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.question = Some(Question::Remove {
                            id: remove.0.clone(),
                            title: remove.1.clone(),
                            link: remove.2,
                        });
                        cx.notify();
                    })),
            );
        self.row(title, lines, controls, cx).into_any_element()
    }

    /// The open question, over everything else.
    fn question(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let (heading, body, asks, yes) = match self.question.as_ref()? {
            Question::Install {
                title,
                unreviewed: Some(address),
                asks,
                ..
            } => (
                format!("Install {title}?"),
                format!(
                    "Moonframe has not reviewed this plugin. Install it only if you trust {address}. {}",
                    if asks.is_empty() {
                        "It runs only inside the app."
                    } else {
                        "It asks for more than drawing in the app's window:"
                    }
                ),
                asks.as_slice(),
                "Install",
            ),
            Question::Install { title, asks, .. } => (
                format!("Allow {title} to do this?"),
                "It asks for more than drawing in the app's window:".to_owned(),
                asks.as_slice(),
                "Allow and Install",
            ),
            Question::Add => (
                "Add a plugin from Git".to_owned(),
                "A GitHub owner/repo, or the address of any git repository. End it with @ and a \
                 branch, tag or commit to pick a version."
                    .to_owned(),
                &[][..],
                "Continue",
            ),
            Question::Remove { title, link, .. } => (
                format!("Remove {title}?"),
                if *link {
                    "Its folder stays where it is.".to_owned()
                } else {
                    "Its files are deleted, with any changes made to them.".to_owned()
                },
                &[][..],
                "Remove",
            ),
        };
        let typed = self.address.read(cx).value();
        let refused = (self.refused.as_ref())
            .filter(|(address, _)| address == typed.trim())
            .map(|(_, problem)| problem.clone());
        let card = div()
            .w_full()
            .max_w(px(460.))
            .max_h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_lg()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(body),
            )
            .when(matches!(self.question, Some(Question::Add)), |card| {
                card.child(Input::new(&self.address).small())
                    .when_some(refused, |card, problem| {
                        card.child(
                            div()
                                .debug_selector(|| "plugins-refused".to_owned())
                                .text_sm()
                                .text_color(theme.danger)
                                .child(problem),
                        )
                    })
            })
            .when(!asks.is_empty(), |card| {
                card.child(
                    div()
                        .id("plugins-asks")
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .rounded(theme.radius)
                        .bg(theme.muted)
                        .text_sm()
                        .children(asks.iter().map(|line| div().child(line.clone()))),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("plugins-no")
                            .debug_selector(|| "plugins-no".to_owned())
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))),
                    )
                    .child(
                        Button::new("plugins-yes")
                            .debug_selector(|| "plugins-yes".to_owned())
                            .small()
                            .primary()
                            .label(yes)
                            .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx))),
                    ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .p_6()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.overlay)
                .child(card)
                .into_any_element(),
        )
    }
}

/// Whether any of `texts` holds `query`, already in lowercase.
fn matches(query: &str, texts: &[&str]) -> bool {
    texts.iter().any(|text| text.to_lowercase().contains(query))
}

fn or_none_match(rows: Vec<AnyElement>, cx: &Context<PluginsWindow>) -> Vec<AnyElement> {
    if rows.is_empty() {
        return vec![empty("No matching plugins", "", cx).into_any_element()];
    }
    rows
}

fn empty(title: &str, hint: &str, cx: &Context<PluginsWindow>) -> Div {
    div()
        .py(px(96.))
        .px_6()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .text_center()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(title.to_owned()),
        )
        .when(!hint.is_empty(), |empty| {
            empty.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint.to_owned()),
            )
        })
}

impl Render for PluginsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let rows = match self.tab {
            Tab::Available => self.available(&query, cx),
            Tab::Installed => self.installed(&query, cx),
        };
        let theme = cx.theme();
        div()
            .key_context("Plugins")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .child(self.header(cx))
            .when_some(self.problem.clone(), |view, problem| {
                view.child(
                    div()
                        .debug_selector(|| "plugins-problem".to_owned())
                        .flex_none()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(theme.danger)
                        .child(problem),
                )
            })
            .child(
                div()
                    .id("plugins-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .children(self.question(cx))
    }
}
