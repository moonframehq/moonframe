//! A plugin's icon in its row: the picture it brings, else its own view in
//! miniature, else a plug.

use {
    super::{Listed, PluginsWindow},
    crate::{app::main_windows, color::ThemeColor as _},
    gpui_kit::{
        component::{ActiveTheme as _, Icon, Theme},
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_core::{Card, Miniature, Piece},
    moonframe_packages::packages::plugins::{Listing, OwnIcon, Plugin},
    std::{collections::BTreeMap, sync::Arc},
};

/// A square's side, its edge included.
pub(super) const SIDE: f32 = 44.;
/// What is left empty around a page, and between its lines.
const EDGE: f32 = 4.;
const GAP: f32 = 3.;
/// How tall a page's lines are, and the dots and icons in them.
const LINE: f32 = 3.;
const DOT: f32 = 4.;
const GLYPH: f32 = 7.;

/// What stands for a plugin.
#[derive(Clone, PartialEq)]
pub(crate) enum Picture {
    Image(Arc<Image>),
    Miniature(Miniature),
}

impl From<OwnIcon> for Picture {
    fn from(icon: OwnIcon) -> Self {
        let (format, bytes) = match icon {
            OwnIcon::Png(bytes) => (ImageFormat::Png, bytes),
            OwnIcon::Svg(bytes) => (ImageFormat::Svg, bytes),
        };
        Self::Image(Arc::new(Image::from_bytes(format, bytes)))
    }
}

/// Pictures by a plugin's id, in lowercase as GitHub ignores case.
pub(super) type Named = BTreeMap<String, Picture>;

/// The pictures of the plugins known, by where each comes from.
#[derive(Default)]
pub(super) struct Pictures {
    /// Brought by the ones installed.
    pub(super) own: Named,
    /// Shipped with the app's bundled plugins.
    pub(super) bundled: Named,
    /// Published by the plugin repositories the user added.
    pub(super) repositories: Named,
    /// Published with the reviewed list.
    pub(super) listed: Named,
    /// Of the ones with neither, as the app draws them now, or did last.
    drawn: Named,
}

/// The pictures installed `plugins` bring; not for the main thread.
pub(super) fn own(plugins: &[Plugin]) -> Named {
    plugins
        .iter()
        .filter_map(|plugin| Some((plugin.id.to_lowercase(), plugin.icon.clone()?.into())))
        .collect()
}

/// The pictures `listed` publishes; not for the main thread.
pub(super) fn listed(listed: &[Listing]) -> Named {
    listed
        .iter()
        .filter_map(|listing| {
            let icon = listing.icon.clone().map(Picture::from);
            let picture = icon.or_else(|| listing.miniature.clone().map(Picture::Miniature))?;
            Some((listing.id().to_lowercase(), picture))
        })
        .collect()
}

impl Pictures {
    fn get(&self, id: &str) -> Option<&Picture> {
        let id = id.to_lowercase();
        [
            &self.own,
            &self.bundled,
            &self.repositories,
            &self.listed,
            &self.drawn,
        ]
        .into_iter()
        .find_map(|named| named.get(&id))
    }
}

impl PluginsWindow {
    /// Draws the running plugins that bring no picture from their views in
    /// the app. One with nothing to show yet, as its data is on its way, is
    /// drawn once it has: only until then does the app wake this window.
    pub(super) fn draw_pictures(&mut self, cx: &mut Context<Self>) {
        // The list may be about to bring them.
        if self.page.hidden || matches!(self.listed, Listed::Loading) {
            return;
        }
        let apps = main_windows(cx);
        let mut waiting = false;
        for plugin in self.installed.iter().filter(|plugin| plugin.enabled) {
            let id = plugin.id.to_lowercase();
            let brought = self.pictures.own.contains_key(&id)
                || self.pictures.bundled.contains_key(&id)
                || self.pictures.repositories.contains_key(&id)
                || self.pictures.listed.contains_key(&id);
            if brought || plugin.mods.is_empty() {
                continue;
            }
            // One that only brings settings never has a view to draw.
            let only_settings = apps.first().is_some_and(|app| {
                let settings = app.read(cx).workspace.region("settings");
                (plugin.mods.iter()).all(|name| settings.contains(&name.as_str()))
            });
            if only_settings {
                continue;
            }
            let drawn = apps.first().and_then(|app| {
                let workspace = &app.read(cx).workspace;
                (plugin.mods.iter()).find_map(|name| Miniature::of(workspace, name))
            });
            if let Some(drawn) = drawn {
                let drawn = Picture::Miniature(drawn);
                if self.pictures.drawn.get(&id) != Some(&drawn) {
                    self.pictures.drawn.insert(id, drawn);
                    cx.notify();
                }
            } else {
                waiting |= !self.pictures.drawn.contains_key(&id);
            }
        }
        self.waiting = match self.waiting.take() {
            _ if !waiting => None,
            Some(waiting) => Some(waiting),
            None => (apps.first())
                .map(|app| cx.observe(app, |this: &mut Self, _, cx| this.draw_pictures(cx))),
        };
    }

    /// Whether the app still wakes this window for a picture.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn waits_for_pictures(&self) -> bool {
        self.waiting.is_some()
    }

    /// The square for the plugin `id`.
    pub(super) fn tile(&self, id: &str, cx: &Context<Self>) -> Div {
        let picture = self.pictures.get(id);
        let square = square(picture, cx.theme());
        #[cfg(test)]
        let square = square.when(picture.is_some(), |square| {
            square.debug_selector(|| format!("plugin-picture-{id}"))
        });
        square
    }
}

