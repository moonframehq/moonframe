use {
    gpui_kit::{App, KeyBinding, Menu, MenuItem},
    moonframe_core::{AppMenu, Appearance, Chord, MenuEntry},
};

gpui_kit::actions!(moonframe, [
    Quit,
    Reload,
    ToggleTheme,
    Inspect,
    Dismiss,
    BrowseComponents,
    ShowThemes,
    ShowPlugins,
    ShowSettings,
    InstallConfigurationSet,
    InstallConfigurationUrl,
    AboutApp,
    BuildApp,
    CheckForUpdates,
    ToggleBetaReleases,
    ToggleSlowAnimations,
    ToggleDeveloperMode,
    ToggleDevtools,
    UndoChange,
    RedoChange,
    NewWindow
]);

/// Runs a shell menu item, found by its id (menu title and label).
#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = moonframe, no_json)]
pub(crate) struct MenuSend {
    pub(crate) id: String,
}

/// A shell menu shortcut was pressed: the item it runs is looked up when
/// it is pressed, so a shortcut a reload took away or moved runs nothing.
#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = moonframe, no_json)]
pub(crate) struct MenuKey {
    pub(crate) keystroke: String,
}

/// Makes the window light, dark, or follow the system (View > Appearance).
#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = moonframe, no_json)]
pub(crate) struct SetAppearance {
    pub(crate) appearance: Appearance,
}

thread_local! {
    /// The appearance View > Appearance shows checked.
    static APPEARANCE: std::cell::Cell<Appearance> = const { std::cell::Cell::new(Appearance::System) };
}

/// Shows `appearance` checked in View > Appearance, from the next time the
/// menus are set.
pub(crate) fn show_appearance(appearance: Appearance) {
    APPEARANCE.set(appearance);
}

/// Opens the component browser on one component.
#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = moonframe, no_json)]
pub(crate) struct ShowComponent {
    pub(crate) name: String,
}

/// A key bound to the quick inspect shortcut: it picks only while it is
/// still the key `settings.toml` names.
#[derive(Clone, Debug, PartialEq, gpui_kit::Action)]
#[action(namespace = moonframe, no_json)]
pub(crate) struct QuickInspect {
    pub(crate) keystroke: String,
}

pub(crate) fn bind_keys(cx: &mut App) {
    // Tools for changing the app, only in Developer Mode: the window's key
    // context says `developer` then, so turning it off frees these keys
    // for the app's own menus.
    cx.bind_keys([
        KeyBinding::new("cmd-r", Reload, Some("MoonframeApp && developer")),
        KeyBinding::new("cmd-alt-i", Inspect, Some("MoonframeApp && developer")),
        KeyBinding::new(
            "cmd-alt-j",
            ToggleDevtools,
            Some("MoonframeApp && developer"),
        ),
        KeyBinding::new("cmd-alt-z", UndoChange, Some("MoonframeApp && developer")),
        KeyBinding::new(
            "cmd-alt-shift-z",
            RedoChange,
            Some("MoonframeApp && developer"),
        ),
        KeyBinding::new(
            "cmd-shift-k",
            BrowseComponents,
            Some("MoonframeApp && developer"),
        ),
    ]);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        // ⌘N, Ctrl-N elsewhere; a shell menu item with the same
        // shortcut, bound later, wins.
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-n"
            } else {
                "ctrl-n"
            },
            NewWindow,
            Some("MoonframeApp"),
        ),
        KeyBinding::new("cmd-shift-l", ToggleTheme, Some("MoonframeApp")),
        KeyBinding::new("cmd-k cmd-t", ShowThemes, Some("MoonframeApp")),
        // Escape in a terminal is the shell's (vim needs it).
        KeyBinding::new("escape", Dismiss, Some("MoonframeApp && !Terminal")),
        KeyBinding::new("escape", Dismiss, Some("Gallery")),
        KeyBinding::new("cmd-w", Dismiss, Some("Gallery")),
        KeyBinding::new("cmd-w", Dismiss, Some("ThemePicker")),
        // A shell menu item with the same shortcut, bound later, wins.
        #[cfg(feature = "connections")]
        KeyBinding::new("cmd-,", ShowSettings, Some("MoonframeApp")),
        // Where there is no app menu to choose it from.
        #[cfg(all(feature = "connections", not(target_os = "macos")))]
        KeyBinding::new("ctrl-,", ShowSettings, Some("MoonframeApp")),
        KeyBinding::new("escape", Dismiss, Some("Settings")),
        KeyBinding::new("cmd-w", Dismiss, Some("Settings")),
        KeyBinding::new("escape", Dismiss, Some("Plugins")),
        KeyBinding::new("cmd-w", Dismiss, Some("Plugins")),
    ]);
    // ⌘Q's place on Linux. In a terminal it is the shell's (XON, and what
    // programs bind it to). Bound in the windows' own contexts, so that a
    // shell menu item with the same shortcut, bound later, wins.
    if cfg!(target_os = "linux") {
        cx.bind_keys([KeyBinding::new("ctrl-q", Quit, Some(CTRL_Q_QUITS))]);
    }
    cx.bind_keys(
        CLOSES_MOD_WINDOW
            .iter()
            .map(|keystroke| KeyBinding::new(keystroke, Dismiss, Some("ModWindow"))),
    );
}

