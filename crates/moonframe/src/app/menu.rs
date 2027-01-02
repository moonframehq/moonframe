//! The shell's menu items, run by their keys or ids (the app-wide menu
//! actions are the hub's).

use super::*;

impl MoonframeApp {
    /// A keystroke no overlay, field or terminal took: a shell menu item
    /// whose shortcut is a single typing key (`j`, `shift-c`) runs, as a
    /// mail client's keys do, but only in the main window and while no
    /// text field or terminal has focus, so typing is never taken. Returns
    /// whether one ran.
    pub(crate) fn menu_keystroke(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_main(window) || self.inputs.any_focused(window, cx) {
            return false;
        }
        #[cfg(feature = "terminal")]
        if self.terminals.any_focused(window) {
            return false;
        }
        let modifiers = keystroke.modifiers;
        let pressed = moonframe_core::Pressed {
            key: &keystroke.key,
            text: keystroke.key_char.as_deref(),
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            cmd: modifiers.platform,
        };
        let mac = cfg!(target_os = "macos");
        self.run_menu_item_where(None, Some(&keystroke.key), window, cx, |_, item| {
            item.shortcut
                .as_ref()
                .is_some_and(|chord| chord.types_text() && chord.matches(&pressed, mac))
        })
    }

    /// The shell menu item whose (non-typing) shortcut is `keystroke`, in
    /// GPUI's spelling, runs, in the window in front: the main one, or the
    /// mod `front`'s. Returns whether one did.
    pub(crate) fn run_menu_key(
        &mut self,
        keystroke: &str,
        front: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The key after its modifiers (`cmd-enter`'s `enter`, `cmd--`'s `-`).
        let key = match keystroke.rsplit('-').next() {
            Some("") | None => "-",
            Some(key) => key,
        };
        self.run_menu_item_where(front, Some(key), window, cx, |_, item| {
            item.shortcut.as_ref().is_some_and(|chord| {
                !chord.types_text() && crate::actions::keystroke(chord) == keystroke
            })
        })
    }

    /// Runs the shell menu item `id`, as a click from the shell would, in
    /// the window in front: the main one, or the mod `front`'s.
    pub(crate) fn run_menu_item(
        &mut self,
        id: &str,
        front: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.run_menu_item_where(front, None, window, cx, |title, item| item.id(title) == id) {
            tracing::warn!("no menu item {:?} any more", id.replace('\u{1f}', " > "));
        }
    }

    /// Runs the first shell menu item `matches` picks (given its menu's
    /// title) in the window in front, by its shortcut's `key` when a key
    /// ran it: with a mod's window there, `front`, its message says so as
    /// `window = "<mod>"` and its command acts on that window. Returns
    /// whether there was one.
    fn run_menu_item_where(
        &mut self,
        front: Option<&str>,
        key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
        matches: impl Fn(&str, &moonframe_core::MenuCommand) -> bool,
    ) -> bool {
        let item = self.workspace.menus().iter().find_map(|menu| {
            menu.items.iter().find_map(|entry| match entry {
                // An `app` row the bar left out for taking a host row's
                // label runs by neither its id nor its shortcut.
                moonframe_core::MenuEntry::Item(item)
                    if item.available
                        && matches(&menu.title, item)
                        && !crate::app_menu::hidden(&menu.title, item) =>
                {
                    Some((item.action.clone(), item.once))
                },
                _ => None,
            })
        });
        // Keep clipboard and undo shortcuts in a focused editor, even if it
        // leaves Option-Command-V unhandled. Otherwise a paste can move files.
        if matches!(key, Some("c" | "v" | "z"))
            && let Some((Action::Send { to: Some(to), .. }, _)) = &item
            && self
                .workspace
                .host_value("fs")
                .and_then(|fs| fs.get("file_exchange"))
                .and_then(Data::as_str)
                == Some(to.as_str())
            && self.inputs.any_focused(window, cx)
        {
            return false;
        }
        match item {
            // Its held shortcut's repeat, for an item that runs once per
            // press: taken, running nothing.
            Some((_, true)) if crate::key_repeat::repeating() => true,
            Some((action, once)) => {
                // Its key's repeats then go nowhere, whatever it opens
                // or closes.
                if let Some(key) = key.filter(|_| once) {
                    crate::key_repeat::acted_once(key);
                }
                // Respect the target mod's live `ui.declare_action` availability
                // guard and invoke verified declared actions as their owning mod
                // so menu clicks, shortcuts, buttons, and `WindowAgent` stay in sync.
                let (from, resolved) = match resolve_menu_dispatch(&self.workspace, &action) {
                    MenuDispatch::Disabled => return true,
                    MenuDispatch::Declared { owner, action } => (owner, action),
                    MenuDispatch::Plain(action) => (SHELL.to_owned(), action),
                };
                let action = match (resolved, front) {
                    (Action::Send { to, msg }, Some(front)) => Action::Send {
                        to,
                        msg: moonframe_core::with_fields(
                            &msg,
                            [("window".to_owned(), Data::from(front))].into(),
                        ),
                    },
                    (action, _) => action,
                };
                let via = if key.is_some() {
                    moonframe_activity::Via::Key
                } else {
                    moonframe_activity::Via::Menu
                };
                if key.is_some() {
                    self.agents_yield_to(&from, &action, cx);
                }
                self.dispatch_via(&from, &action, via, key.map(str::to_owned), window, cx);
                true
            },
            None => false,
        }
    }

