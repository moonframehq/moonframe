//! `app:window` with an `id`: one mounted copy of a mod, as `ui.mount {
//! "<mod>", id = ..., props = ... }` draws it, in a window of its own. The
//! copy is the same wherever it is drawn, so one a view stops drawing in the
//! same update moves to the window with its state, its shells and its pages.

use {
    super::*,
    crate::node::{Instance, InstanceOf, is_plain_id},
};

/// A mounted copy of a mod in a window of its own: `{ open = "<mod>",
/// id = "<id>", props = ... }`.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneWindow {
    pub instance: Instance,
    /// The window's title; else the mod's own.
    pub title: Option<String>,
    pub size: Option<(f32, f32)>,
    /// What the asking mod hears when the window closes.
    pub closed: Option<Data>,
    /// Whether it takes the keyboard as it opens (`focus = false`): one that
    /// opens by itself leaves the user where they type.
    pub focus: bool,
}

impl PaneWindow {
    /// What the asking mod hears when the window does not open: `closed`,
    /// with why in `refused`.
    pub(crate) fn refused(&self, why: &Error) -> Option<Data> {
        let why = [("refused".to_owned(), why.to_string().into())];
        (self.closed.as_ref()).map(|closed| crate::with_fields(closed, why.into()))
    }
}

const USAGE: &str = "with an `id` takes { open = \"<mod>\", id, props, title, size, focus, closed } or { close = \"<mod>\", id }";

/// Reads a request that has an `id`.
pub(super) fn read(
    fields: &std::collections::BTreeMap<String, Data>,
) -> Result<WindowRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}window`: {problem}"));
    let id = match fields.get("id") {
        Some(Data::String(id)) if is_plain_id(id) => id.clone(),
        _ => {
            return Err(fail(
                "`id` is what `ui.mount` takes: a-z, A-Z, 0-9, - and _",
            ));
        },
    };
    let closes = fields.contains_key("close");
    let allowed: &[&str] = if closes {
        &["close", "id"]
    } else {
        &["open", "id", "props", "title", "size", "focus", "closed"]
    };
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(fail(USAGE));
    }
    let name = match fields.get(if closes {
        "close"
    } else {
        "open"
    }) {
        Some(Data::String(name)) => mod_window(name).map_err(|problem| fail(&problem))?,
        _ => return Err(fail(USAGE)),
    };
    let set = |key: &str| fields.get(key).filter(|value| **value != Data::Nil);
    let instance = Instance {
        of: InstanceOf::Mod(name),
        id,
        props: set("props").cloned().unwrap_or(Data::Nil),
    };
    if closes {
        return Ok(WindowRequest::ClosePane(instance));
    }
    let title = match set("title") {
        None => None,
        Some(Data::String(title)) if !title.is_empty() && title.len() <= MAX_TITLE => {
            Some(title.clone())
        },
        Some(_) => return Err(fail(&format!("`title` is text of 1 to {MAX_TITLE} bytes"))),
    };
    let size = set("size")
        .map(|size| window_size(size).ok_or_else(|| fail(&size_usage())))
        .transpose()?;
    let focus = match set("focus") {
        None => true,
        Some(Data::Bool(focus)) => *focus,
        Some(_) => return Err(fail("`focus` is true or false")),
    };
    Ok(WindowRequest::Pane(PaneWindow {
        instance,
        title,
        size,
        closed: set("closed").cloned(),
        focus,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn asked(pairs: &[(&'static str, Data)]) -> Result<WindowRequest, Error> {
        window(&Data::Map(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        ))
    }

    fn copy(props: Data) -> Instance {
        Instance {
            of: InstanceOf::Mod("site".to_owned()),
            id: "page".to_owned(),
            props,
        }
    }

    #[test]
    fn a_mounted_copy_opens_with_what_it_is_drawn_with() {
        let props = Data::map([("pane", "page".into())]);
        let size = Data::map([
            ("width", Data::Integer(1000)),
            ("height", Data::Integer(720)),
        ]);
        assert_eq!(
            asked(&[
                ("open", "site".into()),
                ("id", "page".into()),
                ("props", props.clone()),
                ("title", "Crumb".into()),
                ("size", size),
                ("focus", false.into()),
                ("closed", "gone".into()),
            ]),
            Ok(WindowRequest::Pane(PaneWindow {
                instance: copy(props),
                title: Some("Crumb".to_owned()),
                size: Some((1000., 720.)),
                closed: Some("gone".into()),
                focus: false,
            }))
        );
        assert_eq!(
            asked(&[("close", "site".into()), ("id", "page".into())]),
            Ok(WindowRequest::ClosePane(copy(Data::Nil)))
        );
    }

    #[test]
    fn what_it_does_not_take_is_refused() {
        for (extra, said) in [
            (("id", "a/b".into()), "`id` is what"),
            (("on_top", true.into()), "with an `id` takes"),
            (("title", "".into()), "`title` is text"),
            (("size", 3.into()), "`size` is"),
            (("focus", "no".into()), "`focus` is"),
        ] {
            let error = asked(&[("open", "site".into()), ("id", "page".into()), extra]);
            let error = error.unwrap_err().to_string();
            assert!(error.contains(said), "{error}");
        }
        // The shell is the main window.
        assert!(asked(&[("open", "shell".into()), ("id", "page".into())]).is_err());
        // `props` go to a copy.
        assert!(asked(&[("open", "site".into()), ("props", "x".into())]).is_err());
    }
}