const CTRL_Q_QUITS: &str =
    "(MoonframeApp || ModWindow || Gallery || Plugins || ThemePicker) && !Terminal";

/// The keys that close a mod's window: a shell menu item never takes them
/// there.
const CLOSES_MOD_WINDOW: &[&str] = &["escape", "cmd-w"];

/// The menu of the tools for changing the app as it runs.
const DEVELOPER: &str = "Developer";

/// The menu bar: the app menu (About, the shell's `app` menu's items,
/// Check for Updates and Beta Releases when the app names its repository,
/// Quit), the shell's other `menus`, then
/// View, in Developer Mode Developer with the tools for changing the app
/// ([`developer_tools`]), and the shell's Window and Help. A shell menu
/// called View or Developer merges into that one.
pub(crate) fn menus(shell: &[AppMenu]) -> Vec<Menu> {
    let title = crate::title();
    let mut app_items = vec![
        MenuItem::action(format!("About {title}"), AboutApp),
        MenuItem::separator(),
        MenuItem::action("New Window", NewWindow),
    ];
    // Only an app with pages of its own there, or that is, or can be,
    // connected to something.
    #[cfg(feature = "connections")]
    if crate::host_menus::has_settings_pages() || !moonframe_connections::shared().is_empty() {
        app_items.push(MenuItem::action(settings_label(shell), ShowSettings));
    }
    // A sealed app keeps what it was built with.
    if !cfg!(feature = "sealed") {
        app_items.push(MenuItem::action("Plugins…", ShowPlugins));
    }
    // An app that names the GitHub repository it is released from.
    #[cfg(feature = "updates")]
    if crate::update::source().is_some() {
        app_items.push(MenuItem::action("Check for Updates…", CheckForUpdates));
        app_items.push(
            MenuItem::action("Beta Releases", ToggleBetaReleases).checked(crate::update::beta()),
        );
    }
    // Developer Mode: the tools for changing the app as it runs, which
    // its users can turn on too; the choice is kept.
    if cfg!(feature = "studio") {
        app_items.extend([
            MenuItem::separator(),
            MenuItem::action("Developer Mode", ToggleDeveloperMode).checked(!crate::release()),
            MenuItem::separator(),
        ]);
    } else {
        app_items.push(MenuItem::separator());
    }
    app_items.push(MenuItem::action(format!("Quit {title}"), Quit));
    let mut app = Menu::new(title.clone()).items(app_items);
    crate::app_menu::join(&mut app, shell);
    let mut bar = vec![app];
    let mut view_items = Vec::new();
    let mut edit_items = Vec::new();
    let mut developer_items = Vec::new();
    // Window and Help go last, after View, as macOS orders them.
    let mut last = Vec::new();
    for menu in shell
        .iter()
        .filter(|menu| crate::app_menu::stands_alone(menu))
    {
        let items = shell_items(menu);
        #[cfg(feature = "mcp-servers")]
        let items = {
            let mut items = items;
            if menu.title == "File"
                && moonframe_providers::profile().unwrap_or(&crate::identity().name) == "simple"
            {
                items.push(MenuItem::separator());
                items.push(MenuItem::action(
                    "Install Configuration Set…",
                    InstallConfigurationSet,
                ));
                items.push(MenuItem::action(
                    "Install Configuration from Copied URL…",
                    InstallConfigurationUrl,
                ));
            }
            items
        };
        if menu.title == "View" {
            view_items.extend(items);
            view_items.push(MenuItem::separator());
        } else if menu.title == DEVELOPER {
            developer_items.extend(items);
        } else if menu.title == crate::edit_menu::TITLE {
            edit_items.extend(items);
        } else if matches!(menu.title.as_str(), "Window" | "Help") {
            last.push(Menu::new(menu.title.clone()).items(items));
        } else {
            bar.push(Menu::new(menu.title.clone()).items(items));
        }
    }
    crate::edit_menu::place(&mut bar, edit_items);
    let shown = APPEARANCE.get();
    let appearances = [
        ("System", Appearance::System),
        ("Light", Appearance::Light),
        ("Dark", Appearance::Dark),
    ]
    .map(|(label, appearance)| {
        MenuItem::action(label, SetAppearance { appearance }).checked(appearance == shown)
    });
    view_items.extend([
        MenuItem::submenu(Menu::new("Appearance").items(appearances)),
        MenuItem::action("Themes…", ShowThemes),
        MenuItem::action("Toggle Dark Mode", ToggleTheme),
    ]);
    bar.push(Menu::new("View").items(view_items));
    let tools = developer_tools();
    if !developer_items.is_empty() && !tools.is_empty() {
        developer_items.push(MenuItem::separator());
    }
    developer_items.extend(tools);
    if !developer_items.is_empty() {
        bar.push(Menu::new(DEVELOPER).items(developer_items));
    }
    bar.extend(last);
    bar
}

