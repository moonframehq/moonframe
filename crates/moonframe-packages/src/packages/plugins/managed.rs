//! An app's plugins as its agents manage them: the installed ones and those
//! it ships, to turn on and off by name. Nothing here fetches one: what
//! code comes from elsewhere stays the user's to pick.

use {
    super::{
        super::{
            Contents, DIR, List, consent, printable, replaced, source::package_name, writers_over,
        },
        Ask, Listing, Meets, OwnIcon, Rival, alone, asks,
        bundled::{self, read_listing},
        install_with, installed_with,
        loaded::{self, Print, Stamp},
        rivals::beside,
        set_enabled, set_enabled_with,
    },
    moonframe_core::Miniature,
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
    },
};

/// A plugin that is installed, or that the app ships.
#[derive(Clone, Debug, Default)]
pub struct Managed {
    pub id: String,
    pub title: String,
    pub description: String,
    /// The icon it brings, and its view in miniature, as it ships them.
    pub icon: Option<OwnIcon>,
    pub miniature: Option<Miniature>,
    pub on: bool,
    /// The app ships this id. An installed copy can have local changes.
    pub bundled: bool,
    /// A folder of the user's, used in place.
    pub link: bool,
    /// The app requires it: it stays on.
    pub needed: bool,
    /// Where it is, unless the app needs it, it is not installed yet, or
    /// its files are the app's own: what may be edited.
    pub folder: Option<PathBuf>,
    /// Why it does not load, if it does not.
    pub problem: Option<String>,
    from: From,
}

/// What a plugin brings, by the names the app reports problems under.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    pub mods: Vec<String>,
    /// As `components/<name>`.
    pub components: Vec<String>,
    pub providers: Vec<String>,
}

#[derive(Clone, Debug)]
enum From {
    Installed(PathBuf),
    /// On where it ships, until the user turns it off: never copied.
    App(PathBuf),
    Shipped(Box<Listing>, PathBuf),
}

/// What the user was told as they agreed to turn one on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Agreed<'a> {
    /// What it asks to do ([`Managed::asks`]).
    pub asks: &'a [Ask],
    /// Those on that do the same job, and stay on ([`Managed::rivals`]).
    pub rivals: &'a [Rival],
    /// The app's plugins that start on, which may be among those.
    pub starts_on: &'a [PathBuf],
}

/// The plugins installed in `own` and those of the app's that start on, in
/// the folders `on`; then those in the `shipped` folders that are neither.
pub fn managed(own: &Path, shipped: &[PathBuf], on: &[PathBuf]) -> Result<Vec<Managed>, String> {
    let mut found: Vec<Managed> = installed_with(own, on)?
        .into_iter()
        .map(|plugin| {
            let words = read_listing(&plugin.folder);
            let (title, description, icon, miniature) = words
                .map(|words| (words.title, words.description, words.icon, words.miniature))
                // Its folder's name, which can be anything.
                .unwrap_or_else(|| (printable(&plugin.name), String::new(), None, None));
            Managed {
                title,
                description,
                icon,
                miniature,
                on: plugin.enabled,
                bundled: plugin.shipped_on,
                link: plugin.link,
                needed: plugin.needed,
                folder: (!plugin.needed && !plugin.shipped_on).then(|| plugin.folder.clone()),
                problem: plugin.problem,
                from: match plugin.shipped_on {
                    true => From::App(plugin.folder),
                    false => From::Installed(plugin.folder),
                },
                id: plugin.id,
            }
        })
        .collect();
    for listing in super::bundled(shipped) {
        let id = listing.id();
        let Some(folder) = listing.bundled.clone() else {
            continue;
        };
        if let Some(plugin) = found.iter_mut().find(|plugin| plugin.id == id) {
            plugin.bundled = !plugin.link;
            continue;
        }
        found.push(Managed {
            id,
            title: listing.title.clone(),
            description: listing.description.clone(),
            icon: listing.icon.clone(),
            miniature: listing.miniature.clone(),
            on: false,
            bundled: true,
            link: false,
            needed: false,
            folder: None,
            problem: listing.too_new(),
            from: From::Shipped(Box::new(listing), folder),
        });
    }
    Ok(found)
}

/// What the package `id` in `own` asks, as [`Managed::asks`] tells of a
/// plugin: a whole app is a package too, and none of [`managed`].
pub fn package_asks(own: &Path, shipped: &[PathBuf], id: &str) -> Result<Vec<Ask>, String> {
    let list = List::read(own)?;
    let (folder, bundled) = match list.package.get(id) {
        Some(entry) => (entry.folder(own, id), entry.bundled),
        None => {
            let folder = super::super::linked_requires::enabled_with_ids(&list, own)
                .into_iter()
                .find_map(|(extra_id, folder)| (extra_id == id).then_some(folder))
                .ok_or_else(|| format!("no package `{id}` is installed"))?;
            (folder, false)
        },
    };
    let name = package_name(id);
    let contents = match bundled {
        true => Contents::read_bundled(&folder, name)?,
        false => Contents::read(&folder, name)?,
    };
    Ok(asks(&contents, &writers_over(own, shipped)))
}

