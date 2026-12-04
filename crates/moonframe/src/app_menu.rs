//! A shell menu titled `app` is no menu of its own: its items join the app
//! menu right after About, between lines, in Moonframe's own bar and in a
//! host's (`host_menus`), with everything a shell menu item takes.

use {
    crate::actions::shell_items,
    gpui_kit::{Menu, MenuItem},
    moonframe_core::AppMenu,
};

/// The title of the shell menu whose items join the app menu.
const TITLE: &str = "app";

/// Whether the bar shows `menu` as a menu of its own: any but `app`.
pub(crate) fn stands_alone(menu: &AppMenu) -> bool {
    menu.title != TITLE
}

/// Puts the items of the shell's `app` menus into `app`, the bar's app
/// menu, after its first item (About), with a line on each side where it
/// has none already.
pub(crate) fn join(app: &mut Menu, shell: &[AppMenu]) {
    let own: Vec<MenuItem> = shell
        .iter()
        .filter(|menu| !stands_alone(menu))
        .flat_map(shell_items)
        .collect();
    if own.is_empty() {
        return;
    }
    let at = app.items.len().min(1);
    let line =
        |item: Option<&MenuItem>| item.is_some_and(|item| !matches!(item, MenuItem::Separator));
    let before = line(at.checked_sub(1).and_then(|index| app.items.get(index)));
    let after = line(app.items.get(at));
    let rows = before
        .then(MenuItem::separator)
        .into_iter()
        .chain(own)
        .chain(after.then(MenuItem::separator));
    app.items.splice(at..at, rows);
}
