//! The menu bar. Rune's items take a plain `fn`, so each is a numbered slot
//! that reads what it does from the shell's menus as they stand now.

use {
    crate::Ui,
    moonframe_core::{
        Action, ActionPermission, ActionScope, Data, MenuEntry, SHELL, SemanticAction, Workspace,
    },
    rune::{AppHandle, MenuItem, Tx},
};

/// The most items the shell's menus can have.
const SLOTS: usize = 64;

/// A menu item, in whichever window is in front: a mod's window hands the
/// main one what it does not do itself (see `Ui::act`).
fn fire<const SLOT: usize>(ui: &mut Ui, tx: &mut Tx) {
    let action = ui.shared.menu_actions.borrow().get(SLOT).cloned();
    if let Some(action) = action {
        ui.dispatch_menu_action(&action, tx);
    }
}

macro_rules! slots {
    ($($slot:literal)*) => {
        [$(fire::<$slot> as fn(&mut Ui, &mut Tx)),*]
    };
}

const FIRE: [fn(&mut Ui, &mut Tx); SLOTS] = slots![
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31
    32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
];

impl Ui {
    /// Dispatch a shell menu item while respecting any live `ui.declare_action`
    /// availability guard on the target owner. Verified declared actions run as
    /// their owning mod; disabled or unmounted declared actions are refused.
    pub(crate) fn dispatch_menu_action(&mut self, action: &Action, tx: &mut Tx) -> bool {
        let (from, resolved) = match resolve_menu_dispatch(&self.workspace(), action) {
            MenuDispatch::Disabled => return false,
            MenuDispatch::Declared { owner, action } => (owner, action),
            MenuDispatch::Plain(action) => (SHELL.to_owned(), action),
        };
        self.act(&from, &resolved, tx);
        true
    }

    /// The shell's menus as Rune's items, keeping what each does.
    fn menu_items(&mut self) -> Vec<MenuItem<Ui>> {
        let mut actions: Vec<Action> = Vec::new();
        let workspace = self.workspace();
        let title = workspace
            .about()
            .name
            .unwrap_or_else(|| moonframe_packages::identity().title.clone());
        // First in the app menu, where the system's own About was.
        let mut items = vec![MenuItem::new(format!("About {title}"), show_about).id("about")];
        for menu in workspace.menus() {
            for entry in &menu.items {
                match entry {
                    MenuEntry::Separator => {
                        items.push(MenuItem::separator().menu(menu.title.clone()));
                    },
                    MenuEntry::Item(item) if entry.listed() => {
                        let Some(slot) = FIRE.get(actions.len()) else {
                            tracing::warn!("the menus have more than {SLOTS} items");
                            continue;
                        };
                        items.push(
                            MenuItem::new(item.label.clone(), *slot)
                                .id(format!("{}/{}", menu.title, item.label))
                                .menu(menu.title.clone()),
                        );
                        actions.push(item.action.clone());
                    },
                    MenuEntry::Item(_) => {},
                }
            }
        }
        drop(workspace);
        *self.shared.menu_actions.borrow_mut() = actions;
        items
    }

    /// Puts the shell's menus in the menu bar, if they changed.
    pub(crate) fn sync_menus(&mut self) {
        let menus = self.workspace().menus().to_vec();
        if self.shown_menus.as_ref() == Some(&menus) {
            return;
        }
        let Some(app) = self.app.clone() else {
            return;
        };
        self.shown_menus = Some(menus);
        // Each window has its own items, all doing the same: the bar shows
        // the front window's.
        let mut handles = self.shared.handles();
        if handles.is_empty() {
            handles.push(app);
        }
        for handle in handles {
            let items = self.menu_items();
            set(&handle, items);
        }
    }
}

/// The About panel, with what draws this build.
fn show_about(ui: &mut Ui, _: &mut Tx) {
    let about = ui.workspace().about();
    let name = about
        .name
        .clone()
        .unwrap_or_else(|| moonframe_packages::identity().title.clone());
    crate::dock::about_panel(&name, &about, ui.icon.as_deref(), "Rune");
}

