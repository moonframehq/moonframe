//! The mods a provider's settings name (`writers`, `starters`): who may do
//! what only some mods may. A message comes from a mod (`editor`) or a
//! component it drew (`editor/markdown-editor#main`); both count as that
//! mod. A mod instance (`editor#2`) does not: any mod may mount one, with
//! props of its choosing, under the same key.

use moonframe_core::Data;

/// Mod names from a provider's `[settings]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mods(Vec<String>);

impl Mods {
    /// The names listed under `key` in `settings`; none when it is missing
    /// or not a list. Entries that are not strings are left out.
    pub fn from_settings(settings: &Data, key: &str) -> Self {
        let Data::Map(settings) = settings else {
            return Self::default();
        };
        let Some(Data::List(names)) = settings.get(key) else {
            return Self::default();
        };
        Self(
            names
                .iter()
                .filter_map(|name| match name {
                    Data::String(name) => Some(name.clone()),
                    _ => None,
                })
                .collect(),
        )
    }

    /// Whether the sender `from` is, or belongs to, a mod in the list.
    pub fn allows(&self, from: &str) -> bool {
        let owner = owner(from);
        self.0.iter().any(|name| name == owner)
    }
}

impl<S: Into<String>> FromIterator<S> for Mods {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Self {
        Self(names.into_iter().map(Into::into).collect())
    }
}

/// Components a provider's settings name (`components`), each `<mod>/<component>`:
/// `window-*/trip-map` is the `trip-map` that a mod `window-<number>` draws
/// itself, and `window-*/page/clip-editor` the one that its `page`
/// draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Components(Vec<String>);

impl Components {
    /// The names listed under `key` in `settings`, as [`Mods::from_settings`].
    pub fn from_settings(settings: &Data, key: &str) -> Self {
        Self(Mods::from_settings(settings, key).0)
    }

    /// Whether the sender `from` is a component in the list.
    pub fn allows(&self, from: &str) -> bool {
        self.0.iter().any(|listed| names(listed, from))
    }
}

impl<S: Into<String>> FromIterator<S> for Components {
    fn from_iter<I: IntoIterator<Item = S>>(names: I) -> Self {
        Self(names.into_iter().map(Into::into).collect())
    }
}

/// Whether `listed`, `<mod>/<component>`, names the component a message is
/// from: `window-*/trip-map` does `window-1#shown/trip-map#trip`, where the
/// `*` is a number, and `**/clip-editor` matches any installed app or plugin
/// mod drawing `clip-editor` directly or inside its own subcomponents. The
/// mod draws it itself, so another mod that draws the same component does
/// not borrow the right. An external entry (`acme:notes`), a received copy
/// (`received:c1`), and a scratch window (`scratch:notes`) may bring a mod
/// and a component of any name, so they never match.
fn names(listed: &str, from: &str) -> bool {
    let bare = |key: &str| key.split('#').next().unwrap_or(key).to_owned();
    let (Some((owner, component)), Some((from_owner, from_component))) =
        (listed.split_once('/'), from.split_once('/'))
    else {
        return false;
    };
    if from.contains(':') {
        return false;
    }
    let from_owner = bare(from_owner);
    if from_owner.is_empty() {
        return false;
    }
    // One drawn deeper (`a/b#1/c#2`) belongs to what is between: the list
    // has to name each on the way, unless `owner` is `**` (any installed mod
    // drawing the named leaf component).
    let deep: Vec<String> = from_component.split('/').map(bare).collect();
    if owner == "**" {
        return !component.contains('/')
            && !component.is_empty()
            && deep.last().is_some_and(|leaf| leaf == component);
    }
    if deep.join("/") != component {
        return false;
    }
    match owner.strip_suffix('*') {
        Some(prefix) => from_owner.strip_prefix(prefix).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        }),
        None => from_owner == owner,
    }
}

/// The mod a sender is or belongs to: `editor/markdown-editor#main` is
/// `editor`. A mod instance stays itself (`editor#2`), so it matches no
/// mod's name.
pub fn owner(from: &str) -> &str {
    from.split('/').next().unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::Components;

    #[test]
    fn a_component_drawn_deeper_is_named_with_what_draws_it() {
        let listed: Components = ["window-*/player", "window-*/home/player"]
            .into_iter()
            .collect();
        for from in ["window-1/player#a", "window-2#shown/home#h/player#b"] {
            assert!(listed.allows(from), "{from}");
        }
        for from in [
            "window-1/other#h/player#b",
            "window-1/home#h/home#i/player#b",
            "window-1/home#h",
            "window-x/home#h/player#b",
            "acme:window-1/home#h/player#b",
        ] {
            assert!(!listed.allows(from), "{from}");
        }
    }

    #[test]
    fn wildcard_owner_allows_installed_mods_at_any_depth_and_rejects_confined() {
        let listed: Components = ["**/clip-editor"].into_iter().collect();
        for from in [
            "window-1#shown/clip-editor#a",
            "saved-2#shown/clip-editor#a",
            "studio#shown/clip-editor#main",
            "studio#shown/studio-film#film/clip-editor#main",
            "in-activity/clip-editor#one",
        ] {
            assert!(listed.allows(from), "{from}");
        }
        for from in [
            "studio",
            "clip-editor",
            "/clip-editor#a",
            "studio#shown/clip-editor#a/other#b",
            "studio#shown/other#a",
            "acme:studio#shown/clip-editor#a",
            "received:c1#shown/clip-editor#a",
            "scratch:notes/clip-editor#a",
        ] {
            assert!(!listed.allows(from), "{from}");
        }
    }
}
