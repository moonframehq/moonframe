//! How much disk space each installed plugin takes: its own files, and what
//! it keeps for the user. Measured on a background thread, after the list
//! shows.

use {
    super::*,
    crate::{browser, paths},
    moonframe_packages::space::{in_words, used},
    std::{collections::BTreeMap, fs, path::Path},
};

/// What one plugin takes, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Space {
    /// The folder it runs from.
    files: u64,
    /// What its providers and pages keep, elsewhere.
    data: u64,
}

/// What each plugin takes, by its id, as last measured.
#[derive(Default)]
pub(super) struct Spaces {
    by_id: BTreeMap<String, Space>,
    /// How many times they were measured: only the last shows.
    asked: usize,
}

impl Space {
    fn of(plugin: &Plugin, profile: Option<&str>) -> Self {
        let kept = provider_files(&plugin.folder, &paths::provider_data(profile));
        let pages = (plugin.mods.iter()).flat_map(|name| browser::storage_of(profile, name));
        Self {
            files: used(&plugin.folder),
            data: kept.into_iter().chain(pages).map(|path| used(&path)).sum(),
        }
    }

    fn words(self) -> String {
        let total = in_words(self.files + self.data);
        if self.data == 0 {
            return format!("{total} on disk");
        }
        format!("{total} on disk, {} of it data", in_words(self.data))
    }
}

/// The files the providers in the plugin at `folder` keep: in `data`, or
/// where one built into the app has its own.
fn provider_files(folder: &Path, data: &Path) -> Vec<PathBuf> {
    let Ok(providers) = fs::read_dir(folder.join("providers")) else {
        return Vec::new();
    };
    (providers.flatten())
        .flat_map(|provider| {
            let name = provider.file_name().to_string_lossy().into_owned();
            let mut files = moonframe_providers::kept_files(data, &name, &provider.path());
            files.extend(crate::natives::kept_files(&name));
            files
        })
        .collect()
}

impl PluginsWindow {
    /// Measures what is installed; what was measured before shows meanwhile.
    pub(super) fn measure(&mut self, cx: &mut Context<Self>) {
        self.spaces.asked += 1;
        let asked = self.spaces.asked;
        let plugins = self.installed.clone();
        let profile = self.folders.profile.clone();
        let measured = cx.background_executor().spawn(async move {
            (plugins.iter())
                .map(|plugin| (plugin.id.clone(), Space::of(plugin, profile.as_deref())))
                .collect::<BTreeMap<_, _>>()
        });
        cx.spawn(async move |this, cx| {
            let measured = measured.await;
            let _ = this.update(cx, |this, cx| {
                if this.spaces.asked == asked && this.spaces.by_id != measured {
                    this.spaces.by_id = measured;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// How much `plugin` takes, once that is known.
    pub(super) fn space(&self, plugin: &Plugin) -> Option<String> {
        self.spaces.by_id.get(&plugin.id).map(|space| space.words())
    }

    /// The line in its row that says so. It has its height before it is
    /// known, so no row moves then.
    pub(super) fn space_line(
        &self,
        index: usize,
        plugin: &Plugin,
        cx: &Context<Self>,
    ) -> AnyElement {
        let line = div().text_xs().text_color(cx.theme().muted_foreground);
        match self.space(plugin) {
            Some(words) => line
                .debug_selector(move || format!("plugin-space-{index}"))
                .child(words),
            None => line.child("\u{a0}"),
        }
        .into_any_element()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Space, provider_files};

    #[test]
    fn a_plugin_says_what_it_takes_and_what_of_that_is_data() {
        let mut space = Space {
            files: 24_000,
            data: 0,
        };
        assert_eq!(space.words(), "24 KB on disk");
        space.data = 1_200_000;
        assert_eq!(space.words(), "1.2 MB on disk, 1.2 MB of it data");
    }

    #[test]
    fn each_provider_of_a_plugin_has_files_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("provider-data");
        assert!(provider_files(dir.path(), &data).is_empty());
        std::fs::create_dir_all(dir.path().join("providers/weather")).unwrap();
        let files = provider_files(dir.path(), &data);
        assert!(files.iter().all(|file| file.starts_with(&data)));
    }
}
