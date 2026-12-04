//! The items mods put in the menu bar (`app:status-item`), one per mod at
//! most, kept app-wide: every main window's copy of a mod shares its item.
//! A click on one of an item's menu lines is queued for the app, which
//! hands its `msg` to the front main window's mod; see
//! `app::menu_bar`. Only macOS draws them (AppKit's `NSStatusItem`);
//! elsewhere asking for one does nothing.

#[cfg(all(feature = "status-item", target_os = "macos"))]
mod macos;

use {
    futures::channel::mpsc,
    moonframe_core::{Chord, Data, MAX_DROPPED},
    std::{collections::BTreeMap, sync::OnceLock},
};

/// A menu line's click, for the app to deliver: `msg` for the mod `to`,
/// granted `grant` first (the files dropped on its item).
pub(crate) struct Clicked {
    pub(crate) to: String,
    pub(crate) msg: Data,
    pub(crate) grant: Vec<crate::render::images::Real>,
}

/// Where clicks go, once the app listens.
static CLICKS: OnceLock<mpsc::UnboundedSender<Clicked>> = OnceLock::new();

/// Hears the clicks on every item's menu from now on.
pub(crate) fn listen() -> Option<mpsc::UnboundedReceiver<Clicked>> {
    let (sender, clicks) = mpsc::unbounded();
    CLICKS.set(sender).ok()?;
    Some(clicks)
}

#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
fn clicked(to: String, msg: Data) {
    dropped_on(to, msg, Vec::new());
}

/// A drop on the mod `to`'s item: `msg`, once it is granted `grant`.
#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
fn dropped_on(to: String, msg: Data, grant: Vec<crate::render::images::Real>) {
    if let Some(clicks) = CLICKS.get() {
        let _ = clicks.unbounded_send(Clicked { to, msg, grant });
    }
}

/// What a drop on an item carried, as its mod hears it beside its `drop`
/// message: `files` (paths, at most [`MAX_DROPPED`], the first ones), or
/// else `text` and `html` (each cut to [`MAX_DROPPED_TEXT`] bytes, on a
/// character's edge). None when it carried nothing of those.
#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) fn dropped(
    files: Vec<String>,
    text: Option<String>,
    html: Option<String>,
) -> Option<BTreeMap<String, Data>> {
    if !files.is_empty() {
        let files = files
            .into_iter()
            .take(MAX_DROPPED)
            .map(Data::String)
            .collect();
        return Some(BTreeMap::from([("files".to_owned(), Data::List(files))]));
    }
    let mut fields = BTreeMap::new();
    for (key, value) in [("text", text), ("html", html)] {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            fields.insert(key.to_owned(), Data::String(cut(value)));
        }
    }
    (!fields.is_empty()).then_some(fields)
}

/// The longest `text` or `html` a drop hands its mod, in bytes.
const MAX_DROPPED_TEXT: usize = moonframe_core::MAX_DOCUMENT;

/// What a drop's `bytes` (UTF-8) say, at most [`MAX_DROPPED_TEXT`] of
/// them, on a character's edge: never more is copied.
#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
fn text_of(bytes: &[u8]) -> String {
    let mut kept = &bytes[..bytes.len().min(MAX_DROPPED_TEXT)];
    // A character the cut split in two is left out.
    if let Err(error) = std::str::from_utf8(kept)
        && error.error_len().is_none()
    {
        kept = &kept[..error.valid_up_to()];
    }
    String::from_utf8_lossy(kept).into_owned()
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_DROPPED_TEXT {
        let mut end = MAX_DROPPED_TEXT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// An item as the platform draws it: what the mod asked, its files read.
#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) struct Look {
    pub(crate) icon: Option<Icon>,
    pub(crate) template: bool,
    pub(crate) title: Option<String>,
    pub(crate) tooltip: Option<String>,
    pub(crate) menu: Vec<Line>,
    /// What the mod hears when files or text are dropped on the item.
    pub(crate) drop: Option<Data>,
}

#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) enum Icon {
    Symbol(String),
    /// An image file's bytes.
    Image(Vec<u8>),
}

