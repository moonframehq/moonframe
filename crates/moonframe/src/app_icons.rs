//! What `--check` says of the app icons (`ui.icon "app-NAME"`) the views
//! drew: each must be the host's (`icons/app-NAME.svg` in its assets) or
//! in one of the app's folders, else it draws a placeholder.

use {
    gpui_kit::AssetSource,
    moonframe_core::{Roots, note_app_icons, noted_app_icons, read_app_icons},
    std::sync::Arc,
};

/// The host app's assets, which may ship app icons.
pub(crate) type Host = Option<Arc<dyn AssetSource>>;

/// What `open` makes, the app icons its views read noted for [`missing`].
pub(crate) fn noting<T>(open: impl FnOnce() -> T) -> T {
    note_app_icons();
    open()
}

/// The app icons the views read since `note_app_icons` that nothing ships,
/// or whose file is not taken (too large, unreadable), as problems named
/// `icons`.
pub(crate) fn missing(roots: &Roots, host: Option<&Arc<dyn AssetSource>>) -> Vec<(String, String)> {
    let shipped = read_app_icons(roots);
    let hosted = |name: &str| {
        let path = format!("icons/{name}.svg");
        host.is_some_and(|host| matches!(host.load(&path), Ok(Some(_))))
    };
    noted_app_icons()
        .into_iter()
        .filter(|name| !hosted(name))
        .filter_map(|name| {
            let problem = match shipped.get(&name) {
                Some(Ok(_)) => return None,
                Some(Err(problem)) => {
                    format!("`{name}` is drawn but its file is not taken: {problem}")
                },
                None => format!(
                    "`{name}` is drawn but nothing ships icons/{name}.svg: put it in the app's \
                     folder (or the host's assets); it draws a placeholder"
                ),
            };
            Some(("icons".to_owned(), problem))
        })
        .collect()
}
