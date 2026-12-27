//! An app's plugins as its agents manage them: the installed ones and those
//! it ships, to turn on and off by name. Nothing here fetches one: what
//! code comes from elsewhere stays the user's to pick.

use {
    super::{
        super::{Contents, DIR, consent, replaced, source::package_name, writers_over},
        Listing, alone, asks,
        bundled::{self, read_listing},
        install, installed_with,
        loaded::{self, Print},
        set_enabled, set_enabled_with,
    },
    std::{
        path::{Path, PathBuf},
        time::Duration,
    },
};

/// A plugin that is installed, or that the app ships.
#[derive(Clone, Debug)]
pub struct Managed {
    pub id: String,
    pub title: String,
    pub description: String,
    pub on: bool,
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

/// The plugins installed in `own` and those of the app's that start on, in
/// the folders `on`; then those in the `shipped` folders that are neither.
pub fn managed(own: &Path, shipped: &[PathBuf], on: &[PathBuf]) -> Result<Vec<Managed>, String> {
    let mut found: Vec<Managed> = installed_with(own, on)?
        .into_iter()
        .map(|plugin| {
            let words = read_listing(&plugin.folder);
            let (title, description) = words
                .map(|words| (words.title, words.description))
                .unwrap_or_else(|| (plugin.name.clone(), String::new()));
            Managed {
                title,
                description,
                on: plugin.enabled,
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
        if found.iter().any(|plugin| plugin.id == id) {
            continue;
        }
        found.push(Managed {
            id,
            title: listing.title.clone(),
            description: listing.description.clone(),
            on: false,
            link: false,
            needed: false,
            folder: None,
            problem: None,
            from: From::Shipped(Box::new(listing), folder),
        });
    }
    Ok(found)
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

    /// What it asks to do beyond Luau in the app's window, a line each, as
    /// its files say now.
    pub fn asks(&self, own: &Path, shipped: &[PathBuf]) -> Result<Vec<String>, String> {
        Ok(asks(&self.contents()?, &writers_over(own, shipped)))
    }

    /// What it brings, as its files say now.
    pub fn parts(&self) -> Result<Parts, String> {
        let contents = self.contents()?;
        Ok(Parts {
            components: (contents.components())
                .map(|name| format!("components/{name}"))
                .collect(),
            providers: contents.providers().map(str::to_owned).collect(),
            mods: contents.mods,
        })
    }

    /// Keeps the user's yes to `agreed`, all an installed one asks now:
    /// without it, what an edit added stays refused.
    pub fn allow(&self, own: &Path, shipped: &[PathBuf], agreed: &[String]) -> Result<(), String> {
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

    /// A digest of its files now.
    pub fn print(&self) -> Result<Print, String> {
        let (From::Shipped(_, folder) | From::App(folder) | From::Installed(folder)) = &self.from;
        loaded::print(folder)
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

    /// What puts its switch back as it was when this was read, if what
    /// [`Self::turn`] saved does not load. Dropping it blocks.
    pub fn switched_back(&self, own: &Path) -> SwitchedBack {
        SwitchedBack(Some((self.clone(), own.to_owned())))
    }

    /// Turns it on or off; one the app ships is installed first. `agreed` is
    /// what the user was told it asks: one that asks for more is refused.
    pub fn turn(
        &self,
        own: &Path,
        shipped: &[PathBuf],
        on: bool,
        agreed: &[String],
    ) -> Result<(), String> {
        match &self.from {
            From::Shipped(listing, _) if on => {
                install(own, shipped, listing, &|asks| asks == agreed)
            },
            From::Shipped(..) => Ok(()),
            From::App(folder) => {
                if on && asks(&self.contents()?, &writers_over(own, shipped)) != agreed {
                    return Err("it changed while the user was asked".to_owned());
                }
                set_enabled_with(own, std::slice::from_ref(folder), &self.id, on)
            },
            From::Installed(_) => {
                if on {
                    self.allow(own, shipped, agreed)?;
                }
                set_enabled(own, &self.id, on)
            },
        }
    }
}

/// Saves the switch of a plugin as it was, once dropped, unless it is
/// [`kept`](Self::keep): what is saved must be what runs.
#[must_use]
pub struct SwitchedBack(Option<(Managed, PathBuf)>);

impl SwitchedBack {
    /// For a load that switches nothing.
    pub fn nothing() -> Self {
        Self(None)
    }

    pub fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for SwitchedBack {
    fn drop(&mut self) {
        let Some((plugin, own)) = self.0.take() else {
            return;
        };
        let apps = match &plugin.from {
            From::App(folder) => std::slice::from_ref(folder),
            _ => &[],
        };
        // Another plugin may be changing just now.
        let mut done = Ok(());
        for _ in 0..SWITCH_TRIES {
            done = set_enabled_with(&own, apps, &plugin.id, plugin.on);
            if done.is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Err(problem) = done {
            tracing::warn!("cannot switch {} back: {problem}", plugin.id);
        }
    }
}

/// How often switching one back is tried.
const SWITCH_TRIES: usize = 20;

/// The one of `plugins` that `asked` names, by its id, or by its title or
/// the last part of its id where no other has that.
pub fn pick<'a>(plugins: &'a [Managed], asked: &str) -> Result<&'a Managed, String> {
    if let Some(plugin) = plugins.iter().find(|plugin| plugin.id == asked) {
        return Ok(plugin);
    }
    let mut found = plugins.iter().filter(|plugin| {
        plugin.title.eq_ignore_ascii_case(asked)
            || package_name(&plugin.id).eq_ignore_ascii_case(asked)
    });
    match (found.next(), found.next()) {
        (Some(plugin), None) => Ok(plugin),
        (Some(_), Some(_)) => Err(format!("more than one plugin is `{asked}`: pass its id")),
        (None, _) => Err(format!(
            "no plugin `{asked}` is installed or comes with the app"
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::fs};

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
        tally.turn(&own, &[], true, &[]).unwrap();

        let after = read();
        assert_eq!(after.len(), 1, "not listed twice");
        let tally = pick(&after, "tally").unwrap();
        assert!(tally.on);
        // Its copy is what may be edited, never the app's own.
        let folder = tally.folder.clone().unwrap();
        assert!(folder.starts_with(&own), "{}", folder.display());
        tally.turn(&own, &[], false, &[]).unwrap();
        let after = read();
        assert!(!after[0].on && after[0].folder.is_some());
        // What did not load is saved as it was, unless it did.
        for (keep, on) in [(false, false), (true, true)] {
            let back = after[0].switched_back(&own);
            after[0].turn(&own, &[], true, &[]).unwrap();
            if keep {
                back.keep();
            } else {
                drop(back);
            }
            assert_eq!(read()[0].on, on);
        }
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
        tally.turn(&own, &shipped, false, &[]).unwrap();
        let off = loaded::Loaded::read(&own, &shipped).unwrap();
        let at = (own.as_path(), shipped[0].as_path());
        assert!(off.only(&tally.id, at, None, &before));
        assert!(!read().on && !own.join(DIR).exists());

        assert!(read().turn(&own, &shipped, true, &[]).is_err() && !read().on);
        read().turn(&own, &shipped, true, &asks).unwrap();
        assert!(read().on && !own.join(DIR).exists());
    }

    #[test]
    fn access_an_edit_adds_is_kept_once_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, false);
        let shipped = [shipped];
        let read = || managed(&own, &shipped, &[]).unwrap().remove(0);
        read().turn(&own, &[], true, &[]).unwrap();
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
    fn one_that_asks_for_more_than_the_user_agreed_to_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, true);
        let shipped = [shipped];
        let tally = managed(&own, &shipped, &[]).unwrap().remove(0);
        let asks = tally.asks(&own, &[]).unwrap();
        assert!(!asks.is_empty());
        assert!(tally.turn(&own, &[], true, &[]).is_err());
        assert!(managed(&own, &shipped, &[]).unwrap()[0].folder.is_none());

        tally.turn(&own, &[], true, &asks).unwrap();
        let tally = managed(&own, &shipped, &[]).unwrap().remove(0);
        tally.turn(&own, &[], false, &[]).unwrap();
        assert!(tally.turn(&own, &[], true, &[]).is_err());
        assert!(!managed(&own, &shipped, &[]).unwrap()[0].on);
        let asks = tally.asks(&own, &[]).unwrap();
        tally.turn(&own, &[], true, &asks).unwrap();
        assert!(managed(&own, &shipped, &[]).unwrap()[0].on);
    }
}
