//! Mods and components mounted with state of their own, and what they
//! offer a tab bar.

use super::*;

pub(crate) const EDITOR: &str = "editor";
pub(crate) const EXPLORER: &str = "explorer";

/// The id the shell mounts the app it shows with (`linear#shown`). Providers
/// let some of those do on a click what they ask about elsewhere, by this
/// name, so only the shell mounts it as itself ([`Instance::key`]).
pub(crate) const SHOWN: &str = "shown";

/// Whether `name` is a mod an agent writes as its chat's window, which apps
/// name `window-<number>`. Providers let one do what the user allowed that
/// chat, so only the shell mounts it as itself ([`Instance::key`]).
pub fn chat_window(name: &str) -> bool {
    name.strip_prefix("window-").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
    })
}

/// What a component or mod offers a tab bar: the `+` menu lists it, and a
/// new tab of it starts with `props`.
#[derive(Clone, Debug, PartialEq)]
pub struct TabKind {
    pub title: Option<String>,
    pub icon: Option<IconName>,
    pub props: Data,
    /// The prop a tab hands it as a message for reports, such as a browser's
    /// `navigate`: what comes back (`url`, `title`) is kept in the tab.
    pub report: Option<String>,
}

/// What an instance runs: a mod, as `ui.mount { "explorer", id = ... }`
/// mounts it, or a component that keeps state, as `use` mounts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceOf {
    Mod(String),
    Component(String),
}

/// A mod or component instance in a view: its own state, kept by the app
/// under [`Instance::key`], and drawn where this node is.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub of: InstanceOf,
    pub id: String,
    /// What it is drawn with, as its `init`, `update` and view see it.
    pub props: Data,
}

impl Instance {
    /// Where the app keeps it. A mod instance is the app's own (`mod#2`,
    /// the same wherever it is mounted), except `explorer` instances are
    /// app-global only when mounted by `shell` or `editor` (or their
    /// components); any other mod's mount stays under its own owner prefix
    /// (`other/explorer#2`) so it cannot collide with a real tab or inherit
    /// `explorer`'s `provider:files` trust. A chat's window
    /// ([`chat_window`]) and an app the shell shows ([`SHOWN`]) are themselves
    /// only where `shell` mounts them, so no other mod uses what the user
    /// allowed that chat or app. A component's belongs to the
    /// module that drew it (`editor/tabbed#main`), so two mods' tab bars
    /// differ.
    pub fn key(&self, owner: &str) -> String {
        match &self.of {
            // A preview's or a scratch mod's instances stay inside it: never
            // a real one's state. Untrusted mounts of `explorer` stay scoped
            // to their owner for the same reason, and of a chat's window or
            // an app as the shell shows it.
            InstanceOf::Mod(name)
                if owner.starts_with(crate::workspace::DEMO)
                    || crate::workspace::scratch(owner)
                    || (name == EXPLORER
                        && !matches!(
                            owner.split('/').next(),
                            Some(crate::workspace::SHELL | EDITOR)
                        ))
                    || ((chat_window(name) || self.id == SHOWN)
                        && owner.split('/').next() != Some(crate::workspace::SHELL)) =>
            {
                format!("{owner}/{name}#{}", self.id)
            },
            InstanceOf::Mod(name) => format!("{name}#{}", self.id),
            InstanceOf::Component(name) => format!("{owner}/{name}#{}", self.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chats_window_is_itself_only_in_the_shell() {
        let mount = |name: &str| Instance {
            of: InstanceOf::Mod(name.to_owned()),
            id: "shown".to_owned(),
            props: Data::Nil,
        };
        let window = mount("window-7");
        assert_eq!(window.key("shell"), "window-7#shown");
        assert_eq!(window.key("shell/window-frame#w1"), "window-7#shown");
        for other in ["evil", "editor", "window-8", "window-7#shown", "shell#x"] {
            assert_eq!(window.key(other), format!("{other}/window-7#shown"));
        }
        for plain in ["window-", "window-notes", "window-7b", "my-window-7"] {
            let mut mount = mount(plain);
            mount.id = "mine".to_owned();
            assert_eq!(mount.key("evil"), format!("{plain}#mine"));
        }
    }

    #[test]
    fn an_app_is_as_the_shell_shows_it_only_in_the_shell() {
        let app = Instance {
            of: InstanceOf::Mod("linear".to_owned()),
            id: SHOWN.to_owned(),
            props: Data::Nil,
        };
        assert_eq!(app.key("shell/app-chat#c"), "linear#shown");
        for other in ["evil", "editor", "linear", "shell#x"] {
            assert_eq!(app.key(other), format!("{other}/linear#shown"));
        }
    }

    #[test]
    fn untrusted_explorer_mounts_stay_scoped_to_their_owner() {
        let mount = Instance {
            of: InstanceOf::Mod(EXPLORER.to_owned()),
            id: "main-2".to_owned(),
            props: Data::Nil,
        };
        assert_eq!(mount.key("shell"), "explorer#main-2");
        assert_eq!(mount.key("shell/tabbed#main"), "explorer#main-2");
        assert_eq!(mount.key("editor"), "explorer#main-2");
        assert_eq!(mount.key("editor/tab-view#main"), "explorer#main-2");
        assert_eq!(mount.key("evil"), "evil/explorer#main-2");
        assert_eq!(
            mount.key("evil/tab-view#main"),
            "evil/tab-view#main/explorer#main-2"
        );
        assert_eq!(
            mount.key("editor#fake/tab-view#main"),
            "editor#fake/tab-view#main/explorer#main-2"
        );
    }
}
