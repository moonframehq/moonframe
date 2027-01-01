//! Window state for the main window and mods opened in their own windows.

use {
    super::*,
    crate::{APP, PaneWindow},
};

/// Mounted copies that may be in windows of their own at once.
const MAX_WINDOW_PANES: usize = 12;

impl Workspace {
    /// The menus the shell adds to the menu bar.
    pub fn menus(&self) -> &[crate::AppMenu] {
        self.shell.module.as_ref().map_or(&[], Module::menus)
    }

    /// Whether a shell menu item's check mark changed since the last call,
    /// so the bar is built again.
    pub fn take_menus_changed(&mut self) -> bool {
        self.shell
            .module
            .as_mut()
            .is_some_and(Module::take_menus_changed)
    }

    /// What the About panel shows, as the shell says.
    pub fn about(&self) -> crate::About {
        self.shell
            .module
            .as_ref()
            .and_then(Module::about)
            .cloned()
            .unwrap_or_default()
    }

    /// What the shell asks of the window; the system title bar when it
    /// says nothing or fails to load.
    pub fn chrome(&self) -> Chrome {
        self.shell
            .module
            .as_ref()
            .and_then(Module::window)
            .unwrap_or_default()
    }

    /// Shares the main window's state with the views as `app.window`, and
    /// lets what they mount for it (a narrow layout's drawer) start in step.
    /// Each change is told to the modules that subscribe to `app/window`
    /// (but those drawn in a mod's own window, which hear that window's),
    /// so one can act as the window comes to the front, not only draw it.
    pub fn set_window(&mut self, window: WindowState) {
        if self.window != window {
            self.window = window;
            let deliveries: VecDeque<_> = self
                .deliveries(&format!("{APP_TOPIC}window"), &window.data())
                .into_iter()
                .filter(|(_, key, _)| self.window_owner(key).is_none())
                .collect();
            self.process(deliveries);
            self.settle();
        }
    }

    /// Keeps the copy `instance` of a mod for a window of its own, which
    /// `from` asked for, from this update on: one a view stops drawing in it
    /// goes on in the window as it was. Err says why there is none.
    pub(super) fn keep_window_pane(
        &mut self,
        from: &str,
        instance: &Instance,
    ) -> Result<(), Error> {
        let InstanceOf::Mod(name) = &instance.of else {
            return Ok(());
        };
        if self.roots.mod_candidates(name).is_empty() {
            return Err(Error::new(format!("`{APP}window`: no mod named `{name}`")));
        }
        let key = instance.key(from);
        if self.window_panes.len() >= MAX_WINDOW_PANES && !self.window_panes.contains_key(&key) {
            return Err(Error::new(format!(
                "`{APP}window`: {MAX_WINDOW_PANES} such windows are open already"
            )));
        }
        self.window_panes
            .insert(key, (from.to_owned(), instance.clone()));
        Ok(())
    }

    /// Keeps the shell's copy `instance` of a mod for a window the host opens
    /// for it by itself (an installed launcher's), and loads it; the window's
    /// name. Err says why there is none.
    pub fn keep_shell_window(&mut self, instance: &Instance) -> Result<String, Error> {
        self.keep_window_pane(SHELL, instance)?;
        let name = instance.key(SHELL);
        self.prepare_mod_window(&name);
        self.settle();
        Ok(name)
    }

    /// The copies of mods in windows of their own (`app:window` with `id`),
    /// by the names of those windows.
    pub fn window_panes(&self) -> impl Iterator<Item = &str> {
        self.window_panes.keys().map(String::as_str)
    }

    /// A host opens no window for `pane`, which `from` asked for: it hears so
    /// as from the workspace itself, or has `why` as its problem when it did
    /// not ask to hear it close. It hears before the copy is let go, so a
    /// view that draws it again goes on with it.
    pub fn refuse_window_pane(&mut self, from: &str, pane: &PaneWindow, why: Error) {
        match pane.refused(&why) {
            Some(msg) => self.send(from, from, msg),
            None => self.refuse(from, why),
        }
        self.set_mod_window(&pane.instance.key(from), None);
    }

    /// Load a deferred mod before the host reads its title and window
    /// settings, even when the open request carries no message.
    pub fn prepare_mod_window(&mut self, name: &str) -> Option<&Slot> {
        if self.activate(name) {
            self.settle();
        }
        self.slot(name)
    }

    /// Shares a mod's own window state with its view and the instances it
    /// draws, and tells those that subscribe to `app/window`. `None` closes
    /// that context, returning them to the main window's state, which they
    /// are told (its instances as they are drawn again there). Like its
    /// state, a mod's view is shared wherever it is mounted.
    pub fn set_mod_window(&mut self, name: &str, window: Option<WindowState>) {
        // Its window is gone, or never opened: only a view keeps the copy.
        let let_go = window.is_none() && self.window_panes.remove(name).is_some();
        if name == SHELL || (self.mod_windows.get(name).copied() == window && !let_go) {
            return;
        }
        let value = match window {
            Some(window) => {
                self.prepare_mod_window(name);
                self.mod_windows.insert(name.to_owned(), window);
                window.data()
            },
            None => {
                self.mod_windows.remove(name);
                self.window.data()
            },
        };
        // Those drawing in it now; instances that come to it or leave it
        // hear as they are drawn again (`rehomed`).
        let deliveries: VecDeque<_> = self
            .deliveries(&format!("{APP_TOPIC}window"), &value)
            .into_iter()
            .filter(|(_, key, _)| {
                key == name
                    || self.instances.get(key).is_some_and(|mounted| {
                        window.is_some() && mounted.home.as_deref() == Some(name)
                    })
            })
            .collect();
        self.process(deliveries);
        self.settle();
    }

    /// The mod whose own window the module `key` draws in: itself, or for
    /// an instance the one its view last drew in (that of the module that
    /// draws it), as views take `app.window`; `None` in the main window.
    pub(crate) fn window_owner<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        if self.mod_windows.contains_key(key) {
            return Some(key);
        }
        self.instances.get(key)?.home.as_deref()
    }

    /// `app/window` for each instance whose window changed as it was drawn
    /// (now drawn by a module in another window), with that window's state.
    pub(super) fn rehomed(&mut self) -> Vec<(String, String, Data)> {
        let moved: BTreeSet<String> = self
            .instances
            .iter_mut()
            .filter_map(|(key, mounted)| std::mem::take(&mut mounted.rehomed).then(|| key.clone()))
            .collect();
        if moved.is_empty() {
            return Vec::new();
        }
        let main = self.window.data();
        let homes: BTreeMap<String, Data> = moved
            .iter()
            .map(|key| {
                let state = self
                    .window_owner(key)
                    .and_then(|home| self.mod_windows.get(home))
                    .map_or_else(|| main.clone(), WindowState::data);
                (key.clone(), state)
            })
            .collect();
        let name = format!("{APP_TOPIC}window");
        self.deliveries(&name, &Data::Nil)
            .into_iter()
            .filter_map(|(topic, key, _)| {
                let value = homes.get(&key)?;
                Some((topic, key.clone(), messages::topic_message(&name, value)))
            })
            .collect()
    }
}