/// A line of an item's menu.
#[cfg_attr(
    not(all(feature = "status-item", target_os = "macos")),
    allow(dead_code)
)]
pub(crate) enum Line {
    Separator,
    Item {
        label: String,
        /// Who hears a click, and what: none for a heading.
        action: Option<(String, Data)>,
        enabled: bool,
        checked: bool,
        shortcut: Option<Chord>,
    },
}

/// Shows the mod `owner`'s item as `look`, or changes it to that.
#[cfg(all(feature = "status-item", target_os = "macos"))]
pub(crate) fn show(owner: &str, look: Look) -> Result<(), String> {
    macos::show(owner, look)
}

/// Drops `menu` down from the mod `owner`'s item, once. It waits for the
/// user (AppKit tracks the menu until it closes), so run it outside any
/// update of the app.
#[cfg(all(feature = "status-item", target_os = "macos"))]
pub(crate) fn popup(owner: &str, menu: Vec<Line>) -> Result<(), String> {
    macos::popup(owner, menu)
}

/// Takes the mod `owner`'s item away, if it has one.
#[cfg(all(feature = "status-item", target_os = "macos"))]
pub(crate) fn remove(owner: &str) {
    macos::remove(owner);
}

/// The mods that have an item.
#[cfg(all(feature = "status-item", target_os = "macos"))]
pub(crate) fn owners() -> Vec<String> {
    macos::owners()
}

/// The menu bar window of the mod `owner`'s item; see `crate::panel`.
#[cfg(all(feature = "status-item", target_os = "macos"))]
pub(crate) fn window(owner: &str) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    macos::window(owner)
}

// Elsewhere nothing draws them, and a mod asking is not at fault, as with
// `app:dock`.
#[cfg(not(all(feature = "status-item", target_os = "macos")))]
pub(crate) fn show(_: &str, _: Look) -> Result<(), String> {
    Ok(())
}

#[cfg(not(all(feature = "status-item", target_os = "macos")))]
pub(crate) fn popup(_: &str, _: Vec<Line>) -> Result<(), String> {
    Ok(())
}

#[cfg(not(all(feature = "status-item", target_os = "macos")))]
pub(crate) fn remove(_: &str) {}

#[cfg(not(all(feature = "status-item", target_os = "macos")))]
pub(crate) fn owners() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drops_text_is_read_no_further_than_kept() {
        assert_eq!(
            text_of("Ship the acme release".as_bytes()),
            "Ship the acme release"
        );
        // A huge payload: only the kept bytes, cut before a split character.
        let mut huge = vec![b'a'; MAX_DROPPED_TEXT - 1];
        huge.extend("é".repeat(1000).as_bytes());
        let text = text_of(&huge);
        assert_eq!(text.len(), MAX_DROPPED_TEXT - 1);
        assert!(!text.contains('\u{fffd}'));
        // Bytes that are no UTF-8 inside are replaced, not refused.
        assert_eq!(text_of(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    }

    #[test]
    fn a_drop_hands_over_its_files_else_its_text() {
        let files: Vec<String> = (0..25).map(|n| format!("/tmp/acme/{n}.pdf")).collect();
        let Some(fields) = dropped(files, Some("ignored".into()), None) else {
            panic!("files were dropped");
        };
        let Some(Data::List(files)) = fields.get("files") else {
            panic!("{fields:?}");
        };
        assert_eq!(files.len(), MAX_DROPPED);
        assert_eq!(files[0], Data::from("/tmp/acme/0.pdf"));
        assert!(!fields.contains_key("text"));

        let fields = dropped(
            Vec::new(),
            Some("Ship it".into()),
            Some("<b>Ship</b> it".into()),
        );
        assert_eq!(
            fields,
            Some(BTreeMap::from([
                ("html".to_owned(), Data::from("<b>Ship</b> it")),
                ("text".to_owned(), Data::from("Ship it")),
            ]))
        );
        assert_eq!(dropped(Vec::new(), Some(String::new()), None), None);
        let long = dropped(Vec::new(), Some("é".repeat(MAX_DROPPED_TEXT)), None);
        let Some(Data::String(text)) = long.as_ref().and_then(|fields| fields.get("text")) else {
            panic!("{long:?}");
        };
        assert!(text.len() <= MAX_DROPPED_TEXT);
    }
}
