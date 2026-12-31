//! How the Plugins window looks.

use super::*;

/// The two shapes of button on the page, all of one height.
#[derive(Clone, Copy)]
pub(super) enum Pill {
    /// What a plugin's row is for: tinted, as there is one on every row.
    Soft,
    /// Anything else.
    Plain,
}

impl PluginsWindow {
    pub(super) fn pill(id: impl Into<ElementId>, kind: Pill, cx: &Context<Self>) -> Button {
        let theme = cx.theme();
        let (color, text) = match kind {
            Pill::Soft => (theme.primary, theme.primary),
            Pill::Plain => (theme.muted_foreground, theme.foreground),
        };
        Button::new(id)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(color.opacity(0.14))
                    .foreground(text)
                    .hover(color.opacity(0.22))
                    .active(color.opacity(0.3)),
            )
            // The component fades a custom button's color at rest; this is
            // the color itself.
            .bg(color.opacity(0.14))
            .small()
            .h(px(28.))
            .px(px(14.))
            .rounded(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
    }

    fn header(&self, named: bool, cx: &Context<Self>) -> Div {
        div()
            .flex_none()
            .pt_4()
            .pb_3()
            .pl_6()
            .pr_5()
            .flex()
            .items_center()
            .gap_3()
            .when(named, |header| {
                header.child(
                    div()
                        .flex_none()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .child("Plugins"),
                )
            })
            .child(div().flex_1())
            .child(
                div().min_w(px(120.)).w(px(220.)).child(
                    Input::new(&self.search)
                        .cleanable(true)
                        .focus_bordered(false)
                        .prefix(
                            Icon::default()
                                .path("icons/search.svg")
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                Self::pill("plugins-add", Pill::Plain, cx)
                    .debug_selector(|| "plugins-add".to_owned())
                    .flex_none()
                    .icon(Icon::default().path("icons/plus.svg"))
                    .label("Add from Git…")
                    .disabled(!self.can_change())
                    .on_click(cx.listener(|this, _, window, cx| this.ask_address(window, cx))),
            )
    }

    /// A section's name, and what is in it.
    pub(super) fn heading(text: &'static str, total: String, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .pt_4()
            .pb_1()
            .child(Self::heading_name(text))
            .child(Self::note(total, cx))
            .into_any_element()
    }

    /// The name in a section's heading, larger than those of its plugins.
    pub(super) fn heading_name(text: impl Into<SharedString>) -> Div {
        div()
            .flex_none()
            .text_lg()
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.into())
    }

    /// A plugin's icon, name and lines, with `controls` at the end.
    fn row(
        tile: Div,
        title: &str,
        beside: Vec<AnyElement>,
        lines: Vec<AnyElement>,
        controls: impl IntoElement,
    ) -> AnyElement {
        div()
            .px_3()
            .py(px(10.))
            .flex()
            // The picture and the controls stay by the name, however many
            // lines are under it.
            .items_start()
            .gap(px(14.))
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .max_w_full()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title.to_owned()),
                            )
                            .children(beside),
                    )
                    .children(lines),
            )
            .child(
                div()
                    .flex_none()
                    .min_h(px(tile::SIDE))
                    .flex()
                    .items_center()
                    .child(controls),
            )
            .into_any_element()
    }

    pub(super) fn note(text: impl Into<SharedString>, cx: &Context<Self>) -> AnyElement {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
            .into_any_element()
    }

    /// What a listed plugin reaches beyond the app, if it does.
    fn access(
        key: &'static str,
        index: usize,
        listing: &Listing,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let access = listing.access.clone()?;
        let whole = SharedString::from(access.clone());
        let tag = Self::tag("icons/shield.svg", access, cx)
            .id(SharedString::from(format!("{key}-{index}")))
            .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        Some(tag.into_any_element())
    }

    /// A small grey label, cut short when the row is too narrow for it.
    fn tag(icon: &'static str, text: impl Into<SharedString>, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        div()
            .min_w_0()
            .px(px(6.))
            .py(px(2.))
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(6.))
            .bg(theme.muted_foreground.opacity(0.14))
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(Icon::default().path(icon).size(px(12.)).flex_none())
            .child(div().min_w_0().truncate().child(text.into()))
    }

    /// Where Install was, while it is at it.
    fn installing(cx: &Context<Self>) -> AnyElement {
        Self::at_it("Installing", cx)
    }

    /// A button's place, while what it does goes on.
    pub(super) fn at_it(label: &'static str, cx: &Context<Self>) -> AnyElement {
        div()
            .debug_selector(|| "plugin-installing".to_owned())
            .h(px(28.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(14.))
            .bg(cx.theme().muted_foreground.opacity(0.14))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(Spinner::new().small())
            .child(label)
            .into_any_element()
    }

    /// The bundled and reviewed plugins that are not installed, under their
    /// heading, or why there are none.
    fn available(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let remote = match &self.listed {
            Listed::Ready(listed) => listed.as_slice(),
            Listed::Loading if self.bundled.is_empty() => {
                return vec![empty("Loading plugins…", "", cx).into_any_element()];
            },
            Listed::Failed(problem) if self.bundled.is_empty() => {
                return vec![
                    empty("The list of plugins did not load", problem, cx)
                        .child(
                            Self::pill("plugins-retry", Pill::Plain, cx)
                                .label("Try Again")
                                .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                        )
                        .into_any_element(),
                ];
            },
            Listed::Loading | Listed::Failed(_) => &[],
        };
        let mut combined: Vec<&Listing> = self.bundled.iter().collect();
        for listing in remote {
            let id = listing.id();
            if !combined
                .iter()
                .any(|existing| existing.id().eq_ignore_ascii_case(&id))
            {
                combined.push(listing);
            }
        }
        combined.sort_by_key(|listing| listing.title.to_lowercase());
        if combined.is_empty() && query.is_empty() {
            let title = crate::title();
            return vec![
                empty(
                    if self.installed.is_empty() {
                        "No plugins here"
                    } else {
                        "No other plugins yet"
                    },
                    &format!(
                        "Plugins made for {title} show up here once they are reviewed. Add from \
                         Git installs any other."
                    ),
                    cx,
                )
                .into_any_element(),
            ];
        }
        let shown: Vec<(usize, &Listing)> = combined
            .into_iter()
            .enumerate()
            .filter(|(_, listing)| {
                let id = listing.id();
                !self.is_installed(&id)
                    && matches(query, &[
                        &listing.title,
                        &listing.description,
                        source::named(&id, false).unwrap_or_default(),
                    ])
            })
            .collect();
        let mut rows = Vec::new();
        if !shown.is_empty() {
            let total = self.listed_total(shown.iter().map(|(_, listing)| *listing));
            rows.push(Self::heading("Available", total, cx));
        }
        rows.extend((shown.iter()).map(|(index, listing)| self.available_row(*index, listing, cx)));
        if let Listed::Failed(problem) = &self.listed
            && query.is_empty()
        {
            rows.push(
                div()
                    .px_3()
                    .pt_3()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(Self::note(
                        format!("More plugins did not load ({problem})"),
                        cx,
                    ))
                    .child(
                        Self::pill("plugins-retry", Pill::Plain, cx)
                            .label("Try Again")
                            .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    pub(super) fn available_row(
        &self,
        index: usize,
        listing: &Listing,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = listing.id();
        let install = listing.clone();
        let too_new = listing.too_new();
        let controls = if self.is_busy(&id) {
            Self::installing(cx)
        } else {
            Self::pill(("plugin-install", index), Pill::Soft, cx)
                .debug_selector(move || format!("plugin-install-{index}"))
                .min_w(px(78.))
                .label("Install")
                .accessibility_label(format!("Install {}", listing.title))
                .disabled(!self.can_change() || too_new.is_some())
                .on_click(cx.listener(move |this, _, _, cx| this.install(install.clone(), cx)))
                .into_any_element()
        };
        // The heading over one of a repository says where it is from.
        let from = match listing.unreviewed() {
            Some(_) => None,
            None => Self::source("plugin-from", index, &id, false, cx),
        };
        Self::row(
            self.tile(&id, cx),
            &listing.title,
            from.into_iter()
                .chain(Self::access("plugin-access", index, listing, cx))
                .collect(),
            std::iter::once(Self::note(listing.description.clone(), cx))
                .chain(too_new.map(|words| {
                    div()
                        .debug_selector(move || format!("plugin-too-new-{index}"))
                        .child(Self::note(words, cx))
                        .into_any_element()
                }))
                .chain(self.made_line(index, listing, cx))
                .collect(),
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .children(self.listed_size(index, listing, cx))
                .child(controls),
        )
    }

    /// What is installed, under its heading, with the one being added from
    /// its address, which is in no list yet.
    fn installed(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.own.is_none() {
            let why = "This run has no folder of yours to keep plugins in.";
            return vec![
                div()
                    .px_3()
                    .py_2()
                    .child(Self::note(why, cx))
                    .into_any_element(),
            ];
        }
        let shown: Vec<(usize, &Plugin, Option<&Listing>)> = self
            .installed
            .iter()
            .enumerate()
            .filter_map(|(index, plugin)| {
                let listing = self.listing(plugin);
                let title = listing.map_or(plugin.name.as_str(), |listing| &listing.title);
                let about = listing.map_or("", |listing| &listing.description);
                let from = source::named(&plugin.id, plugin.needed).unwrap_or_default();
                matches(query, &[title, about, &plugin.id, from])
                    .then_some((index, plugin, listing))
            })
            .collect();
        let mut rows: Vec<AnyElement> = (shown.iter())
            .map(|(index, plugin, listing)| self.installed_row(*index, plugin, *listing, cx))
            .collect();
        if let Some(busy) = self
            .busy
            .as_ref()
            .filter(|busy| !self.is_installed(&busy.id) && self.listing_of(&busy.id).is_none())
            .filter(|busy| !self.repositories.has(&busy.id))
        {
            rows.push(Self::row(
                self.tile(&busy.id, cx),
                &busy.title,
                Vec::new(),
                vec![Self::note(busy.id.clone(), cx)],
                Self::installing(cx),
            ));
        }
        if !rows.is_empty() {
            let total = match shown.as_slice() {
                [] => String::new(),
                shown => self.installed_total(shown.iter().map(|(_, plugin, _)| *plugin)),
            };
            rows.insert(0, self.installed_heading(total, cx));
        }
        rows
    }

    fn installed_row(
        &self,
        index: usize,
        plugin: &Plugin,
        listing: Option<&Listing>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let title = listing.map_or(plugin.name.as_str(), |listing| &listing.title);
        let from = Self::source(
            "plugin-installed-from",
            index,
            &plugin.id,
            plugin.needed,
            cx,
        );
        let access =
            listing.and_then(|listing| Self::access("plugin-installed-access", index, listing, cx));
        let mut beside: Vec<AnyElement> = (self.version(plugin, cx).into_iter())
            .chain(from)
            .chain(access)
            .collect();
        if plugin.link && !plugin.needed {
            beside.push(
                Self::tag("icons/folder.svg", "A folder on this computer", cx).into_any_element(),
            );
        }
        let about =
            listing.map_or_else(|| plugin.id.clone(), |listing| listing.description.clone());
        let mut lines = vec![Self::note(about, cx), self.space_line(index, plugin, cx)];
        lines.extend(self.news(plugin, cx));
        if let Some(problem) = &plugin.problem {
            lines.push(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(problem.clone())
                    .into_any_element(),
            );
        }
        let controls = div()
            .flex()
            .items_center()
            .gap(px(14.))
            // Before the size, so those line up with and without it.
            .children(self.update_button(index, plugin, cx))
            .children(self.installed_size(plugin, cx))
            .child(
                div()
                    // As wide with every button as with few, so sizes line up.
                    .min_w(px(112.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(10.))
                    .children(self.settings_button(index, plugin, title, cx))
                    .child(self.controls(index, plugin, title, cx)),
            );
        Self::row(self.tile(&plugin.id, cx), title, beside, lines, controls)
    }

    /// What turns it off or removes it, if the user may.
    pub(super) fn controls(
        &self,
        index: usize,
        plugin: &Plugin,
        title: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        if plugin.needed {
            Self::note(format!("Part of {}", crate::title()), cx)
        } else {
            self.installed_controls(index, plugin, title, cx)
        }
    }

    /// A menu, with Remove, and the switch.
    fn installed_controls(
        &self,
        index: usize,
        plugin: &Plugin,
        title: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let turn = (plugin.id.clone(), title.to_owned());
        let remove = (plugin.id.clone(), title.to_owned(), plugin.link);
        let page = plugin
            .id
            .starts_with("github.com/")
            .then(|| format!("https://{}", plugin.id));
        let this = cx.entity().downgrade();
        let versions = self.version_items(index, plugin, title, cx);
        let more = Button::new(("plugin-more", index))
            .debug_selector(move || format!("plugin-more-{index}"))
            .small()
            .ghost()
            .icon(Icon::default().path("icons/ellipsis.svg"))
            .accessibility_label(format!("More for {title}"))
            .disabled(busy)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let (this, remove) = (this.clone(), remove.clone());
                versions(menu)
                    .when_some(page.clone(), |menu, page| {
                        menu.item(
                            PopupMenuItem::new("View on GitHub")
                                .on_click(move |_, _, cx| cx.open_url(&page)),
                        )
                    })
                    .item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .debug_selector(move || format!("plugin-remove-{index}"))
                                .child("Remove…")
                        })
                        .on_click(move |_, _, cx| {
                            let (id, title, link) = remove.clone();
                            let _ = this.update(cx, |this, cx| {
                                this.question = Some(Question::Remove { id, title, link });
                                cx.notify();
                            });
                        }),
                    )
            });
        let more = more.on_open_change(cx.listener(|this, open: &bool, _, cx| {
            this.menu_changed(*open, cx);
        }));
        let switch = div()
            .debug_selector(move || format!("plugin-on-{index}"))
            .child(
                Switch::new(("plugin-on", index))
                    .checked(plugin.enabled)
                    .disabled(busy)
                    .accessibility_label(format!("{title} is on"))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.turn(turn.0.clone(), turn.1.clone(), *on, cx);
                    })),
            );
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            // What comes with the app is turned off, never removed.
            .children((!plugin.shipped_on).then_some(more))
            .child(switch)
            .into_any_element()
    }

    /// The open question, over everything else.
    fn question(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let updating = self.busy.as_ref().is_some_and(|busy| busy.updating);
        let (heading, body, asks, yes) = match self.question.as_ref()? {
            Question::Install {
                title,
                unreviewed: Some(address),
                asks,
                ..
            } if updating => (
                format!("Update {title}?"),
                format!(
                    "Moonframe has not reviewed the new version. Update only if you trust {address}. {}",
                    if asks.is_empty() {
                        "It runs only inside the app."
                    } else {
                        "It asks for more than drawing in the app's window:"
                    }
                ),
                asks.as_slice(),
                "Update",
            ),
            Question::Install { title, asks, .. } if updating => (
                format!("Allow {title} to do this too?"),
                "This version asks for more than the one you have:".to_owned(),
                asks.as_slice(),
                "Allow and Update",
            ),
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
            Question::Rivals { title, rivals, .. } => {
                let (heading, body) = rivals::words(title, rivals);
                (heading, body, &[][..], "Use Only the New One")
            },
            Question::Add => (
                "Add a plugin from Git".to_owned(),
                "A GitHub owner/repo, or the address of any git repository, private ones too: a \
                 plugin, or a repository that lists several. End it with @ and a branch, tag or \
                 commit to pick a version."
                    .to_owned(),
                &[][..],
                "Continue",
            ),
            Question::Remove { title, link, .. } => (
                format!("Remove {title}?"),
                format!(
                    "{} Browser profiles of its own are signed out.",
                    if *link {
                        "Its folder stays where it is."
                    } else {
                        "Its files are deleted, with any changes made to them."
                    }
                ),
                &[][..],
                "Remove",
            ),
            Question::RemoveRepository { name, .. } => (
                format!("Remove the repository {name}?"),
                "Its plugins are no longer listed. Those you installed stay.".to_owned(),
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
                let rows = asks::rows(asks, theme);
                card.child(asks::boxed(rows, &self.asks_scroll, theme))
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
                    .when(
                        matches!(self.question, Some(Question::Rivals { .. })),
                        |row| {
                            row.child(
                                Button::new("plugins-both")
                                    .debug_selector(|| "plugins-both".to_owned())
                                    .small()
                                    .label("Keep Both")
                                    .on_click(cx.listener(|this, _, _, cx| this.keep_both(cx))),
                            )
                        },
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
pub(super) fn matches(query: &str, texts: &[&str]) -> bool {
    texts.iter().any(|text| text.to_lowercase().contains(query))
}

fn empty(title: &str, hint: &str, cx: &Context<PluginsWindow>) -> Div {
    div()
        .py(px(72.))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_heard(cx);
        let page = self.page(window, cx);
        let paged = page.is_some();
        let query = self.search.read(cx).value().trim().to_lowercase();
        let mut rows = Vec::new();
        let mut extra_pages = Vec::new();
        let mut has_extra = false;
        if !paged {
            rows.extend(self.installed(&query, cx));
            rows.extend(self.repository_rows(&query, cx));
            rows.extend(self.available(&query, cx));
            if rows.is_empty() {
                let (title, hint) = if query.is_empty() {
                    ("No plugins here", "")
                } else {
                    ("No matching plugins", "")
                };
                rows.push(empty(title, hint, cx).into_any_element());
            }
            if query.is_empty()
                && let Some((extra, pages)) = self.extra(window, cx)
            {
                has_extra = true;
                extra_pages = pages;
                rows.insert(
                    0,
                    div()
                        .debug_selector(|| "plugins-extra".to_owned())
                        .px_3()
                        .pb_2()
                        .child(extra)
                        .into_any_element(),
                );
            } else {
                self.undraw(cx);
            }
        }
        let barred = window_bar::shown(self.barred, window);
        // Settings draws its own over its pages.
        let presence = (self.app.as_ref())
            .filter(|_| !self.within)
            .and_then(WeakEntity::upgrade)
            .and_then(|app| app.update(cx, |app, cx| app.presence_layer(window, cx)));
        let theme = cx.theme();
        let list = (!paged).then(|| {
            let body = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.header(!barred, cx))
                .child(
                    div()
                        .id("plugins-rows")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_3()
                        .pb_3()
                        .children(rows),
                );
            if has_extra {
                crate::render::confine(body.into_any_element()).into_any_element()
            } else {
                body.into_any_element()
            }
        });
        div()
            .key_context("Plugins")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                let app = (this.app.as_ref()).filter(|_| !this.within);
                if let Some(app) = app.and_then(WeakEntity::upgrade) {
                    app.update(cx, |app, cx| app.agents_pressed(event, window, cx));
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .when(barred && !self.within, |view| {
                view.child(WindowBar::new("Plugins"))
            })
            .when_some(self.problem.clone(), |view, problem| {
                view.child(
                    div()
                        .debug_selector(|| "plugins-problem".to_owned())
                        .flex_none()
                        .px_6()
                        .pb_2()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(problem),
                )
            })
            .children(page)
            .children(list)
            .child(crate::browser::presenter(extra_pages))
            .children(self.question(cx))
            .children(presence)
    }
}
