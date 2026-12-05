//! A shell menu titled `app` is no menu of its own: its items join the app
//! menu right after About, between lines, in Moonframe's own bar and in a
//! host's (`host_menus`), with everything a shell menu item takes.
//!
//! A shell row never passes for one of the host's: a row whose label names
//! a row the app menu already has (Quit, Check for Updates… when the app
//! names its repository, a host's own rows) or Developer Mode, which is
//! always the host's, is left out, so choosing a row that reads like the
//! host's always runs the host's.

use {
    crate::actions::shell_items,
    gpui_kit::{Menu, MenuItem},
    moonframe_core::AppMenu,
};

/// The title of the shell menu whose items join the app menu.
const TITLE: &str = "app";

/// Labels only the host's rows take, wherever its bar shows them.
const RESERVED: &[&str] = &["Developer Mode"];

/// Whether the bar shows `menu` as a menu of its own: any but `app`.
pub(crate) fn stands_alone(menu: &AppMenu) -> bool {
    menu.title != TITLE
}

/// Puts the items of the shell's `app` menus into `app`, the bar's app
/// menu, after its first item (About), with a line on each side where it
/// has none already. Rows whose label is taken by the host are left out.
pub(crate) fn join(app: &mut Menu, shell: &[AppMenu]) {
    let taken: Vec<String> = app
        .items
        .iter()
        .filter_map(label)
        .map(|name| key(&name))
        .chain(RESERVED.iter().map(|name| key(name)))
        .collect();
    let own: Vec<MenuItem> = shell
        .iter()
        .filter(|menu| !stands_alone(menu))
        .flat_map(shell_items)
        .filter(|item| label(item).is_none_or(|name| !taken.contains(&key(&name))))
        .collect();
    if !own.iter().any(|item| !matches!(item, MenuItem::Separator)) {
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

/// The label a row shows, if it shows one.
fn label(item: &MenuItem) -> Option<String> {
    match item {
        MenuItem::Action { name, .. } => Some(name.to_string()),
        MenuItem::Submenu(menu) => Some(menu.name.to_string()),
        MenuItem::Separator | MenuItem::SystemMenu(_) => None,
    }
}

/// A label as a reader takes it: case, spacing and a closing ellipsis
/// aside, so "check for updates..." reads as "Check for Updates…".
fn key(label: &str) -> String {
    let words = label.split_whitespace().collect::<Vec<_>>().join(" ");
    words.trim_end_matches(['…', '.', ' ']).to_lowercase()
}

#[cfg(test)]
mod tests {
    use {super::*, crate::actions::Quit};

    fn shell(labels: &[&str]) -> AppMenu {
        AppMenu {
            title: TITLE.to_owned(),
            items: labels
                .iter()
                .map(|label| {
                    moonframe_core::MenuEntry::Item(moonframe_core::MenuCommand {
                        label: (*label).to_owned(),
                        action: moonframe_core::Action::Send {
                            to: None,
                            msg: moonframe_core::Data::from(*label),
                        },
                        shortcut: None,
                        checked: false,
                        check: None,
                    })
                })
                .collect(),
        }
    }

    fn names(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .map(|item| label(item).unwrap_or_else(|| "-".to_owned()))
            .collect()
    }

    fn host() -> Menu {
        Menu::new("Acme").items([
            MenuItem::action("About Acme", crate::actions::AboutApp),
            MenuItem::action("Check for Updates…", Quit),
            MenuItem::action("Quit Acme", Quit),
        ])
    }

    #[test]
    fn shell_rows_cannot_take_a_host_rows_label() {
        let mut app = host();
        join(&mut app, &[shell(&[
            "check for  updates...",
            "QUIT ACME",
            "Developer Mode",
            "About Acme",
            "Changelog",
        ])]);
        assert_eq!(names(&app), [
            "About Acme",
            "-",
            "Changelog",
            "-",
            "Check for Updates…",
            "Quit Acme",
        ]);
    }

    #[test]
    fn only_taken_rows_add_nothing() {
        let mut app = host();
        join(&mut app, &[shell(&["Quit Acme", "Developer Mode"])]);
        assert_eq!(names(&app), names(&host()));
    }

    #[test]
    fn an_apps_own_updater_row_shows_when_the_host_has_none() {
        let mut app = Menu::new("Acme").items([
            MenuItem::action("About Acme", crate::actions::AboutApp),
            MenuItem::action("Quit Acme", Quit),
        ]);
        join(&mut app, &[shell(&["Check for Updates…"])]);
        assert_eq!(names(&app), [
            "About Acme",
            "-",
            "Check for Updates…",
            "-",
            "Quit Acme",
        ]);
    }
}
