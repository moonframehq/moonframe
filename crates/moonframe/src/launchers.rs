//! Launchers (`app:launcher`): a mod of the app in the system's list of apps,
//! as `moonframe_packages::launchers` installs them. This is their icons, and
//! what each opens; `app::launchers` hears the mods and `app::home` opens
//! the windows.

pub(crate) use moonframe_packages::launchers::Installed;
use {
    moonframe_core::{Data, Instance, InstanceOf},
    moonframe_packages::launchers::window_app_id,
};

#[cfg(feature = "launchers")]
pub(crate) mod icon;

/// The copy of a mod `installed` opens, as the shell mounts it.
pub(crate) fn instance(installed: &Installed) -> Instance {
    let window = &installed.window;
    Instance {
        of: InstanceOf::Mod(window.of.clone()),
        id: window.id.clone(),
        props: moonframe_providers::from_json(&window.props).unwrap_or(Data::Nil),
    }
}

/// The app its window is to the window system: on Linux the name of its
/// `.desktop` file, which has its icon.
pub(crate) fn app_id(installed: &Installed) -> String {
    window_app_id(&crate::app_id(), &installed.window.of)
}

/// The mod whose window `link` (as `app/url` has it) opens:
/// `<scheme>://window/<mod>`.
pub(crate) fn opens(link: &Data) -> Option<&str> {
    if link.get("host")?.as_str()? != "window" {
        return None;
    }
    link.get("path")?.as_str()?.strip_prefix('/')
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_link_to_a_window_opens_one() {
        let link = |host: &str, path: &str| {
            Data::map([("host", Data::from(host)), ("path", Data::from(path))])
        };
        assert_eq!(opens(&link("window", "/saved-3")), Some("saved-3"));
        assert_eq!(opens(&link("saved", "/saved-3")), None);
        assert_eq!(
            opens(&Data::map([("path", "/window/saved-3".into())])),
            None
        );
    }
}
