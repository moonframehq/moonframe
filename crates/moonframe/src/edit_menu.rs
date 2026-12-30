//! The menu bar's Edit menu: Undo, Redo, Cut, Copy, Paste and Select All
//! for the field or the selectable text that has focus, each enabled only
//! when what has focus takes it, and shown with its keys. A shell menu
//! titled "Edit" joins its items after them, as one titled "View" joins
//! View. As macOS orders it, Edit comes after File, or after the app menu
//! when the shell has no File. A host that keeps its own bar keeps its own
//! Edit menu.

use gpui_kit::{Menu, MenuItem, base::input};

/// The title of the Edit menu, and of the shell menu that joins it.
pub(crate) const TITLE: &str = "Edit";

/// Puts the Edit menu into `bar` (the app menu and the shell's menus so
/// far), with `shell`, the items of the shell's own Edit menu, last.
pub(crate) fn place(bar: &mut Vec<Menu>, shell: Vec<MenuItem>) {
    let mut items = vec![
        MenuItem::action("Undo", input::Undo),
        MenuItem::action("Redo", input::Redo),
        MenuItem::separator(),
        MenuItem::action("Cut", input::Cut),
        MenuItem::action("Copy", input::Copy),
        MenuItem::action("Paste", input::Paste),
        MenuItem::action("Select All", input::SelectAll),
    ];
    if !shell.is_empty() {
        items.push(MenuItem::separator());
        items.extend(shell);
    }
    let at = bar
        .iter()
        .position(|menu| menu.name.as_ref() == "File")
        .map_or(1, |file| file + 1)
        .min(bar.len());
    bar.insert(at, Menu::new(TITLE).items(items));
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonframe_core::{Action, AppMenu, Data, MenuCommand, MenuEntry},
    };

    fn menu(title: &str, label: &str) -> AppMenu {
        AppMenu {
            title: title.to_owned(),
            items: vec![MenuEntry::Item(MenuCommand {
                label: label.to_owned(),
                action: Action::Send {
                    to: None,
                    msg: Data::from("acme"),
                },
                shortcut: None,
                checked: false,
                check: None,
                once: false,
                hidden: false,
                requires_mod: None,
                available: true,
            })],
        }
    }

    fn names(bar: &[Menu]) -> Vec<String> {
        bar.iter().map(|menu| menu.name.to_string()).collect()
    }

    fn labels(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .map(|item| match item {
                MenuItem::Separator => "-".to_owned(),
                MenuItem::Action { name, .. } => name.to_string(),
                _ => "?".to_owned(),
            })
            .collect()
    }

    #[test]
    fn edit_comes_after_file_or_the_app_menu() {
        let bar = crate::actions::menus(&[]);
        assert_eq!(names(&bar)[1], TITLE);
        assert_eq!(labels(&bar[1]), [
            "Undo",
            "Redo",
            "-",
            "Cut",
            "Copy",
            "Paste",
            "Select All"
        ]);
        let bar = names(&crate::actions::menus(&[
            menu("File", "New Note"),
            menu("Go", "Home"),
        ]));
        assert_eq!(&bar[1..4], ["File", TITLE, "Go"]);
    }

    #[test]
    fn the_shells_edit_menu_joins_it() {
        let bar = crate::actions::menus(&[menu("Edit", "Find…")]);
        let edits: Vec<&Menu> = bar
            .iter()
            .filter(|menu| menu.name.as_ref() == TITLE)
            .collect();
        assert_eq!(edits.len(), 1);
        let labels = labels(edits[0]);
        assert_eq!(&labels[labels.len() - 2..], ["-", "Find…"]);
    }
}
