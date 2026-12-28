//! View > Themes: the themes for the appearance the window is in (light or
//! dark) in a window of their own, to preview and pick. Pointing at a theme,
//! or moving to it with the arrow keys, shows it on the whole app; a click
//! or Enter picks it for that appearance and saves it. Leaving the list or
//! closing the window goes back to the picked theme. When the appearance
//! changes, the list does.
//!
//! The popular themes come first, then hundreds more, so only the rows in
//! view are built.

use {
    crate::{
        actions::Dismiss,
        app::MoonframeApp,
        themes::{self, Scheme, Section},
        window_bar::{self, WindowBar},
    },
    gpui_kit::{
        component::{
            ActiveTheme as _, Root,
            input::{Input, InputEvent, InputState},
        },
        prelude::FluentBuilder as _,
        *,
    },
    std::ops::Range,
};

const WIDTH: f32 = 460.;
const HEIGHT: f32 = 640.;
const ROW_HEIGHT: f32 = 40.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Heading(&'static str),
    Theme(&'static str),
}

pub(crate) struct ThemePicker {
    app: Entity<MoonframeApp>,
    search: Entity<InputState>,
    /// Whether it lists the themes for dark windows or for light ones.
    dark: bool,
    /// Available names can change even when the window's appearance is fixed.
    catalog: Vec<Section>,
    /// What `rows` was searched for.
    query: SharedString,
    /// The themes matching the search under their headings, as drawn.
    rows: Vec<Row>,
    /// The selected theme's place in `rows`.
    selected: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ThemePicker {
    /// Opens the window; `then` gets the handle to raise it.
    pub(crate) fn open(
        app: Entity<MoonframeApp>,
        then: impl FnOnce(Option<WindowHandle<Root>>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let options = WindowOptions {
            focus: !crate::background(),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(320.), px(300.))),
            app_id: Some(crate::app_id()),
            ..Default::default()
        };
        let options = window_bar::framed("Themes", app.read(cx).bars_windows(), options);
        crate::opening::window(
            options,
            |window, cx| {
                let view = cx.new(|cx| Self::new(app, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            },
            |opened, cx| {
                let opened = opened
                    .inspect_err(|error| tracing::warn!("cannot open the themes window: {error}"));
                then(opened.ok(), cx);
            },
            cx,
        );
    }

    fn new(app: Entity<MoonframeApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search themes…"));
        search.update(cx, |search, cx| search.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, _, cx| match event {
                InputEvent::Change => this.filter(cx),
                InputEvent::PressEnter { .. } => this.pick_selected(cx),
                _ => {},
            }),
            cx.observe(&app, |_, _, cx| cx.notify()),
            // However the window closes, the app goes back to the picked theme.
            cx.on_release(|this, cx| {
                this.app.update(cx, |app, cx| app.preview_theme(None, cx));
            }),
        ];
        let current = app.read(cx).theme_name();
        let dark = app.read(cx).dark();
        let catalog = themes::sections(dark);
        let rows = matching(&catalog, "");
        let selected = place(&rows, Some(current));
        let scroll = UniformListScrollHandle::new();
        scroll.scroll_to_item(selected, ScrollStrategy::Center);
        Self {
            app,
            search,
            dark,
            catalog,
            query: SharedString::default(),
            rows,
            selected,
            scroll,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Lists what the search matches, from the top. Enter reports a change
    /// too, with the text as it was: the list then stays where it is.
    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value();
        if query == self.query {
            return;
        }
        self.query = query;
        self.rows = matching(&self.catalog, &self.query);
        self.selected = place(&self.rows, None);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// The theme at `index`, unless that is a heading.
    fn theme_at(&self, index: usize) -> Option<&'static str> {
        match self.rows.get(index)? {
            Row::Theme(name) => Some(name),
            Row::Heading(_) => None,
        }
    }

    /// Moves the selection by `step` themes, wrapping, and shows that theme.
    fn step(&mut self, step: isize, cx: &mut Context<Self>) {
        let themes: Vec<usize> = (0..self.rows.len())
            .filter(|index| self.theme_at(*index).is_some())
            .collect();
        if themes.is_empty() {
            return;
        }
        let at = themes.partition_point(|index| *index < self.selected);
        let to = (at as isize + step).rem_euclid(themes.len() as isize) as usize;
        self.selected = themes[to];
        // The first theme's heading comes into view with it.
        let reveal = if to == 0 {
            0
        } else {
            self.selected
        };
        self.scroll.scroll_to_item(reveal, ScrollStrategy::Nearest);
        self.preview(self.theme_at(self.selected), cx);
    }

    fn preview(&mut self, name: Option<&'static str>, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| app.preview_theme(name, cx));
        cx.notify();
    }

    fn pick(&mut self, name: &str, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| app.pick_theme(name, cx));
        cx.notify();
    }

    fn pick_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(name) = self.theme_at(self.selected) {
            self.pick(name, cx);
        }
    }

    fn row(&self, index: usize, current: &str, cx: &Context<Self>) -> AnyElement {
        match self.rows[index] {
            Row::Heading(title) => heading(title, cx).into_any_element(),
            Row::Theme(name) => self
                .theme_row(index, name, name == current, cx)
                .into_any_element(),
        }
    }

    fn theme_row(
        &self,
        index: usize,
        name: &'static str,
        current: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        div()
            .id(index)
            .debug_selector(|| format!("theme {name}"))
            .w_full()
            .h(px(ROW_HEIGHT))
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(theme.radius)
            .cursor_pointer()
            .when(index == self.selected, |row| row.bg(theme.list_active))
            .hover(|row| row.bg(theme.list_hover))
            .child(swatch(themes::find(name)))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(current, |row| {
                row.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("Current"),
                )
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.selected = index;
                    this.preview(Some(name), cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(name, cx)))
    }
}

/// The themes of `catalog` whose name has `query` in it, under the headings
/// of the sections that have any.
fn matching(catalog: &[Section], query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let mut rows = Vec::new();
    for section in catalog {
        let mut names = section
            .names
            .iter()
            .filter(|name| name.to_lowercase().contains(&query))
            .peekable();
        if names.peek().is_none() {
            continue;
        }
        if !section.title.is_empty() {
            rows.push(Row::Heading(section.title));
        }
        rows.extend(names.map(|name| Row::Theme(name)));
    }
    rows
}

/// Where the theme `name` is in `rows`, else the first theme.
fn place(rows: &[Row], name: Option<&str>) -> usize {
    let named = |row: &Row| matches!(row, Row::Theme(theme) if Some(*theme) == name);
    let theme = |row: &Row| matches!(row, Row::Theme(_));
    rows.iter()
        .position(named)
        .or_else(|| rows.iter().position(theme))
        .unwrap_or(0)
}

/// As tall as a theme's row: the list takes every row to be one height.
fn heading(title: &'static str, cx: &App) -> Div {
    div()
        .h(px(ROW_HEIGHT))
        .px_3()
        .pb_1()
        .flex()
        .items_end()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(title)
}

/// A theme in miniature: its text on its background, and its colors.
fn swatch(scheme: Option<&Scheme>) -> Div {
    let chip = || {
        div()
            .w(px(34.))
            .h(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .border_1()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
    };
    let Some(scheme) = scheme else {
        // The stock look: light and dark.
        return div().flex().gap_1().children([
            chip()
                .bg(rgb(0xffffff))
                .border_color(rgb(0xd4d4d8))
                .text_color(rgb(0x18181b))
                .child("Aa"),
            chip()
                .bg(rgb(0x0a0a0a))
                .border_color(rgb(0x27272a))
                .text_color(rgb(0xfafafa))
                .child("Aa"),
        ]);
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            chip()
                .bg(rgb(scheme.background))
                .border_color(rgb(themes::mix(scheme.background, scheme.foreground, 20)))
                .text_color(rgb(scheme.foreground))
                .child("Aa"),
        )
        .child(
            div().flex().gap(px(3.)).children(
                scheme.ansi[1..7]
                    .iter()
                    .map(|&color| div().size(px(8.)).rounded_full().bg(rgb(color))),
            ),
        )
}

impl Render for ThemePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Omarchy's theme and the user's own may enter or leave this catalog
        // even in a fixed appearance.
        let dark = self.app.read(cx).dark();
        let catalog = themes::sections(dark);
        if dark != self.dark || catalog != self.catalog {
            let selected = self.theme_at(self.selected);
            self.dark = dark;
            self.catalog = catalog;
            self.rows = matching(&self.catalog, &self.query);
            self.selected = place(&self.rows, selected);
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        }
        let current = self.app.read(cx).theme_name();
        let total: usize = (self.catalog.iter())
            .map(|section| section.names.len())
            .sum();
        let shown = (self.rows.iter())
            .filter(|row| matches!(row, Row::Theme(_)))
            .count();
        let kind = if dark {
            "dark"
        } else {
            "light"
        };
        let barred = window_bar::shown(self.app.read(cx).bars_windows(), window);
        let theme = cx.theme();
        div()
            .key_context("ThemePicker")
            .track_focus(&self.focus)
            .on_action(|_: &Dismiss, window, _| window.remove_window())
            // Before the search field takes the keys.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "up" => this.step(-1, cx),
                    "down" => this.step(1, cx),
                    "escape" => window.remove_window(),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .when(barred, |this| this.child(WindowBar::new("Themes")))
            .child(
                div()
                    .flex_none()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(Input::new(&self.search).focus_bordered(false))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{shown} of {total} {kind} themes, for the {kind} appearance"
                            )),
                    ),
            )
            .child(
                div()
                    .id("themes")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    // Leaving the list shows the picked theme again.
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered {
                            this.preview(None, cx);
                        }
                    }))
                    .when(!self.rows.is_empty(), |list| {
                        list.child(
                            uniform_list(
                                "theme-rows",
                                self.rows.len(),
                                cx.processor(move |this, range: Range<usize>, _, cx| {
                                    range.map(|index| this.row(index, current, cx)).collect()
                                }),
                            )
                            .track_scroll(&self.scroll)
                            .py_2()
                            .size_full(),
                        )
                    })
                    .when(self.rows.is_empty(), |list| {
                        list.child(
                            div()
                                .p_4()
                                .text_color(theme.muted_foreground)
                                .child("No matching themes."),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Point or ↑↓ to preview · Click or Enter to apply · Esc to close"),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `*`: GPUI's `test` would stand in for Rust's.
    use super::{Row, Section, matching, place};

    fn catalog() -> Vec<Section> {
        [
            ("", vec!["Default"]),
            ("Popular", vec!["Gruvbox Dark", "Nord"]),
            ("More", vec!["Nordfox", "Zenburn"]),
        ]
        .map(|(title, names)| Section { title, names })
        .into()
    }

    #[test]
    fn a_search_keeps_the_headings_that_have_matches() {
        use Row::{Heading, Theme};
        assert_eq!(matching(&catalog(), " NORD "), [
            Heading("Popular"),
            Theme("Nord"),
            Heading("More"),
            Theme("Nordfox"),
        ]);
        assert_eq!(matching(&catalog(), "zen"), [
            Heading("More"),
            Theme("Zenburn")
        ]);
        assert!(matching(&catalog(), "nope").is_empty());
    }

    #[test]
    fn a_theme_is_selected_never_a_heading() {
        let rows = matching(&catalog(), "");
        assert_eq!(rows[place(&rows, Some("Nordfox"))], Row::Theme("Nordfox"));
        assert_eq!(place(&rows, None), 0);
        let found = matching(&catalog(), "nord");
        assert_eq!(found[place(&found, Some("Gone"))], Row::Theme("Nord"));
        assert_eq!(place(&[], None), 0);
    }
}
