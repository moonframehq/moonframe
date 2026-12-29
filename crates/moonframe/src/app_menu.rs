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

mod skeleton;

use {
    crate::actions::shell_items,
    gpui_kit::{Menu, MenuItem},
    moonframe_core::{AppMenu, MenuCommand, MenuEntry},
    skeleton::key,
    std::{cell::RefCell, collections::BTreeSet},
};

/// The title of the shell menu whose items join the app menu.
const TITLE: &str = "app";

/// Labels only the host's rows take, wherever its bar shows them.
const RESERVED: &[&str] = &["Developer Mode"];

thread_local! {
    /// The skeletons of the labels the bar's app menu last had of its own,
    /// before any shell row joined: the host's, the same for every window,
    /// whichever window's shell built the bar.
    static TAKEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Whether the bar shows `menu` as a menu of its own: any but `app`.
pub(crate) fn stands_alone(menu: &AppMenu) -> bool {
    menu.title != TITLE
}

/// Whether `item` of the shell menu titled `menu` is an `app` row the bar
/// leaves out for taking a host row's label: it runs neither by its id nor
/// by its shortcut. Asked of the item the running window's own menus have,
/// so a window whose shell differs from the one that built the bar last
/// is answered for its own rows.
pub(crate) fn hidden(menu: &str, item: &MenuCommand) -> bool {
    menu == TITLE
        && (RESERVED
            .iter()
            .any(|name| skeleton::passes_for(&item.label, &key(name)))
            || TAKEN.with_borrow(|taken| taken_by(taken, &item.label)))
}

/// Whether a row labelled `label` passes for one whose skeleton is in
/// `taken`.
fn taken_by(taken: &BTreeSet<String>, label: &str) -> bool {
    taken.iter().any(|host| skeleton::passes_for(label, host))
}

/// Puts the items of the shell's `app` menus into `app`, the bar's app
/// menu, after its first item (About), with a line on each side where it
/// has none already. Rows whose label is taken by the host are left out,
/// and the host's labels kept for [`hidden`].
pub(crate) fn join(app: &mut Menu, shell: &[AppMenu]) {
    let taken: BTreeSet<String> = app
        .items
        .iter()
        .filter_map(label)
        .map(|name| key(&name))
        .chain(RESERVED.iter().map(|name| key(name)))
        .collect();
    let mut own = Vec::new();
    for menu in shell.iter().filter(|menu| !stands_alone(menu)) {
        // `shell_items` makes one row per listed entry, in order.
        let listed = menu.items.iter().filter(|entry| entry.listed());
        for (entry, row) in listed.zip(shell_items(menu)) {
            match entry {
                MenuEntry::Item(item) if taken_by(&taken, &item.label) => {},
                _ => own.push(row),
            }
        }
    }
    TAKEN.set(taken);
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
        MenuItem::SystemMenu(menu) => Some(menu.name.to_string()),
        MenuItem::Separator => None,
    }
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
                        once: false,
                        hidden: false,
                        requires_mod: None,
                        available: true,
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
        // A bar built again from another window's shell, without the row,
        // still leaves this window's copy hidden: it is the host's label.
        join(&mut host(), &[shell(&["Changelog"])]);
        assert!(hidden(TITLE, rows[0]));
        assert!(!hidden(TITLE, rows[1]));
        // A copy the bar never saw is hidden too, and Developer Mode always.
        let others = shell(&["Qu\u{130}t Acme", "Developer Mode"]);
        for entry in &others.items {
            if let MenuEntry::Item(item) = entry {
                assert!(hidden(TITLE, item), "{:?}", item.label);
            }
        }
    }

    #[test]
    fn a_hidden_row_is_not_listed_and_shifts_no_other() {
        let mut menu = shell(&["Palette", "Quit Acme", "Changelog"]);
        if let MenuEntry::Item(item) = &mut menu.items[0] {
            item.hidden = true;
        }
        let mut app = host();
        join(&mut app, std::slice::from_ref(&menu));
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