/// The square a plugin's `picture` shows in, a plug for one without.
pub(crate) fn square(picture: Option<&Picture>, theme: &Theme) -> Div {
    let square = div()
        .flex_none()
        .size(px(SIDE))
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover);
    match picture {
        Some(Picture::Image(image)) => {
            let muted = theme.muted_foreground;
            square.child(
                img(image.clone())
                    .size_full()
                    .rounded(px(9.))
                    .object_fit(ObjectFit::Contain)
                    // One that says it is a picture may not be.
                    .with_fallback(move || plug(muted).into_any_element()),
            )
        },
        Some(Picture::Miniature(Miniature::Mark(pieces))) => square.child(mark(pieces, theme)),
        Some(Picture::Miniature(Miniature::Page(cards))) => square.child(page(cards, theme)),
        None => square.child(plug(theme.muted_foreground)),
    }
}

fn plug(color: Hsla) -> Div {
    middle().child(glyph("plug", 20., color))
}

fn middle() -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
}

fn glyph(name: &str, side: f32, color: Hsla) -> Icon {
    Icon::default()
        .path(format!("icons/{name}.svg"))
        .flex_none()
        .size(px(side))
        .text_color(color)
}

/// The one or two pieces of a one-line view, one over the other.
fn mark(pieces: &[Piece], theme: &Theme) -> Div {
    let alone = pieces.len() == 1;
    middle().gap(px(3.)).children(pieces.iter().map(|piece| {
        match piece {
            Piece::Bar { width, ink } => bar(24. * width, 4., ink.0.hsla(theme)),
            Piece::Dot { ink } => dot(
                if alone {
                    14.
                } else {
                    10.
                },
                ink.0.hsla(theme),
            ),
            Piece::Icon { name, ink } => div().flex_none().child(glyph(
                name,
                if alone {
                    22.
                } else {
                    17.
                },
                ink.0.hsla(theme),
            )),
            Piece::Meter { full, ink } => meter(26., 5., *full, ink.0.hsla(theme), theme),
            Piece::Word { text, ink } => div()
                .flex_none()
                .text_size(px(if alone {
                    13.
                } else {
                    11.
                }))
                .line_height(px(13.))
                .font_weight(FontWeight::BOLD)
                .text_color(ink.0.hsla(theme))
                .child(text.clone()),
        }
    }))
}

