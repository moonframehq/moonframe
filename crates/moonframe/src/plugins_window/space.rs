//! What each plugin is made of and how big it is, and what an installed one
//! keeps for the user. Measured on a background thread: for the installed,
//! after the list shows.

use {
    super::*,
    crate::{browser, paths},
    moonframe_packages::space::{in_words, used},
    plugins::{Kind, Made},
    std::{collections::BTreeMap, fs, path::Path},
};

/// What one plugin takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Space {
    /// The folder it runs from.
    made: Made,
    /// What its providers and pages keep, elsewhere, in bytes on the disk.
    data: u64,
}

/// What each plugin takes, by its id, as last measured.
#[derive(Default)]
pub(super) struct Spaces {
    by_id: BTreeMap<String, Space>,
    /// What the plugins shipped with the app are made of, by their ids.
    pub(super) shipped: BTreeMap<String, Made>,
    /// How many times they were measured: only the last shows.
    asked: usize,
}

impl Space {
    fn of(plugin: &Plugin, profile: Option<&str>) -> Self {
        let kept = provider_files(&plugin.folder, &paths::provider_data(profile));
        let pages = (plugin.mods.iter()).flat_map(|name| browser::storage_of(profile, name));
        Self {
            made: Made::of(&plugin.folder),
            data: kept.into_iter().chain(pages).map(|path| used(&path)).sum(),
        }
    }

    fn words(&self) -> String {
        let made = self.made.words();
        if self.data == 0 {
            return made;
        }
        format!("{made} · {} of data", in_words(self.data))
    }
}

/// What the `bundled` plugins are made of; not for the main thread.
pub(super) fn shipped(bundled: &[Listing]) -> BTreeMap<String, Made> {
    (bundled.iter())
        .filter_map(|listing| Some((listing.id(), listing.made()?)))
        .collect()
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
                    this.notify_visible(cx);
                }
            });
        })
        .detach();
    }

    /// What `plugin` is made of and takes, once that is known.
    pub(super) fn space(&self, plugin: &Plugin) -> Option<String> {
        self.spaces.by_id.get(&plugin.id).map(|space| space.words())
    }

    /// The line in its row that says what it is made of. It has its height
    /// before that is known, so no row moves then.
    pub(super) fn space_line(
        &self,
        index: usize,
        plugin: &Plugin,
        cx: &Context<Self>,
    ) -> AnyElement {
        match self.spaces.by_id.get(&plugin.id) {
            Some(space) => kinds(&space.made, cx)
                .debug_selector(move || format!("plugin-space-{index}"))
                .into_any_element(),
            None => small(cx).child("\u{a0}").into_any_element(),
        }
    }

    /// The same line for one to install, if it ships with the app: of another
    /// only its repository knows.
    pub(super) fn made_line(
        &self,
        index: usize,
        listing: &Listing,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let line = kinds(self.spaces.shipped.get(&listing.id())?, cx)
            .debug_selector(move || format!("plugin-made-{index}"));
        Some(line.into_any_element())
    }

    /// How big an installed one is, if known, and under that what it keeps.
    pub(super) fn installed_size(&self, plugin: &Plugin, cx: &Context<Self>) -> Option<Div> {
        let space = self.spaces.by_id.get(&plugin.id)?;
        let data = (space.data > 0).then(|| format!("+ {} of data", in_words(space.data)));
        Some(size(space.made.size(), cx).children(data.map(|data| small(cx).child(data))))
    }

    /// How big one to install is, if it ships with the app.
    pub(super) fn listed_size(
        &self,
        index: usize,
        listing: &Listing,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let made = self.spaces.shipped.get(&listing.id())?;
        Some(size(made.size(), cx).debug_selector(move || format!("plugin-size-{index}")))
    }

    /// How many the installed `shown` are, and how big together.
    pub(super) fn installed_total<'a>(&self, shown: impl Iterator<Item = &'a Plugin>) -> String {
        total(shown.map(|plugin| self.spaces.by_id.get(&plugin.id)?.made.size()))
    }

    /// The same of those to install.
    pub(super) fn listed_total<'a>(&self, shown: impl Iterator<Item = &'a Listing>) -> String {
        total(shown.map(|listing| self.spaces.shipped.get(&listing.id())?.size()))
    }
}

/// `13 plugins, 252 KB in all`: only their number while one's size is not
/// known, as the sum of the others would be too small.
fn total(sizes: impl Iterator<Item = Option<u64>>) -> String {
    let sizes: Vec<_> = sizes.collect();
    let sum: Option<u64> = sizes.iter().copied().sum();
    match (sizes.len(), sum.map(in_words)) {
        (1, Some(sum)) => format!("1 plugin, {sum}"),
        (1, None) => "1 plugin".to_owned(),
        (many, Some(sum)) => format!("{many} plugins, {sum} in all"),
        (many, None) => format!("{many} plugins"),
    }
}

fn small(cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground)
}

fn size(bytes: Option<u64>, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .whitespace_nowrap()
        .children(bytes.map(in_words))
}

/// What `made` is made of, each with a dot in its color.
fn kinds(made: &Made, cx: &App) -> Div {
    small(cx)
        .flex()
        .flex_wrap()
        .gap_x(px(10.))
        .children(made.kinds().map(|kind| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(div().flex_none().size(px(8.)).rounded_full().bg(ink(kind)))
                .child(kind.words())
        }))
}

/// Told apart on a light and on a dark window.
fn ink(kind: Kind) -> Rgba {
    rgb(match kind {
        Kind::Luau => 0x003b_82f6,
        Kind::Wasm => 0x008b_5cf6,
        Kind::Native => 0x00ea_7a3c,
        Kind::Program => 0x008a_8a92,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Made, Space, provider_files, total};

    #[test]
    fn a_plugin_says_what_it_takes_and_its_data_apart() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.luau"), "a".repeat(24_000)).unwrap();
        let mut space = Space {
            made: Made::of(dir.path()),
            data: 0,
        };
        assert_eq!(space.words(), "Luau · 24 KB");
        space.data = 1_200_000;
        assert_eq!(space.words(), "Luau · 24 KB · 1.2 MB of data");
    }

    #[test]
    fn a_heading_sums_only_sizes_it_knows() {
        let said = |sizes: &[Option<u64>]| total(sizes.iter().copied());
        assert_eq!(said(&[Some(7000)]), "1 plugin, 7 KB");
        assert_eq!(said(&[Some(7000), Some(4000)]), "2 plugins, 11 KB in all");
        assert_eq!(said(&[Some(7000), None]), "2 plugins");
        assert_eq!(said(&[None]), "1 plugin");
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