impl Default for From {
    fn default() -> Self {
        Self::Installed(PathBuf::new())
    }
}

impl Managed {
    pub fn installed(&self) -> bool {
        matches!(self.from, From::Installed(_))
    }

    /// Whether it is a part of the app, which starts it on.
    pub fn is_apps(&self) -> bool {
        matches!(self.from, From::App(_))
    }

    /// What its files hold now.
    fn contents(&self) -> Result<Contents, String> {
        let name = package_name(&self.id);
        match &self.from {
            From::Shipped(_, folder) | From::App(folder) => Contents::read_bundled(folder, name),
            From::Installed(folder) if self.id.starts_with("bundled/") => {
                Contents::read_bundled(folder, name)
            },
            From::Installed(folder) => Contents::read(folder, name),
        }
    }

    /// What it asks to do beyond Luau in the app's window, as its
    /// files say now.
    pub fn asks(&self, own: &Path, shipped: &[PathBuf]) -> Result<Vec<Ask>, String> {
        Ok(asks(&self.contents()?, &writers_over(own, shipped)))
    }

    /// The plugins on that do a job it does; `on` are the app's that start on.
    pub fn rivals(&self, own: &Path, on: &[PathBuf]) -> Result<Vec<Rival>, String> {
        let provides = self.contents()?.provides;
        Ok(beside(&installed_with(own, on)?, &self.id, &provides))
    }

    /// What it brings, as its files say now.
    pub fn parts(&self) -> Result<Parts, String> {
        self.contents().map(Parts::of)
    }

    /// A read-only preview for agents. Read the files once for both the parts
    /// and the host's permission titles, without disclosing command arguments
    /// or settings. The caller computes `writers_over` once for the whole list.
    pub fn preview(&self, writers: &[String]) -> Result<(Parts, BTreeSet<&'static str>), String> {
        let contents = self.contents()?;
        let permissions = asks(&contents, writers)
            .into_iter()
            .map(|ask| ask.title)
            .collect();
        Ok((Parts::of(contents), permissions))
    }

    /// Keeps the user's yes to `agreed`, all an installed one asks now:
    /// without it, what an edit added stays refused.
    pub fn allow(&self, own: &Path, shipped: &[PathBuf], agreed: &[Ask]) -> Result<(), String> {
        let From::Installed(folder) = &self.from else {
            return Ok(());
        };
        let mut contents = self.contents()?;
        contents.placed(folder);
        let writers = writers_over(own, shipped);
        if asks(&contents, &writers) != agreed {
            return Err("it changed while the user was asked".to_owned());
        }
        alone(own, || {
            replaced::keep(&contents, own, &writers)?;
            consent::choose(&contents, own, true, &mut |_, _, _| Ok(true))
        })
    }

    /// Where its files are now.
    fn files(&self) -> &Path {
        let (From::Shipped(_, folder) | From::App(folder) | From::Installed(folder)) = &self.from;
        folder
    }

    /// A digest of its files now.
    pub fn print(&self) -> Result<Print, String> {
        loaded::print(self.files())
    }

    /// The same, and when they were last touched.
    pub fn stamp(&self) -> Result<Stamp, String> {
        loaded::stamped(self.files())
    }

    /// What its files are once it is on: a copy, for one the app ships.
    pub fn expected(&self) -> Result<Print, String> {
        match &self.from {
            From::Shipped(_, folder) => bundled::copied(folder),
            From::App(folder) | From::Installed(folder) => loaded::print(folder),
        }
    }

    /// Where its files are once it is installed in `own`.
    pub fn place(&self, own: &Path) -> PathBuf {
        match &self.from {
            From::Shipped(..) => own.join(DIR).join(&self.id),
            From::App(folder) | From::Installed(folder) => folder.clone(),
        }
    }

    /// Turns it on, or off without what was `agreed`; one the app ships is
    /// installed first. One that does more than the user was told is refused.
    pub fn turn(
        &self,
        own: &Path,
        shipped: &[PathBuf],
        agreed: Option<&Agreed>,
    ) -> Result<(), String> {
        const CHANGED: &str = "it changed while the user was asked";
        if let Some(agreed) = agreed
            && self.rivals(own, agreed.starts_on)? != agreed.rivals
        {
            return Err(CHANGED.to_owned());
        }
        let on = agreed.is_some();
        match &self.from {
            From::Shipped(listing, _) if let Some(agreed) = agreed => {
                let meets = Meets {
                    on: agreed.starts_on,
                    ask: &|met| met == agreed.rivals,
                };
                install_with(own, shipped, listing, &|asks| asks == agreed.asks, &meets)
            },
            From::Shipped(..) => Ok(()),
            From::App(folder) => {
                if let Some(agreed) = agreed
                    && asks(&self.contents()?, &writers_over(own, shipped)) != agreed.asks
                {
                    return Err(CHANGED.to_owned());
                }
                set_enabled_with(own, std::slice::from_ref(folder), &self.id, on)
            },
            From::Installed(_) => {
                if let Some(agreed) = agreed {
                    self.allow(own, shipped, agreed.asks)?;
                }
                set_enabled(own, &self.id, on)
            },
        }
    }
}

