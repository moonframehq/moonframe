//! Permissions an app adds to Moonframe's own ([`crate::Grants`]), for what
//! its native providers publish and take.
//!
//! An app built on the library knows what its providers' data and messages
//! are worth; Moonframe does not. So the app declares each permission in the
//! words the user is asked with, says which provider's data it lets a
//! package read, and what each message to a provider takes:
//!
//! ```
//! use moonframe_core::{Data, HostPermission, HostPermissions, Needs};
//!
//! fn needs(message: &Data) -> Needs {
//!     match message.get("kind") {
//!         Some(Data::String(kind)) if &**kind == "open" => Needs::Click("tasks.open"),
//!         _ => Needs::Never,
//!     }
//! }
//!
//! let permissions = HostPermissions::new([
//!     HostPermission {
//!         name: "tasks.read",
//!         title: "Read your tasks",
//!         icon: "eye",
//!         what: "Read your tasks. It could send them to a website.",
//!     },
//!     HostPermission {
//!         name: "tasks.open",
//!         title: "Open tasks",
//!         icon: "arrow-right",
//!         what: "Open a task when you click something it drew.",
//!     },
//! ])
//! .reading("tasks", "tasks.read")
//! .sending("tasks", needs);
//! # assert!(permissions.get("tasks.read").is_some());
//! ```
//!
//! They hold for installed packages, and what those draw. The app's own mods
//! and the user's are never asked.

use {crate::Data, std::collections::BTreeMap};

/// As many as one [`Granted`] holds.
const MAX: usize = u32::BITS as usize;

/// A permission of the app's: its name in a package's `moonframe.toml`, a
/// short one for the user and its icon, and what they are told it allows.
/// Changing `what` asks everyone about it again; the others do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostPermission {
    pub name: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub what: &'static str,
}

/// What a package needs to send a message to one of the app's providers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Nothing: any package may.
    Nothing,
    /// The permission of this name.
    Permission(&'static str),
    /// The permission of this name, and the user's own click in what the
    /// package drew: never a timer, a provider's news or an agent.
    Click(&'static str),
    /// No package may.
    Never,
}

/// Which of the app's permissions a package has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Granted(u32);

impl Granted {
    /// None of them.
    pub const NONE: Self = Self(0);

    /// Whether it has all that `other` has.
    pub(crate) fn covers(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Those in both.
    pub(crate) fn common(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// These, and those of `other`.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// The app's permissions, and what each is for. What names a permission that
/// is not declared here is allowed to nobody.
#[derive(Clone, Debug, Default)]
pub struct HostPermissions {
    list: Vec<HostPermission>,
    /// The providers whose data takes a permission to read, and any one of
    /// which does.
    reads: BTreeMap<String, Granted>,
    sends: BTreeMap<String, fn(&Data) -> Needs>,
}

impl HostPermissions {
    /// The app's permissions, in the order the user reads them: 32 at most.
    pub fn new(permissions: impl IntoIterator<Item = HostPermission>) -> Self {
        let mut list: Vec<_> = permissions.into_iter().collect();
        if let Some(left_out) = list.get(MAX) {
            tracing::error!(
                "an app declares {MAX} permissions at most: `{}` and those after it are left out",
                left_out.name
            );
            list.truncate(MAX);
        }
        Self {
            list,
            ..Self::default()
        }
    }

    /// Keeps the data of `provider` from packages without `permission`: they
    /// get `{ private = true }` for it and hear nothing on its topic. Named
    /// again with another, either permission does.
    #[must_use]
    pub fn reading(mut self, provider: &str, permission: &str) -> Self {
        let granted = self.granted(permission);
        let reads = self.reads.entry(provider.to_owned()).or_default();
        *reads = reads.and(granted);
        self
    }

    /// Asks `needs` what each message a package sends to `provider` takes.
    #[must_use]
    pub fn sending(mut self, provider: &str, needs: fn(&Data) -> Needs) -> Self {
        self.sends.insert(provider.to_owned(), needs);
        self
    }

    /// The permission `name`, if the app has it.
    pub fn get(&self, name: &str) -> Option<&HostPermission> {
        self.list.iter().find(|one| one.name == name)
    }

    /// Every one, in the order the user reads them.
    pub fn iter(&self) -> impl Iterator<Item = &HostPermission> {
        self.list.iter()
    }

    /// Only the permission `name`; nothing if the app has none of that name.
    pub fn granted(&self, name: &str) -> Granted {
        let at = self.list.iter().position(|one| one.name == name);
        let Some(at) = at else {
            tracing::error!("the app declares no permission `{name}`");
            return Granted::NONE;
        };
        Granted(1 << at)
    }

    /// The providers whose data takes a permission, and whether `granted`
    /// has one that does.
    pub(crate) fn readable(&self, granted: Granted) -> impl Iterator<Item = (&str, bool)> {
        self.reads
            .iter()
            .map(move |(provider, any)| (provider.as_str(), granted.0 & any.0 != 0))
    }

    /// What it takes a package to send `message` to `provider`.
    pub(crate) fn needs(&self, provider: &str, message: &Data) -> Needs {
        (self.sends.get(provider)).map_or(Needs::Nothing, |needs| needs(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permission(name: &'static str) -> HostPermission {
        HostPermission {
            name,
            title: name,
            icon: "eye",
            what: name,
        }
    }

    #[test]
    fn what_names_no_permission_is_allowed_to_nobody() {
        let app = HostPermissions::new([permission("a"), permission("b")])
            .reading("one", "a")
            .reading("one", "b")
            .reading("two", "gone");
        let reads = |granted| app.readable(granted).collect::<Vec<_>>();
        let (a, b) = (app.granted("a"), app.granted("b"));
        assert_eq!(reads(Granted::NONE), [("one", false), ("two", false)]);
        assert_eq!(reads(a), [("one", true), ("two", false)]);
        assert_eq!(reads(a.and(b)), [("one", true), ("two", false)]);
        assert_eq!(app.granted("gone"), Granted::NONE);
        assert!(a.and(b).covers(b) && !a.covers(b));
    }

    #[test]
    fn those_past_the_last_that_fits_are_left_out() {
        const NAMES: [&str; 33] = {
            let mut names = ["many"; 33];
            names[31] = "last";
            names[32] = "over";
            names
        };
        let app = HostPermissions::new(NAMES.map(permission));
        assert_ne!(app.granted("last"), Granted::NONE);
        assert!(app.get("over").is_none());
    }
}
