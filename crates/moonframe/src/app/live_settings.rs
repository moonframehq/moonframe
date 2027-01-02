//! Following `settings.toml` as it changes, in a bundle too: the app's
//! folders may not be watched there, but this is the user's own file. Only
//! reads, so what the app saves itself comes back as no change.

use {
    crate::{
        actions::show_appearance,
        app::{MoonframeApp, SETTLE, name_of},
        overlay::Measure,
        paths::Folders,
        settings, themes,
    },
    futures::StreamExt as _,
    gpui_kit::{AppContext as _, Context},
    moonframe_core::Appearance,
    notify::{RecommendedWatcher, RecursiveMode, Watcher},
};

/// Import writes may replace a symlink target outside the watched folders.
#[cfg(feature = "mcp-servers")]
pub(in crate::app) struct Imported;

#[cfg(feature = "mcp-servers")]
impl gpui_kit::Global for Imported {}

/// Watches the folders holding the settings: an editor's save may replace
/// the file, which a watch on the file itself would lose.
pub(super) fn watching(
    folders: &Folders,
    cx: &mut Context<MoonframeApp>,
) -> Option<RecommendedWatcher> {
    // The watcher reports from a thread of its own, which the deterministic
    // scheduler of `e2e` refuses.
    if cfg!(test) {
        return None;
    }
    let (sender, mut changes) = futures::channel::mpsc::unbounded();
    #[cfg(feature = "mcp-servers")]
    let imports = {
        let wake = sender.clone();
        cx.observe_global::<Imported>(move |_, _| {
            let _ = wake.unbounded_send(());
        })
    };
    #[cfg(feature = "mcp-servers")]
    cx.on_release(move |_, _| drop(imports)).detach();
    let watcher = watch(folders, sender)
        .inspect_err(|error| tracing::warn!("not following settings.toml: {error}"))
        .ok();
    // Read once even when watching is unavailable. Serialize the reads so
    // a save during startup always wins over the initial value.
    let folders = folders.clone();
    cx.spawn(async move |this, cx| {
        let mut initial = true;
        loop {
            let source = folders.clone();
            let (config, saved) = cx
                .background_spawn(async move {
                    (
                        settings::config::read(&source),
                        (!initial).then(|| read_settings(&source.settings())),
                    )
                })
                .await;
            let updated = this.update(cx, |app, cx| {
                if let Some(config) = config
                    && app.workspace.set_host("config", config) > 0
                {
                    cx.notify();
                }
                if let Some(saved) = saved {
                    app.reload_settings(&saved, cx);
                }
            });
            if updated.is_err() || changes.next().await.is_none() {
                break;
            }
            initial = false;
            cx.background_executor().timer(SETTLE).await;
            while changes.try_recv().is_ok() {}
        }
    })
    .detach();
    watcher
}

fn watch(
    folders: &Folders,
    sender: futures::channel::mpsc::UnboundedSender<()>,
) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let touched = event.is_ok_and(|event| {
            !event.kind.is_access()
                && event
                    .paths
                    .iter()
                    .any(|path| path.file_name().is_some_and(|name| name == "settings.toml"))
        });
        if touched {
            let _ = sender.unbounded_send(());
        }
    })?;
    for path in folders.settings() {
        if let Some(folder) = path.parent().filter(|folder| folder.is_dir()) {
            watcher.watch(folder, RecursiveMode::NonRecursive)?;
        }
    }
    Ok(watcher)
}

/// Overlay the profile on its defaults off the UI thread.
fn read_settings(paths: &[std::path::PathBuf]) -> toml::Table {
    let mut result = toml::Table::new();
    for path in paths.iter().rev() {
        match settings::read_table(path) {
            Ok(table) => result.extend(table),
            Err(error) => tracing::warn!("cannot reload settings: {error}"),
        }
    }
    result
}

impl MoonframeApp {
    /// Takes up what `settings.toml` says now. A key removed from it keeps
    /// its value until the next launch; a value that is no good is reported
    /// and changes nothing.
    fn reload_settings(&mut self, saved: &toml::Table, cx: &mut Context<Self>) {
        let text = |key: &str| saved.get(key).and_then(toml::Value::as_str);
        if let Some(style) = text(settings::INSPECT_MEASURE).and_then(Measure::named) {
            self.inspector.measuring.style = style;
        }
        self.set_inspect_shortcut(text(settings::INSPECT_SHORTCUT), cx);
        let scale = saved.get(settings::ZOOM).and_then(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|n| n as f64))
        });
        self.reload_zoom(scale.map(|value| value as f32), cx);
        let mut changed =
            self.reload_theme(settings::LIGHT_THEME, text(settings::LIGHT_THEME), false);
        changed |= self.reload_theme(settings::DARK_THEME, text(settings::DARK_THEME), true);
        if let Some(name) = text(settings::APPEARANCE) {
            match Appearance::named(name) {
                Some(appearance) if appearance != self.look.appearance => {
                    self.look.appearance = appearance;
                    show_appearance(appearance);
                    crate::host_menus::install_for(&self.workspace, cx);
                    changed = true;
                },
                Some(_) => {},
                None => tracing::warn!("no appearance called {name:?}"),
            }
        }
        if changed {
            self.look.preview = None;
            self.apply_theme(cx);
        }
        cx.notify();
    }

    /// Takes up the theme saved at `key`, for dark or light windows: whether
    /// it is another one. Omarchy's theme follows the desktop on its own.
    fn reload_theme(&mut self, key: &str, saved: Option<&str>, dark: bool) -> bool {
        let Some(name) = saved else {
            return false;
        };
        let current = if dark {
            self.look.dark_scheme
        } else {
            self.look.light_scheme
        };
        if name == themes::omarchy::NAME || name == name_of(current) {
            return false;
        }
        match themes::fits(name, dark) {
            Ok(scheme) => {
                let slot = usize::from(dark);
                self.look.pending_omarchy[slot] = false;
                if dark {
                    self.look.dark_scheme = scheme;
                } else {
                    self.look.light_scheme = scheme;
                }
                true
            },
            Err(problem) => {
                tracing::warn!("{key}: {problem}");
                false
            },
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{app::live_settings::read_settings, settings},
        std::{fs, os::unix::fs::symlink},
    };

    #[test]
    fn live_settings_read_the_replaced_target_of_a_profile_link() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        let profile = dir.path().join("profile");
        fs::create_dir(&profile).unwrap();
        let link = profile.join("settings.toml");
        let base = dir.path().join("settings.toml");
        fs::write(&base, "zoom=1.2\nappearance='light'").unwrap();
        fs::write(&shared, "appearance='system'").unwrap();
        symlink(&shared, &link).unwrap();
        let paths = [link, base];
        assert_eq!(read_settings(&paths)["appearance"].as_str(), Some("system"));
        settings::save(&paths[0], &[(settings::APPEARANCE, "dark")]).unwrap();
        let saved = read_settings(&paths);
        assert_eq!(saved["appearance"].as_str(), Some("dark"));
        assert_eq!(saved["zoom"].as_float(), Some(1.2));
    }
}
