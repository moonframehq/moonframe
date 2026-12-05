//! A shell menu titled `app` is no menu of its own: its items join the app
//! menu right after About, between lines, in Moonframe's own bar and in a
//! host's (`host_menus`), with everything a shell menu item takes.
//!
//! A shell row never passes for one of the host's: a row whose label names
//! a row the app menu already has (Quit, Check for Updates… when the app
//! names its repository, a host's own rows) or Developer Mode, which is
//! always the host's, is left out, so choosing a row that reads like the
//! host's always runs the host's. Its shortcut runs nothing either
//! ([`hidden`]).

use {
    crate::actions::shell_items,
    gpui_kit::{Menu, MenuItem},
    moonframe_core::{AppMenu, MenuCommand, MenuEntry},
    std::{cell::RefCell, collections::BTreeSet},
};

/// The title of the shell menu whose items join the app menu.
const TITLE: &str = "app";

/// Labels only the host's rows take, wherever its bar shows them.
const RESERVED: &[&str] = &["Developer Mode"];

thread_local! {
    /// The ids of the `app` rows the bar last left out.
    static HIDDEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Whether the bar shows `menu` as a menu of its own: any but `app`.
pub(crate) fn stands_alone(menu: &AppMenu) -> bool {
    menu.title != TITLE
}

/// Whether `item` of the shell menu titled `menu` is an `app` row the bar
/// left out for taking a host row's label: it runs neither by its id nor
/// by its shortcut.
pub(crate) fn hidden(menu: &str, item: &MenuCommand) -> bool {
    menu == TITLE && HIDDEN.with_borrow(|hidden| hidden.contains(&item.id(menu)))
}

/// Puts the items of the shell's `app` menus into `app`, the bar's app
/// menu, after its first item (About), with a line on each side where it
/// has none already. Rows whose label is taken by the host are left out,
/// and kept as [`hidden`].
pub(crate) fn join(app: &mut Menu, shell: &[AppMenu]) {
    let taken: BTreeSet<String> = app
        .items
        .iter()
        .filter_map(label)
        .map(|name| key(&name))
        .chain(RESERVED.iter().map(|name| key(name)))
        .collect();
    let mut left_out = BTreeSet::new();
    let mut own = Vec::new();
    for menu in shell.iter().filter(|menu| !stands_alone(menu)) {
        // `shell_items` makes one row per entry, in order.
        for (entry, row) in menu.items.iter().zip(shell_items(menu)) {
            match entry {
                MenuEntry::Item(item) if taken.contains(&key(&item.label)) => {
                    left_out.insert(item.id(&menu.title));
                },
                _ => own.push(row),
            }
        }
    }
    HIDDEN.set(left_out);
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

/// A label as a reader takes it: only its letters and digits, lowercased,
/// with fullwidth forms as ASCII. Spacing, punctuation, an ellipsis and
/// characters that show nothing (zero-width, control, format) drop out, so
/// "check for updates..." and "Quit\u{200b} Acme" read as the host's
/// "Check for Updates…" and "Quit Acme".
fn key(label: &str) -> String {
    label
        .chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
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
                    MenuEntry::Item(MenuCommand {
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
    fn invisible_or_fullwidth_characters_do_not_free_a_label() {
        let mut app = host();
        join(&mut app, &[shell(&[
            "Check for Updates\u{2026}\u{200b}",
            "Quit\u{200b} Acme",
            "\u{feff}Quit\u{2060}Acme\u{0007}",
            "\u{ff31}uit Acme",
            "Developer\u{00ad} Mode",
        ])]);
        assert_eq!(names(&app), names(&host()));
    }

    #[test]
    fn a_left_out_row_is_hidden_so_its_shortcut_runs_nothing() {
        let menu = shell(&["Quit Acme", "Changelog"]);
        let mut app = host();
        join(&mut app, std::slice::from_ref(&menu));
        let rows: Vec<&MenuCommand> = menu
            .items
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item(item) => Some(item),
                MenuEntry::Separator => None,
            })
            .collect();
        assert!(hidden(TITLE, rows[0]));
        assert!(!hidden(TITLE, rows[1]));
        // The same label in a menu of its own is no `app` row.
        assert!(!hidden("File", rows[0]));
        // A bar built again without the row forgets it.
        join(&mut host(), &[shell(&["Changelog"])]);
        assert!(!hidden(TITLE, rows[0]));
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
