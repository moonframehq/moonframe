//! Apply an explicitly isolated mod edit to the base and all its instances.
use {
    crate::{
        Data, InstanceOf, Node, SHELL, ShellReload, ViewCause, Workspace,
        module::Module,
        workspace::{PROVIDER, Slot},
    },
    std::{path::Path, sync::atomic::Ordering},
};

impl Workspace {
    /// The base slot followed by actual mod bindings. A component with
    /// the same name and a similarly prefixed key is unrelated.
    fn module_owners(&self, name: &str) -> Vec<String> {
        let base = self.mods.get_key_value(name).map(|(key, _)| key);
        let mounts = self.instances.iter().filter_map(|(key, mount)| {
            matches!(&mount.of, InstanceOf::Mod(target) if target == name).then_some(key)
        });
        base.into_iter().chain(mounts).cloned().collect()
    }

    pub(in crate::workspace) fn install_module(
        &mut self,
        name: &str,
        path: &Path,
        source: &str,
        revision: usize,
    ) -> (ShellReload, Vec<String>) {
        let Some(staged) = self.stage_module(name, path, source) else {
            return (ShellReload::Full, Vec::new());
        };
        // The worker can publish while Luau evaluates the candidate views.
        if self.shell_generation.load(Ordering::Relaxed) != revision {
            return (ShellReload::Superseded, Vec::new());
        }
        if staged.is_empty() {
            return (ShellReload::Unchanged, Vec::new());
        }
        let mut installed = Vec::new();
        for (key, mut next) in staged {
            // Slot membership cannot change until settle. A rejected first
            // view keeps the live VM and drops all of the candidate's sends.
            self.views_run += usize::from(next.module.is_some());
            if let Some(slot) = self.slot_mut(&key) {
                if let Some(error) = next.load_error.take().or(next.view_error.take()) {
                    slot.load_error = Some(error);
                } else {
                    slot.stop_desktop_preview();
                    next.saved = slot.saved.take();
                    *slot = next;
                    installed.push(key);
                }
            }
        }
        self.settle();
        (ShellReload::Applied, installed)
    }

    /// All eligibility checks finish before any live owner changes. The
    /// candidate's checked first view and VM are installed together, so
    /// neither init nor the view runs a second time after validation.
    fn stage_module(&self, name: &str, path: &Path, source: &str) -> Option<Vec<(String, Slot)>> {
        if !self.mods.contains_key(name) || !self.mod_windows.is_empty() {
            return None;
        }
        let mut staged = Vec::new();
        for key in self.module_owners(name) {
            let slot = self.slot(&key)?;
            let live = slot.module.as_ref()?;
            if slot.source()? != path || slot.rollback.is_some() {
                return None;
            }
            // A partial failure can leave a peer running these bytes. Do
            // not repeat that peer's initialization effects on a retry.
            if slot.error().is_none() && live.capture_source.as_deref() == Some(source) {
                continue;
            }
            if let Some(mount) = self.instances.get(&key) {
                // A retained lazy child may have a perfectly valid cached
                // draw. Require a current direct binding in an awake view.
                let parent = &mount.owner;
                if parent != SHELL && !self.mods.contains_key(parent) {
                    return None;
                }
                let mut awake = false;
                self.slot(parent)?.view()?.instances(&mut |instance| {
                    awake |= instance.of == mount.of && instance.key(parent) == key;
                });
                if !awake {
                    return None;
                }
            }
            let next = self.stage_leaf(&key, slot, source)?;
            staged.push((key, next));
        }
        Some(staged)
    }

    /// Settling a new child can synchronously load a file. Keep this path
    /// to leaf views, stable metadata and provider-only initial messages.
    fn stage_leaf(&self, key: &str, slot: &Slot, source: &str) -> Option<Slot> {
        if !leaf(slot.view()?) || slot.history.is_some() || slot.dirty.is_some() {
            return None;
        }
        let previous = slot.state()?.ok()?;
        let props = (slot.props != Data::Nil).then_some(&slot.props);
        let library = match &slot.source {
            Some(path) => self.library.at(path),
            None => self.library.clone(),
        };
        let module = match Module::load(key, source, Some(&previous), false, props, &library) {
            Ok(module) => module,
            Err(error) => {
                return Some(Slot {
                    load_error: Some(error),
                    ..Slot::default()
                });
            },
        };
        if Some(module.meta()) != slot.meta()
            || !module.subscriptions().is_empty()
            || module
                .pending()
                .iter()
                .any(|send| !send.to.starts_with(PROVIDER))
        {
            return None;
        }
        let mut next = Slot {
            personal: slot.personal.clone(),
            module: Some(module),
            source: slot.source.clone(),
            props: slot.props.clone(),
            lists: slot.lists.clone(),
            loads: slot.loads + 1,
            draws: slot.draws,
            action_key: slot.action_key.clone(),
            strict: self.strict,
            fresh: true,
            dirty: Some(ViewCause::Load),
            ..Slot::default()
        };
        let (app, versions) = self.seen_by(key);
        next.render(
            key,
            &app,
            versions,
            &self.stylesheet,
            self.style_generation,
            None,
        );
        if next.view().is_some_and(|view| !leaf(view)) {
            return None;
        }
        Some(next)
    }
}

fn leaf(tree: &Node) -> bool {
    let mut found = false;
    tree.instances(&mut |_| found = true);
    tree.asleep(&mut |_| found = true);
    !found
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