/// The first lines of a view, as they are laid out: those that fit whole.
fn page(cards: &[Card], theme: &Theme) -> Div {
    let mut room = SIDE - 2. - 2. * EDGE;
    let page = div().size_full().p(px(EDGE)).flex().flex_col().gap(px(GAP));
    page.children(cards.iter().map_while(|card| {
        let around = if card.ink.is_some() {
            2. * GAP
        } else {
            0.
        };
        room -= around;
        let lines: Vec<Div> = (card.lines.iter())
            .map_while(|pieces| {
                let height = height(pieces);
                room -= height;
                let fits = room >= 0.;
                room -= GAP;
                fits.then(|| line(pieces, theme).h(px(height)))
            })
            .collect();
        (!lines.is_empty()).then(|| {
            div()
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(GAP))
                .px(px(GAP))
                .when_some(card.ink, |lines, ink| {
                    lines.py(px(GAP)).rounded(px(3.)).bg(ink.0.hsla(theme))
                })
                .children(lines)
        })
    }))
}

fn height(pieces: &[Piece]) -> f32 {
    let tallest = pieces.iter().map(|piece| match piece {
        Piece::Icon { .. } => GLYPH,
        Piece::Dot { .. } => DOT,
        _ => LINE,
    });
    tallest.fold(LINE, f32::max)
}

fn line(pieces: &[Piece], theme: &Theme) -> Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(2.))
        .children(pieces.iter().map(|piece| {
            match piece {
                Piece::Bar { width, ink } => {
                    bar(26. * width, LINE, ink.0.hsla(theme)).flex_shrink_1()
                },
                Piece::Dot { ink } => dot(DOT, ink.0.hsla(theme)),
                Piece::Icon { name, ink } => {
                    div()
                        .flex_none()
                        .child(glyph(name, GLYPH, ink.0.hsla(theme)))
                },
                Piece::Meter { full, ink } => meter(16., LINE, *full, ink.0.hsla(theme), theme),
                // Too small to read here.
                Piece::Word { ink, .. } => bar(6., LINE, ink.0.hsla(theme)).flex_none(),
            }
        }))
}

fn bar(width: f32, height: f32, color: Hsla) -> Div {
    div().w(px(width)).h(px(height)).rounded_full().bg(color)
}

fn dot(side: f32, color: Hsla) -> Div {
    bar(side, side, color).flex_none()
}

fn meter(width: f32, height: f32, full: f32, color: Hsla, theme: &Theme) -> Div {
    bar(width, height, theme.muted_foreground.opacity(0.25))
        .flex_none()
        .child(bar(width * full, height, color))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Listing, OwnIcon, Picture, Pictures, Plugin, listed, own};

    fn listing(repository: &str, more: serde_json::Value) -> Listing {
        let mut entry = serde_json::json!({
            "repository": repository, "commit": "", "apps": [], "title": "", "description": "",
        });
        let fields = more.as_object().unwrap().clone();
        entry.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(entry).unwrap()
    }

    #[test]
    fn a_plugin_s_own_icon_goes_over_the_listed_one_and_that_over_its_view() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'/>";
        let mark = serde_json::json!({ "mark": [{ "dot": { "ink": "accent" } }] });
        let found = listed(&[
            listing(
                "a/both",
                serde_json::json!({ "icon": svg, "miniature": mark }),
            ),
            listing("a/View", serde_json::json!({ "miniature": mark })),
            listing("a/none", serde_json::json!({})),
        ]);
        let plugin = Plugin {
            id: "github.com/A/view".into(),
            name: "view".into(),
            folder: "/view".into(),
            enabled: true,
            link: false,
            needed: false,
            shipped_on: false,
            unasked: false,
            problem: None,
            mods: Vec::new(),
            icon: Some(OwnIcon::Svg(svg.into())),
        };
        let mut pictures = Pictures {
            listed: found,
            ..Pictures::default()
        };
        let image = |pictures: &Pictures, id| {
            (pictures.get(id)).map(|picture| matches!(picture, Picture::Image(_)))
        };
        assert_eq!(image(&pictures, "github.com/a/both"), Some(true));
        assert_eq!(image(&pictures, "github.com/a/view"), Some(false));
        assert_eq!(image(&pictures, "github.com/a/none"), None);
        pictures.own = own(&[plugin]);
        assert_eq!(image(&pictures, "github.com/a/view"), Some(true));
    }
}
