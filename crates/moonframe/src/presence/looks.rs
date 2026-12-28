//! How an agent shows itself: a name, one of eight colors and one of a few
//! cursors, which it picks. Until it does, its chat's window gives it a color.

use {
    gpui_kit::{Hsla, rgb},
    std::{
        collections::BTreeMap,
        hash::{DefaultHasher, Hash as _, Hasher as _},
        sync::{Mutex, PoisonError},
    },
};

/// The most characters of a name.
const MAX_NAME: usize = 24;

/// Each color by its name, on a light and on a dark window. The words on it
/// are in the window's background color.
pub(crate) const COLORS: &[(&str, u32, u32)] = &[
    ("clay", 0x00b4_532f, 0x00e0_8a6c),
    ("amber", 0x0096_5f00, 0x00e3_b04b),
    ("green", 0x001f_7a45, 0x005f_cf8f),
    ("teal", 0x000f_7482, 0x004f_c7d6),
    ("blue", 0x001f_63d0, 0x007f_b2ff),
    ("violet", 0x0070_48d6, 0x00b3_9bff),
    ("pink", 0x00b8_3280, 0x00f5_8ac0),
    ("red", 0x00c0_3434, 0x00ff_8f8a),
];

/// Each cursor by its name, and its icon.
pub(crate) const CURSORS: &[(&str, &str)] = &[
    ("arrow", "pointers/arrow"),
    ("diamond", "pointers/diamond"),
    ("dot", "pointers/dot"),
    ("pen", "pointers/pen"),
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Looks {
    pub(super) name: String,
    /// Its place in [`COLORS`].
    pub(super) color: usize,
    /// Its place in [`CURSORS`].
    pub(super) cursor: usize,
}

/// What agents picked, by the window of their chat.
static PICKED: Mutex<BTreeMap<String, Looks>> = Mutex::new(BTreeMap::new());

/// The looks of the agent `who`.
pub(super) fn of(who: &str) -> Looks {
    // A helper's identity travels with the pointer, including through
    // the last click ring. It never takes a permanent slot in PICKED.
    if let Some(rest) = who.strip_prefix("helper:")
        && let Some((slot, rest)) = rest.split_once(':')
        && let Ok(slot) = slot.parse::<usize>()
        && let Some((name, _)) = rest.split_once(':')
    {
        return Looks {
            name: name.into(),
            color: (slot % COLORS.len() + 4) % COLORS.len(),
            cursor: slot % CURSORS.len(),
        };
    }
    let picked = PICKED.lock().unwrap_or_else(PoisonError::into_inner);
    picked.get(who).cloned().unwrap_or_else(|| Looks {
        name: "Agent".to_owned(),
        color: first_color(who),
        cursor: 0,
    })
}

fn first_color(who: &str) -> usize {
    let mut hasher = DefaultHasher::new();
    who.hash(&mut hasher);
    usize::try_from(hasher.finish() % COLORS.len() as u64).unwrap_or(0)
}

/// Has `who` show as it asks, and says how that is: a color another agent
/// picked goes to the next free one.
pub(crate) fn pick(
    who: &str,
    name: Option<&str>,
    color: Option<&str>,
    cursor: Option<&str>,
) -> Result<String, String> {
    let mut looks = of(who);
    if let Some(name) = name {
        looks.name = self::name(name)?;
    }
    if let Some(color) = color {
        looks.color = place(COLORS.iter().map(|(name, ..)| *name), color, "color")?;
    }
    if let Some(cursor) = cursor {
        looks.cursor = place(CURSORS.iter().map(|(name, _)| *name), cursor, "cursor")?;
    }
    let mut picked = PICKED.lock().unwrap_or_else(PoisonError::into_inner);
    let taken = |color: usize| {
        picked
            .iter()
            .any(|(other, looks)| other != who && looks.color == color)
    };
    looks.color = (0..COLORS.len())
        .map(|by| (looks.color + by) % COLORS.len())
        .find(|color| !taken(*color))
        .unwrap_or(looks.color);
    let said = format!(
        "You show as {}, {}, with the {} cursor.",
        looks.name, COLORS[looks.color].0, CURSORS[looks.cursor].0
    );
    picked.insert(who.to_owned(), looks);
    Ok(said)
}

fn place<'a>(
    mut names: impl Iterator<Item = &'a str> + Clone,
    asked: &str,
    what: &str,
) -> Result<usize, String> {
    let all: Vec<&str> = names.clone().collect();
    names
        .position(|name| name == asked)
        .ok_or_else(|| format!("no {what} `{asked}`: one of {}", all.join(", ")))
}

/// `name` as one short line, never one that reads as the user.
pub(crate) fn name(asked: &str) -> Result<String, String> {
    let name: String = asked
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '.' | '&'))
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(format!("a name is 1 to {MAX_NAME} letters"));
    }
    let user = std::env::var("USER").unwrap_or_default().to_lowercase();
    let low = name.to_lowercase();
    if matches!(
        low.as_str(),
        "you" | "me" | "user" | "the user" | "moonframe"
    ) || low == user
    {
        return Err("that name reads as the user or the app: pick your own".to_owned());
    }
    Ok(name)
}

impl Looks {
    pub(super) fn hsla(&self, dark: bool) -> Hsla {
        let (_, on_light, on_dark) = COLORS[self.color];
        rgb(if dark {
            on_dark
        } else {
            on_light
        })
        .into()
    }

    /// The cursor's icon, and the wider one drawn behind it as its edge.
    pub(super) fn icons(&self) -> (String, String) {
        let icon = CURSORS[self.cursor].1;
        (format!("{icon}.svg"), format!("{icon}-edge.svg"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn two_agents_never_pick_one_color() {
        let one = pick("looks-1", Some("Fern"), Some("green"), Some("pen")).unwrap();
        assert_eq!(one, "You show as Fern, green, with the pen cursor.");
        let two = pick("looks-2", Some("Moss"), Some("green"), None).unwrap();
        assert!(!two.contains("green"), "{two}");
        assert_ne!(of("looks-1").color, of("looks-2").color);
        // Its own stays its own.
        assert!(
            pick("looks-1", None, Some("green"), None)
                .unwrap()
                .contains("green")
        );
    }

    #[test]
    fn a_name_is_one_short_line_and_not_the_users() {
        assert_eq!(name(" Night \n  Owl\u{202e} ").unwrap(), "Night Owl");
        for refused in [
            "",
            "You",
            "the user",
            "A name that goes on for far too long",
        ] {
            assert!(name(refused).is_err(), "{refused}");
        }
        assert!(
            pick("looks-3", None, Some("mauve"), None)
                .unwrap_err()
                .contains("teal")
        );
    }

    #[test]
    fn every_cursor_has_its_picture_and_its_edge() {
        use gpui_kit::AssetSource as _;
        for (cursor, (name, _)) in CURSORS.iter().enumerate() {
            let looks = Looks {
                cursor,
                ..of("looks-4")
            };
            let (front, edge) = looks.icons();
            for path in [front, edge] {
                let loaded = crate::assets::Assets::default().load(&path);
                assert!(matches!(loaded, Ok(Some(_))), "{name}: no {path}");
            }
        }
    }
}
