//! The options Moonframe reads itself before a command or a folder,
//! declared once: [`super::parse_args`] knows them by [`Own::named`], and
//! [`OWN_OPTIONS`] keeps any app from declaring one of them.

/// Declares each of Moonframe's own options once: its variant, its
/// `--name` and, for one that takes a value, what the value is (for "needs
/// a folder").
macro_rules! own_options {
    ($($variant:ident = $name:literal $(($what:literal))?,)*) => {
        /// One of Moonframe's own options.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Own {
            $($variant,)*
        }

        /// Moonframe's own options and whether each takes a value: no app
        /// may declare one.
        pub(crate) const OWN_OPTIONS: &[(&str, bool)] =
            &[$(($name, own_options!(@takes $($what)?)),)*];

        impl Own {
            /// The option `--name` names, if it is one of Moonframe's.
            pub(super) fn named(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// What its value is, for one that takes a value.
            pub(super) fn needs(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => own_options!(@needs $($what)?),)*
                }
            }
        }
    };
    (@takes $what:literal) => { true };
    (@takes) => { false };
    (@needs $what:literal) => { Some($what) };
    (@needs) => { None };
}

own_options! {
    // keep-sorted start
    Background = "background",
    Catalogue = "catalogue",
    Check = "check",
    Component = "component" ("a name"),
    Dev = "dev",
    Help = "help",
    NoUser = "no-user",
    PreviewOnly = "preview-only",
    Profile = "profile" ("a name"),
    Release = "release",
    User = "user" ("a folder"),
    // keep-sorted end
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn each_own_option_is_named_and_takes_what_the_list_says() {
        for (name, takes) in OWN_OPTIONS {
            let own = Own::named(name).unwrap();
            assert_eq!(own.needs().is_some(), *takes, "--{name}");
        }
        assert_eq!(Own::named("user"), Some(Own::User));
        assert!(Own::needs(Own::User).is_some());
        assert_eq!(Own::named("nope"), None);
    }
}