    /// The About panel: the app's name, icon and version, and what the
    /// shell's `about` says. macOS's own panel there; a toast elsewhere.
    pub(crate) fn show_about(&mut self, cx: &mut Context<Self>) {
        let about = self.workspace.about();
        let name = about.name.clone().unwrap_or_else(crate::title);
        let icon = self.folders.icon();
        let renderer = crate::player::renderer(cx);
        if crate::dock::about_panel(&name, &about, icon.as_deref(), renderer) {
            return;
        }
        let text = format!(
            "{name} {} ({}): {}",
            crate::dock::shown_version(&about),
            crate::dock::built_on(),
            crate::dock::credits(&about, renderer).replace("\n\n", " · "),
        );
        self.show_toast_text(text.into(), cx);
    }
}

/// A theme's name; the stock look's for `None`.
pub(super) fn name_of(scheme: Option<&Scheme>) -> &'static str {
    scheme.map_or(themes::DEFAULT, |scheme| scheme.name)
}

/// The stock look as a theme picker shows it, in dark windows or light
/// ones: gpui-component's colors with the stylesheet's over them.
pub(super) fn stock_preview(
    overrides: &[(Token, moonframe_core::Shade)],
    dark: bool,
) -> themes::Preview {
    let mut preview = if dark {
        themes::STOCK_DARK
    } else {
        themes::STOCK_LIGHT
    };
    for (token, shade) in overrides {
        // `0xRRGGBBAA`, without the alpha.
        let color = if dark {
            shade.dark
        } else {
            shade.light
        } >> 8;
        match token {
            Token::Background => preview.background = color,
            Token::Foreground => preview.foreground = color,
            Token::Accent => preview.accent = color,
            _ => {},
        }
    }
    preview
}

/// Whether the system's appearance is a dark one.
pub(super) fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Extract `(owner, SemanticAction)` when a menu item's message matches the
/// `{ action, id }` shape emitted by `ui.declare_action` / `ui.action`.
pub(crate) fn declared_action_target(
    action: &Action,
) -> Option<(&str, moonframe_core::SemanticAction)> {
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
    Some((
        to.as_deref().unwrap_or(SHELL),
        moonframe_core::SemanticAction {
            action: name.to_owned(),
            id: id.to_owned(),
        },
    ))
}

/// How a shell menu item or menu shortcut should be dispatched after checking
/// any matching `ui.declare_action` target on the live workspace.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuDispatch {
    /// Declared action is currently disabled, ambiguous, unsupported, or unmounted.
    Disabled,
    /// Verified enabled declared action, dispatched directly as its owning mod.
    Declared { owner: String, action: Action },
    /// Ordinary shell menu command or message.
    Plain(Action),
}