/// Takes the system's own About out of the app menu, which knows neither the
/// app's version nor what draws it; true once it is gone.
#[cfg(target_os = "macos")]
pub(crate) fn drop_system_about() -> bool {
    use {
        objc2::{MainThreadMarker, sel},
        objc2_app_kit::NSApplication,
    };
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let Some(menu) = NSApplication::sharedApplication(main)
        .mainMenu()
        .and_then(|bar| bar.itemAtIndex(0))
        .and_then(|item| item.submenu())
    else {
        return false;
    };
    for index in 0..menu.numberOfItems() {
        if let Some(item) = menu.itemAtIndex(index)
            && item.action() == Some(sel!(orderFrontStandardAboutPanel:))
        {
            menu.removeItem(&item);
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn drop_system_about() -> bool {
    true
}

fn set(app: &AppHandle<Ui>, items: Vec<MenuItem<Ui>>) {
    // Windows and Linux have no native bar to put them in.
    if let Err(problem) = app.set_menu(items) {
        tracing::debug!("no menu bar: {problem:?}");
    }
}

/// Extract `(owner, SemanticAction)` when a menu item carries the exact
/// `{ action, id }` target produced by `ui.declare_action` / `ui.action`.
pub(crate) fn declared_action_target(action: &Action) -> Option<(&str, SemanticAction)> {
    let Action::Send { to, msg } = action else {
        return None;
    };
    let Data::Map(fields) = msg else {
        return None;
    };
    if fields.len() != 2 {
        return None;
    }
    let name = fields.get("action").and_then(Data::as_str)?;
    let id = fields.get("id").and_then(Data::as_str)?;
    Some((to.as_deref().unwrap_or(SHELL), SemanticAction {
        action: name.to_owned(),
        id: id.to_owned(),
    }))
}

/// How a shell menu item should be dispatched after checking any matching
/// `ui.declare_action` target on the live workspace.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuDispatch {
    Disabled,
    Declared { owner: String, action: Action },
    Plain(Action),
}

/// Resolve a shell menu action against the target owner's live declared-action
/// catalog so Rune menu items match GPUI, buttons, shortcuts, and `WindowAgent`.
pub(crate) fn resolve_menu_dispatch(workspace: &Workspace, action: &Action) -> MenuDispatch {
    let Some((owner, target)) = declared_action_target(action) else {
        return MenuDispatch::Plain(action.clone());
    };
    let scope = ActionScope {
        namespace: None,
        permission: ActionPermission::Operate,
    };
    let Ok(catalog) = workspace.view_actions(owner, scope) else {
        return if owner == SHELL {
            MenuDispatch::Plain(action.clone())
        } else {
            MenuDispatch::Disabled
        };
    };
    let Some(item) = catalog.actions.iter().find(|item| item.target == target) else {
        return if owner == SHELL {
            MenuDispatch::Plain(action.clone())
        } else {
            MenuDispatch::Disabled
        };
    };
    if item.disabled
        || item.ambiguous
        || !item.supported
        || workspace
            .checked_action_reference(owner, scope, &target, &catalog.revision)
            .is_err()
    {
        return MenuDispatch::Disabled;
    }
    let Action::Send { msg, .. } = action else {
        return MenuDispatch::Disabled;
    };
    MenuDispatch::Declared {
        owner: owner.to_owned(),
        action: Action::Send {
            to: None,
            msg: msg.clone(),
        },
    }
}

#[cfg(test)]
pub(crate) fn semantic_menu_available(workspace: &Workspace, action: &Action) -> Option<bool> {
    match resolve_menu_dispatch(workspace, action) {
        MenuDispatch::Declared { .. } => Some(true),
        MenuDispatch::Disabled => Some(false),
        MenuDispatch::Plain(_) => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        moonframe_core::{DEVTOOLS, Devtools, Request, with_fields},
        std::{fs, path::Path},
    };

    #[test]
    fn rune_menus_enforce_shared_declared_action_guards_across_shell_explorer_and_devtools() {
        let dir = tempfile::tempdir().unwrap();
        let sample = dir.path().join("sample.luau");
        fs::write(
            &sample,
            "return mod { view = function() return ui.text 'hi' end }",
        )
        .unwrap();
        let app_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let mut ws = Workspace::open(app_dir.as_path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());

        let view_menu = ws
            .menus()
            .iter()
            .find(|menu| menu.title == "View")
            .cloned()
            .expect("View menu in app/main.luau");
        let item_action = |label: &str| {
            view_menu
                .items
                .iter()
                .find_map(|entry| match entry {
                    MenuEntry::Item(item) if item.label == label => Some(item.action.clone()),
                    _ => None,
                })
                .expect(label)
        };

        // Shell panel toggle is enabled and dispatches cleanly through resolve_menu_dispatch.
        let toggle_left = item_action("Toggle Left Sidebar");
        let MenuDispatch::Declared {
            owner: left_owner,
            action: left_action,
        } = resolve_menu_dispatch(&ws, &toggle_left)
        else {
            panic!("expected declared dispatch for shell.toggle_left");
        };
        assert_eq!(left_owner, SHELL);
        let before_left = ws.shell().state_field("left");
        ws.dispatch(&left_owner, &left_action);
        assert_ne!(ws.shell().state_field("left"), before_left);

        // Explorer root toggle shares one declaration between row, menu, and semantic API.
        ws.set_host(
            "files",
            Data::map([
                ("root", Data::from("demo")),
                ("path", Data::from("/demo")),
                ("available", Data::Bool(true)),
                ("dirs", Data::map([("", Data::List(vec![]))])),
            ]),
        );
        let toggle_root = item_action("Toggle Explorer Root");
        let MenuDispatch::Declared {
            owner: exp_owner,
            action: exp_action,
        } = resolve_menu_dispatch(&ws, &toggle_root)
        else {
            panic!("expected declared dispatch for explorer.toggle_root");
        };
        assert_eq!(exp_owner, "explorer");
        let before_collapsed = ws.slot("explorer").unwrap().state_field("collapsed");
        ws.dispatch(&exp_owner, &exp_action);
        assert_ne!(
            ws.slot("explorer").unwrap().state_field("collapsed"),
            before_collapsed
        );

        // DevTools save menu item respects the same disabled/enabled guard as button & shortcut.
        let save_action = item_action("Save Inspected Source");
        ws.send(
            DEVTOOLS,
            DEVTOOLS,
            Data::map([("select_tab", Data::from("source"))]),
        );
        ws.app_topic(
            "selection",
            DEVTOOLS,
            Data::map([
                ("mod", Data::from("shell")),
                ("file", Data::from(sample.to_str().unwrap())),
                ("element", Data::from("text")),
            ]),
        );
        let reply = ws
            .take_requests()
            .into_iter()
            .find_map(|(owner, req)| match req {
                Request::Devtools(Devtools::Read { reply, .. }) if owner == DEVTOOLS => Some(reply),
                _ => None,
            })
            .expect("devtools read request");
        ws.send(
            DEVTOOLS,
            DEVTOOLS,
            with_fields(
                &reply,
                [(
                    "text".into(),
                    Data::from(fs::read_to_string(&sample).unwrap()),
                )]
                .into(),
            ),
        );
        assert_eq!(semantic_menu_available(&ws, &save_action), Some(false));

        ws.send(
            DEVTOOLS,
            DEVTOOLS,
            Data::map([
                ("msg", Data::from("edit")),
                (
                    "value",
                    Data::from("return mod { view = function() return ui.text 'changed' end }"),
                ),
            ]),
        );
        assert_eq!(semantic_menu_available(&ws, &save_action), Some(true));
        assert!(ws.mod_keys().any(|(owner, _)| owner == DEVTOOLS));
    }
}