/// What the menu calls Moonframe's own Settings: by what they are for in an
/// app whose shell has a Settings item of its own.
#[cfg(feature = "connections")]
fn settings_label(shell: &[AppMenu]) -> &'static str {
    let own = shell
        .iter()
        .flat_map(|menu| &menu.items)
        .any(|entry| matches!(entry, MenuEntry::Item(item) if item.label.starts_with("Settings")));
    if own {
        "Connections…"
    } else {
        "Settings…"
    }
}

/// A shell menu's items, each sending its id when chosen: one row for each
/// entry that is listed.
pub(crate) fn shell_items(menu: &AppMenu) -> Vec<MenuItem> {
    menu.items
        .iter()
        .filter(|entry| entry.listed())
        .map(|entry| match entry {
            MenuEntry::Separator => MenuItem::separator(),
            MenuEntry::Item(item) => MenuItem::action(item.label.clone(), MenuSend {
                id: item.id(&menu.title),
            })
            .checked(item.checked),
        })
        .collect()
}

/// A shell menu as a menu of its own in a host's bar.
pub(crate) fn shell_menu(menu: &AppMenu) -> Menu {
    Menu::new(menu.title.clone()).items(shell_items(menu))
}

/// The Developer menu of a host's bar: the Developer Mode switch, which
/// Moonframe's own bar has in its app menu, and [`developer_tools`]. None
/// in a build without them.
pub(crate) fn developer_menu() -> Option<Menu> {
    let mut items = Vec::new();
    if cfg!(feature = "studio") {
        items.push(
            MenuItem::action("Developer Mode", ToggleDeveloperMode).checked(!crate::release()),
        );
    }
    let tools = developer_tools();
    if !tools.is_empty() {
        items.push(MenuItem::separator());
        items.extend(tools);
    }
    (!items.is_empty()).then(|| Menu::new(DEVELOPER).items(items))
}

/// The tools for changing the app as it runs, the same in every bar; none
/// outside Developer Mode.
fn developer_tools() -> Vec<MenuItem> {
    if crate::release() {
        return Vec::new();
    }
    let mut items = vec![
        MenuItem::action("Components…", BrowseComponents),
        MenuItem::action("Inspect Element", Inspect),
        MenuItem::action("Developer Tools", ToggleDevtools),
        MenuItem::separator(),
        MenuItem::action("Reload Modules", Reload),
        MenuItem::action("Undo Last Change", UndoChange),
        MenuItem::action("Redo Change", RedoChange),
        MenuItem::separator(),
        MenuItem::action("Slow Animations", ToggleSlowAnimations).checked(crate::motion::is_slow()),
    ];
    // The starter builds itself as a release; an app on the library bundles
    // with its own `bundle` command.
    if !crate::identity().hosted {
        items.extend([
            MenuItem::separator(),
            MenuItem::action("Build App Bundle", BuildApp),
        ]);
    }
    items
}

/// Binds each shell menu item's `shortcut`, once per key: GPUI keeps
/// bindings for the app's life, so each key sends [`MenuKey`] and the item
/// it runs is found when it is pressed. A key no item has any more after a
/// reload then runs nothing and goes on to whatever else takes it.
pub(crate) fn bind_menu_keys(shell: &[AppMenu], cx: &mut App) {
    thread_local! {
        static BOUND: std::cell::RefCell<std::collections::BTreeSet<String>> =
            const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    }
    let mut bindings = Vec::new();
    for menu in shell {
        for entry in &menu.items {
            let MenuEntry::Item(item) = entry else {
                continue;
            };
            let Some(chord) = &item.shortcut else {
                continue;
            };
            // A key that types text is no binding (it would take the key
            // from text fields): `menu_keystroke` offers it instead.
            if chord.types_text() {
                continue;
            }
            let keystroke = keystroke(chord);
            if BOUND.with_borrow_mut(|bound| bound.insert(keystroke.clone())) {
                // GPUI takes a key's name for the app's life; each is bound
                // once, so these few strings are all that is kept.
                let name: &'static str = Box::leak(keystroke.clone().into_boxed_str());
                // In a mod's window too, acting on it, but for the keys
                // that close it.
                let contexts: &[&str] = if CLOSES_MOD_WINDOW.contains(&name) {
                    &["MoonframeApp"]
                } else {
                    &["MoonframeApp", "ModWindow"]
                };
                bindings.extend(contexts.iter().map(|context| {
                    KeyBinding::new(
                        name,
                        MenuKey {
                            keystroke: keystroke.clone(),
                        },
                        Some(context),
                    )
                }));
            }
        }
    }
    cx.bind_keys(bindings);
}