/// Resolve a shell menu action against the target owner's live declared-action
/// catalog so menu clicks and shortcuts share the exact same availability guard
/// and owner dispatch boundary as buttons and `WindowAgent::invoke_action`.
pub(crate) fn resolve_menu_dispatch(workspace: &Workspace, action: &Action) -> MenuDispatch {
    let Some((owner, target)) = declared_action_target(action) else {
        return MenuDispatch::Plain(action.clone());
    };
    let scope = moonframe_core::ActionScope {
        namespace: None,
        permission: moonframe_core::ActionPermission::Operate,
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

/// Query the target owner's live view-action catalog for a menu item targeting
/// a declared action. Returns `Some(true)` if enabled, `Some(false)` if
/// currently disabled/ambiguous/unsupported/unmounted, or `None` for plain items.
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
        super::{declared_action_target, semantic_menu_available},
        moonframe_core::{
            Action, ActionPermission, ActionScope, DEVTOOLS, Data, Devtools, MenuEntry, Request,
            SHELL, SemanticAction, Workspace, with_fields,
        },
        std::{fs, path::Path},
    };

    #[test]
    fn declared_action_target_parses_only_exact_action_id_maps() {
        let valid = Action::Send {
            to: Some("devtools".into()),
            msg: Data::map([
                ("action", Data::from("devtools.save")),
                ("id", Data::from("source")),
            ]),
        };
        assert_eq!(
            declared_action_target(&valid),
            Some(("devtools", SemanticAction {
                action: "devtools.save".into(),
                id: "source".into(),
            }))
        );
        let shell_default = Action::Send {
            to: None,
            msg: Data::map([
                ("action", Data::from("shell.toggle_left")),
                ("id", Data::from("left")),
            ]),
        };
        assert_eq!(declared_action_target(&shell_default).unwrap().0, SHELL);
        let plain = Action::Send {
            to: None,
            msg: Data::from("toggle-left"),
        };
        assert_eq!(declared_action_target(&plain), None);
    }

    #[test]
    fn shared_declared_actions_sync_menu_shortcut_button_and_semantic_dispatch() {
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

        // Check shell's View menu exposes the single-declaration actions cleanly.
        let view_menu = ws
            .menus()
            .iter()
            .find(|menu| menu.title == "View")
            .cloned()
            .expect("View menu in app/main.luau");
        let find_item = |label: &str| {
            view_menu
                .items
                .iter()
                .find_map(|entry| match entry {
                    MenuEntry::Item(item) if item.label == label => Some(item.clone()),
                    _ => None,
                })
                .expect(label)
        };
        let toggle_left = find_item("Toggle Left Sidebar");
        assert!(toggle_left.shortcut.is_some());
        assert_eq!(
            semantic_menu_available(&ws, &toggle_left.action),
            Some(true)
        );
        let save_item = find_item("Save Inspected Source");
        assert_eq!(
            declared_action_target(&save_item.action).unwrap().0,
            DEVTOOLS
        );

        // Open DevTools on the Source tab with a clean file: `devtools.save` is disabled.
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
        assert_eq!(semantic_menu_available(&ws, &save_item.action), Some(false));

        // Typing into Source makes `devtools.save` available across button, shortcut, menu, and semantic API.
        ws.send(
            DEVTOOLS,
            DEVTOOLS,
            Data::map([
                ("msg", Data::from("edit")),
                (
                    "value",
                    Data::from("return mod { view = function() return ui.text 'edited' end }"),
                ),
            ]),
        );
        assert_eq!(semantic_menu_available(&ws, &save_item.action), Some(true));

        // Explorer's root toggle is also driven by one `ui.declare_action`.
        ws.set_host(
            "files",
            Data::map([
                ("root", Data::from("demo")),
                ("path", Data::from("/demo")),
                ("available", Data::Bool(true)),
                ("dirs", Data::map([("", Data::List(vec![]))])),
            ]),
        );
        let toggle_root = find_item("Toggle Explorer Root");
        assert_eq!(
            semantic_menu_available(&ws, &toggle_root.action),
            Some(true)
        );
        let scope = ActionScope {
            namespace: None,
            permission: ActionPermission::Operate,
        };
        let rev = ws.view_actions("explorer", scope).unwrap().revision;
        ws.invoke_action(
            "explorer",
            scope,
            &SemanticAction {
                action: "explorer.toggle_root".into(),
                id: "root".into(),
            },
            &rev,
        )
        .unwrap();
    }
}
