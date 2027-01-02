//! `app:launcher`: one of the app's mods installed as an app of its own,
//! with a name and an icon in the system's list of apps. Opening it opens a
//! copy of that mod in a window that stands alone: without the main window,
//! and staying when that closes. For the shell only.

use {
    super::{
        APP,
        window::{mod_window, size_usage, window_size},
    },
    crate::{
        Data, Error,
        node::{IconName, is_plain_id},
        with_fields,
    },
    std::collections::BTreeMap,
};

/// Longest name of a launcher, in characters.
pub const MAX_LAUNCHER_NAME: usize = 60;
/// Longest path of its picture.
const MAX_PATH: usize = 1024;

/// What `app:launcher` asks.
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherRequest {
    pub ask: LauncherAsk,
    /// What the shell hears back, with `ok`, `error` or `list` added.
    pub reply: Option<Data>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LauncherAsk {
    /// `{ install = "<mod>", id, name, icon | picture, color, props, size }`:
    /// puts it there, or changes the one there is.
    Install(Launcher),
    /// `{ remove = "<mod>" }`: takes it away.
    Remove(String),
    /// `{ list = true }`: those installed.
    List,
    /// `{ draw = true, icon, color }` or `{ draw = true, picture }`: only the
    /// icon, answered with the `path` of its PNG.
    Draw(LauncherIcon),
}

/// A launcher, as it is installed and listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Launcher {
    /// The mod it opens.
    pub of: String,
    /// The copy of it, and what that is drawn with, as `ui.mount` takes them.
    pub id: String,
    pub props: Data,
    /// The size its window opens at.
    pub size: Option<(f32, f32)>,
    /// What it is called.
    pub name: String,
    pub icon: LauncherIcon,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LauncherIcon {
    /// A symbol in white on a tile of `color` (`0xRRGGBB`).
    Symbol { icon: IconName, color: u32 },
    /// A picture the user picked, cut square.
    Picture(String),
}

impl LauncherRequest {
    /// The answer, if one was asked for: `fields`, and `ok` or `error`.
    pub fn answer(&self, outcome: Result<BTreeMap<String, Data>, String>) -> Option<Data> {
        let reply = self.reply.as_ref()?;
        let (mut fields, ok, error) = match outcome {
            Ok(fields) => (fields, true, None),
            Err(error) => (BTreeMap::new(), false, Some(error)),
        };
        fields.insert("ok".to_owned(), ok.into());
        if let Some(error) = error {
            fields.insert("error".to_owned(), error.into());
        }
        Some(with_fields(reply, fields))
    }
}

/// The color `#rrggbb` is.
pub fn launcher_color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

pub(super) fn launcher(msg: &Data) -> Result<LauncherRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}launcher`: {problem}"));
    let usage = "takes { install = \"<mod>\", id, name, icon and color or picture, props, size }, \
                 { remove = \"<mod>\" }, { list = true } or { draw = true, icon and color or picture }, \
                 each with a `reply`";
    let Data::Map(fields) = msg else {
        return Err(fail(usage));
    };
    let set = |key: &str| fields.get(key).filter(|value| **value != Data::Nil);
    let allowed: &[&str] = if set("install").is_some() {
        &[
            "install", "id", "name", "icon", "color", "picture", "props", "size", "reply",
        ]
    } else if set("remove").is_some() {
        &["remove", "reply"]
    } else if set("draw").is_some() {
        &["draw", "icon", "color", "picture", "reply"]
    } else {
        &["list", "reply"]
    };
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(fail(usage));
    }
    let named = |key: &str| match set(key) {
        Some(Data::String(name)) => mod_window(name).map_err(|problem| fail(&problem)),
        _ => Err(fail(usage)),
    };
    let ask = if set("install").is_some() {
        LauncherAsk::Install(Launcher {
            of: named("install")?,
            id: match set("id") {
                Some(Data::String(id)) if is_plain_id(id) => id.clone(),
                _ => {
                    return Err(fail(
                        "`id` is what `ui.mount` takes: a-z, A-Z, 0-9, - and _",
                    ));
                },
            },
            props: set("props").cloned().unwrap_or(Data::Nil),
            size: set("size")
                .map(|size| window_size(size).ok_or_else(|| fail(&size_usage())))
                .transpose()?,
            name: name(set("name")).ok_or_else(|| {
                fail(&format!(
                    "`name` is one line of 1 to {MAX_LAUNCHER_NAME} characters"
                ))
            })?,
            icon: icon(set("icon"), set("color"), set("picture")).map_err(fail)?,
        })
    } else if set("remove").is_some() {
        LauncherAsk::Remove(named("remove")?)
    } else if set("list") == Some(&Data::Bool(true)) {
        LauncherAsk::List
    } else if set("draw") == Some(&Data::Bool(true)) {
        LauncherAsk::Draw(icon(set("icon"), set("color"), set("picture")).map_err(fail)?)
    } else {
        return Err(fail(usage));
    };
    Ok(LauncherRequest {
        ask,
        reply: set("reply").cloned(),
    })
}

/// A name with no space around it and nothing that would end its line.
fn name(value: Option<&Data>) -> Option<String> {
    let name = value?.as_str()?.trim();
    let fits = (1..=MAX_LAUNCHER_NAME).contains(&name.chars().count());
    (fits && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

fn icon(
    icon: Option<&Data>,
    color: Option<&Data>,
    picture: Option<&Data>,
) -> Result<LauncherIcon, &'static str> {
    match (icon, color, picture) {
        (Some(icon), Some(color), None) => {
            let icon = icon.as_str().and_then(IconName::new);
            let color = color.as_str().and_then(launcher_color);
            Ok(LauncherIcon::Symbol {
                icon: icon.ok_or("`icon` is an icon's name")?,
                color: color.ok_or("`color` is #rrggbb")?,
            })
        },
        (None, None, Some(Data::String(path)))
            if !path.is_empty() && path.len() <= MAX_PATH && !path.contains("://") =>
        {
            Ok(LauncherIcon::Picture(path.clone()))
        },
        _ => Err("takes an `icon` with its `color`, or the path of a `picture`"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn asked(fields: &[(&'static str, Data)]) -> Result<LauncherRequest, Error> {
        launcher(&Data::map(fields.iter().cloned()))
    }

    #[test]
    fn a_mod_is_installed_with_a_name_and_an_icon() {
        let request = asked(&[
            ("install", "saved-3".into()),
            ("id", "shown".into()),
            ("props", Data::map([("alone", true.into())])),
            (
                "size",
                Data::map([("width", 900_i64.into()), ("height", 640_i64.into())]),
            ),
            ("name", " Race training ".into()),
            ("icon", "activity".into()),
            ("color", "#ea580c".into()),
            ("reply", Data::map([("installed", "saved-3".into())])),
        ])
        .unwrap();
        assert_eq!(
            request.ask,
            LauncherAsk::Install(Launcher {
                of: "saved-3".to_owned(),
                id: "shown".to_owned(),
                props: Data::map([("alone", true.into())]),
                size: Some((900., 640.)),
                name: "Race training".to_owned(),
                icon: LauncherIcon::Symbol {
                    icon: IconName::new("activity").unwrap(),
                    color: 0x00ea_580c,
                },
            })
        );
        let told = request.answer(Err("no room".to_owned())).unwrap();
        assert_eq!(told.get("installed"), Some(&"saved-3".into()));
        assert_eq!(told.get("ok"), Some(&false.into()));
        assert_eq!(told.get("error"), Some(&"no room".into()));
    }

    #[test]
    fn it_is_removed_and_listed() {
        assert_eq!(
            asked(&[("remove", "saved-3".into())]).unwrap().ask,
            LauncherAsk::Remove("saved-3".to_owned())
        );
        assert_eq!(
            asked(&[("list", true.into())]).unwrap().ask,
            LauncherAsk::List
        );
    }

    #[test]
    fn an_icon_is_drawn_alone() {
        let drawn = asked(&[("draw", true.into()), ("picture", "/p/cat.png".into())]);
        assert_eq!(
            drawn.unwrap().ask,
            LauncherAsk::Draw(LauncherIcon::Picture("/p/cat.png".to_owned()))
        );
        assert!(asked(&[("draw", true.into())]).is_err());
        let named = [("draw", true.into()), ("name", "Runs".into())];
        assert!(asked(&named).is_err());
    }

    #[test]
    fn what_would_break_the_launchers_file_is_refused() {
        let with = |name: &str, extra: &[(&'static str, Data)]| {
            let mut fields = vec![
                ("install", "saved-3".into()),
                ("id", "shown".into()),
                ("name", name.into()),
            ];
            fields.extend(extra.iter().cloned());
            asked(&fields)
        };
        let symbol = [("icon", "activity".into()), ("color", "#ea580c".into())];
        assert!(with("Runs", &symbol).is_ok());
        assert!(with("Runs\nExec=rm", &symbol).is_err());
        assert!(with("  ", &symbol).is_err());
        assert!(with(&"a".repeat(MAX_LAUNCHER_NAME + 1), &symbol).is_err());
        assert!(with("Runs", &[]).is_err());
        assert!(
            with(
                "Runs",
                &[symbol.as_slice(), &[("id", "../x".into())]].concat()
            )
            .is_err()
        );
        assert!(with("Runs", &[symbol.as_slice(), &[("size", 3.into())]].concat()).is_err());
        assert!(
            with("Runs", &[
                ("icon", "activity".into()),
                ("color", "red".into())
            ])
            .is_err()
        );
        assert!(with("Runs", &[("picture", "https://a.b/c.png".into())]).is_err());
        assert!(asked(&[("install", "shell".into()), ("name", "Runs".into())]).is_err());
        assert!(asked(&[("remove", "../x".into())]).is_err());
        assert!(asked(&[("remove", "saved-3".into()), ("name", "Runs".into())]).is_err());
    }
}