impl Parts {
    fn of(contents: Contents) -> Self {
        Self {
            components: (contents.components())
                .map(|name| format!("components/{name}"))
                .collect(),
            providers: contents.providers().map(str::to_owned).collect(),
            mods: contents.mods,
        }
    }
}

/// The one of `plugins` that `asked` names, by its id, or by its title or
/// the last part of its id where no other has that. A missing bundled id
/// must never select a different plugin whose title happens to match.
pub fn pick<'a>(plugins: &'a [Managed], asked: &str) -> Result<&'a Managed, String> {
    if let Some(plugin) = plugins.iter().find(|plugin| plugin.id == asked) {
        return Ok(plugin);
    }
    let missing = || format!("no plugin `{asked}` is installed or comes with the app");
    if asked.starts_with("bundled/") {
        return Err(missing());
    }
    let mut found = plugins.iter().filter(|plugin| {
        plugin.title.eq_ignore_ascii_case(asked)
            || package_name(&plugin.id).eq_ignore_ascii_case(asked)
    });
    match (found.next(), found.next()) {
        (Some(plugin), None) => Ok(plugin),
        (Some(_), Some(_)) => Err(format!("more than one plugin is `{asked}`: pass its id")),
        (None, _) => Err(missing()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::fs};

    fn told(asks: &[Ask]) -> Agreed<'_> {
        Agreed {
            asks,
            ..Agreed::default()
        }
    }

    fn plugin(folder: &Path, provider: bool) {
        fs::create_dir_all(folder.join("mods/tally")).unwrap();
        let main = "return mod { region = 'right', view = function() return ui.text 'x' end }";
        fs::write(folder.join("mods/tally/main.luau"), main).unwrap();
        fs::write(
            folder.join("moonframe.toml"),
            "[plugin]\ntitle = \"Tally Up\"\ndescription = \"Counts\"\n",
        )
        .unwrap();
        if provider {
            let provider = folder.join("providers/tally");
            fs::create_dir_all(&provider).unwrap();
            fs::write(
                provider.join("provider.toml"),
                "kind = 'process'\ncommand = ['./run']\n",
            )
            .unwrap();
        }
    }

    #[test]
    fn a_shipped_plugin_is_installed_by_turning_it_on_and_then_only_switched() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, false);
        let shipped = [shipped];
        let read = || managed(&own, &shipped, &[]).unwrap();

        let before = read();
        let tally = pick(&before, "tally up").unwrap();
        assert_eq!((tally.on, &tally.folder), (false, &None));
        tally.turn(&own, &[], Some(&Agreed::default())).unwrap();

        let after = read();
        assert_eq!(after.len(), 1, "not listed twice");
        let tally = pick(&after, "tally").unwrap();
        assert!(tally.on);
        // Its copy is what may be edited, never the app's own.
        let folder = tally.folder.clone().unwrap();
        assert!(folder.starts_with(&own), "{}", folder.display());
        tally.turn(&own, &[], None).unwrap();
        let after = read();
        assert!(!after[0].on && after[0].folder.is_some());
        assert!(pick(&after, "nothing").is_err());
    }

    #[test]
    fn one_the_app_starts_on_is_switched_where_it_ships_and_never_copied() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), [dir.path().join("tally")]);
        plugin(&shipped[0], true);
        let read = || managed(&own, &shipped, &shipped).unwrap().remove(0);
        let tally = read();
        assert!(tally.on && tally.is_apps() && tally.folder.is_none());
        let asks = tally.asks(&own, &shipped).unwrap();
        assert!(!asks.is_empty());

        let before = loaded::Loaded::read(&own, &shipped).unwrap();
        tally.turn(&own, &shipped, None).unwrap();
        let off = loaded::Loaded::read(&own, &shipped).unwrap();
        let at = (own.as_path(), shipped[0].as_path());
        assert!(off.only(&tally.id, at, None, &before));
        assert!(!read().on && !own.join(DIR).exists());

        assert!(
            read()
                .turn(&own, &shipped, Some(&Agreed::default()))
                .is_err()
                && !read().on
        );
        read().turn(&own, &shipped, Some(&told(&asks))).unwrap();
        assert!(read().on && !own.join(DIR).exists());
    }

    #[test]
    fn a_second_one_for_a_job_turns_on_only_as_the_user_was_told() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let folders = ["first", "second"].map(|name| dir.path().join(name));
        for folder in &folders {
            plugin(folder, false);
            let manifest = "[plugin]\nprovides = ['memory']\n";
            fs::write(folder.join("moonframe.toml"), manifest).unwrap();
        }
        let on = &folders[..1];
        let read = || managed(&own, &folders, on).unwrap();
        // Before it is installed, and then as it is only switched.
        for _ in 0..2 {
            let all = read();
            let second = pick(&all, "second").unwrap();
            let rivals = second.rivals(&own, on).unwrap();
            assert_eq!(rivals[0].id, "bundled/first");
            let mut agreed = Agreed {
                starts_on: on,
                ..Agreed::default()
            };
            assert!(second.turn(&own, &[], Some(&agreed)).is_err());
            assert!(!pick(&read(), "second").unwrap().on);
            agreed.rivals = &rivals;
            second.turn(&own, &[], Some(&agreed)).unwrap();
            let all = read();
            let second = pick(&all, "second").unwrap();
            assert!(second.on);
            second.turn(&own, &[], None).unwrap();
        }
    }

    #[test]
    fn access_an_edit_adds_is_kept_once_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, false);
        let shipped = [shipped];
        let read = || managed(&own, &shipped, &[]).unwrap().remove(0);
        read().turn(&own, &[], Some(&Agreed::default())).unwrap();
        let tally = read();
        let manifest = tally.folder.clone().unwrap().join("moonframe.toml");
        fs::write(manifest, "[plugin]\npermissions = [\"chats.read\"]\n").unwrap();
        let asks = tally.asks(&own, &[]).unwrap();
        assert!(!asks.is_empty());
        let kept = own.join(moonframe_providers::CAPABILITIES_FILE);
        assert!(tally.allow(&own, &[], &[]).is_err() && !kept.exists());
        tally.allow(&own, &[], &asks).unwrap();
        let kept = fs::read_to_string(kept).unwrap();
        assert!(kept.contains("chats.read"), "{kept}");
    }

    #[test]
    fn an_app_is_no_plugin_and_still_says_what_it_asks() {
        let dir = tempfile::tempdir().unwrap();
        let (own, whole) = (dir.path().join("own"), dir.path().join("whole"));
        plugin(&whole, true);
        super::super::super::link(&own, whole.to_str().unwrap(), &|_| Ok(())).unwrap();
        let id = "local/whole";
        let asks = managed(&own, &[], &[]).unwrap()[0].asks(&own, &[]).unwrap();
        assert!(!asks.is_empty());

        fs::write(whole.join("moonframe.toml"), "[app]\nname = 'whole'\n").unwrap();
        fs::write(
            whole.join("main.luau"),
            "return mod { view = function() end }",
        )
        .unwrap();
        let listed = managed(&own, &[], &[]).unwrap();
        assert!(listed.is_empty(), "{listed:?}");
        assert_eq!(package_asks(&own, &[], id).unwrap(), asks);
        assert!(package_asks(&own, &[], "local/none").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_folders_name_can_not_disguise_a_title() {
        let dir = tempfile::tempdir().unwrap();
        let (own, odd) = (dir.path().join("own"), dir.path().join("a\u{202e}b"));
        plugin(&odd, false);
        fs::create_dir_all(&own).unwrap();
        let list = format!(
            "[package.\"local/a\\u202eb\"]\nurl = '{}'\nlink = true\n",
            odd.display()
        );
        fs::write(own.join("packages.toml"), list).unwrap();
        let title = &managed(&own, &[], &[]).unwrap()[0].title;
        assert_eq!(title, "a\\u{202e}b");
    }

    #[test]
    fn one_that_asks_for_more_than_the_user_agreed_to_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, true);
        let shipped = [shipped];
        let tally = managed(&own, &shipped, &[]).unwrap().remove(0);
        let asks = tally.asks(&own, &[]).unwrap();
        assert!(!asks.is_empty());
        assert!(tally.turn(&own, &[], Some(&Agreed::default())).is_err());
        assert!(managed(&own, &shipped, &[]).unwrap()[0].folder.is_none());

        tally.turn(&own, &[], Some(&told(&asks))).unwrap();
        let tally = managed(&own, &shipped, &[]).unwrap().remove(0);
        tally.turn(&own, &[], None).unwrap();
        assert!(tally.turn(&own, &[], Some(&Agreed::default())).is_err());
        assert!(!managed(&own, &shipped, &[]).unwrap()[0].on);
        let asks = tally.asks(&own, &[]).unwrap();
        tally.turn(&own, &[], Some(&told(&asks))).unwrap();
        assert!(managed(&own, &shipped, &[]).unwrap()[0].on);
    }
}