/// GPUI's name for `chord`: `secondary` is ⌘ on macOS, Ctrl elsewhere.
pub(crate) fn keystroke(chord: &Chord) -> String {
    let mac = cfg!(target_os = "macos");
    let mut parts = Vec::new();
    if chord.ctrl || (chord.secondary && !mac) {
        parts.push("ctrl");
    }
    if chord.alt {
        parts.push("alt");
    }
    if chord.shift {
        parts.push("shift");
    }
    if chord.cmd || (chord.secondary && mac) {
        parts.push("cmd");
    }
    parts.push(&chord.key);
    parts.join("-")
}

#[cfg(test)]
mod tests {
    use {super::*, gpui_kit::Action, std::sync::atomic::Ordering};

    /// Every action item in `menus`, submenus included, as (name, action).
    fn actions(menus: &[Menu]) -> Vec<(String, &dyn Action)> {
        fn walk<'a>(items: &'a [MenuItem], out: &mut Vec<(String, &'a dyn Action)>) {
            for item in items {
                match item {
                    MenuItem::Action { name, action, .. } => {
                        out.push((name.to_string(), action.as_ref()));
                    },
                    MenuItem::Submenu(menu) => walk(&menu.items, out),
                    _ => {},
                }
            }
        }
        let mut out = Vec::new();
        for menu in menus {
            walk(&menu.items, &mut out);
        }
        out
    }

    fn browses(action: &dyn Action) -> bool {
        action.as_any().is::<BrowseComponents>()
    }

    /// The names of `bar`'s menus.
    fn titles(bar: &[Menu]) -> Vec<&str> {
        bar.iter().map(|menu| menu.name.as_ref()).collect()
    }

    /// One test, as Developer Mode is the whole process's.
    #[test]
    fn the_tools_are_in_a_developer_menu_in_developer_mode_only() {
        let shell = |title: &str| AppMenu {
            title: title.to_owned(),
            items: vec![MenuEntry::Separator],
        };
        let was = crate::RELEASE.load(Ordering::Relaxed);

        crate::RELEASE.store(false, Ordering::Relaxed);
        let bar = menus(&[shell("Window")]);
        let everything = actions(&bar);
        assert!(
            everything
                .iter()
                .all(|(_, action)| !action.as_any().is::<ShowComponent>()),
            "no menu item opens one component"
        );
        let browsing = everything.iter().filter(|(_, action)| browses(*action));
        assert_eq!(browsing.count(), usize::from(cfg!(feature = "studio")));
        if cfg!(feature = "studio") {
            assert!(titles(&bar).ends_with(&["View", DEVELOPER, "Window"]));
            let developer = actions(&bar[bar.len() - 2..bar.len() - 1]);
            assert!(developer.iter().any(|(_, action)| browses(*action)));
            // A shell's own Developer menu merges into it.
            let merged = menus(&[shell(DEVELOPER)]);
            let count = titles(&merged)
                .iter()
                .filter(|title| **title == DEVELOPER)
                .count();
            assert_eq!(count, 1);
        }

        crate::RELEASE.store(true, Ordering::Relaxed);
        let bar = menus(&[]);
        assert!(!titles(&bar).contains(&DEVELOPER));
        assert!(actions(&bar).iter().all(|(_, action)| !browses(*action)));
        // The shell's own stays.
        assert!(titles(&menus(&[shell(DEVELOPER)])).contains(&DEVELOPER));

        crate::RELEASE.store(was, Ordering::Relaxed);
    }

    #[test]
    fn plugins_is_in_the_app_menu_of_every_app_but_a_sealed_one() {
        let bar = menus(&[]);
        let offered = actions(&bar[..1])
            .iter()
            .filter(|(_, action)| action.as_any().is::<ShowPlugins>())
            .count();
        assert_eq!(offered, usize::from(!cfg!(feature = "sealed")));
    }
}
