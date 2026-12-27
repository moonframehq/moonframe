//! An app's plugins as its agents manage them: the installed ones and those
//! it ships, to turn on and off by name. Nothing here fetches one: what
//! code comes from elsewhere stays the user's to pick.

use {
    super::{
        super::{Contents, source::package_name, writers_over},
        Listing, asks,
        bundled::read_listing,
        install, installed, set_enabled,
    },
    std::path::{Path, PathBuf},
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
    /// Where it is, unless the app needs it or it is not installed yet: what
    /// may be edited.
    pub folder: Option<PathBuf>,
    /// Why it does not load, if it does not.
    pub problem: Option<String>,
    /// The mods it brings, by the names they run under.
    pub mods: Vec<String>,
    from: From,
}

#[derive(Clone, Debug)]
enum From {
    Installed(PathBuf),
    Shipped(Box<Listing>, PathBuf),
}

/// The plugins installed in `own`, then those in the `shipped` folders that
/// are not.
pub fn managed(own: &Path, shipped: &[PathBuf]) -> Result<Vec<Managed>, String> {
    let mut found: Vec<Managed> = installed(own)?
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
                folder: (!plugin.needed).then(|| plugin.folder.clone()),
                problem: plugin.problem,
                mods: plugin.mods,
                from: From::Installed(plugin.folder),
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
            mods: Vec::new(),
            from: From::Shipped(Box::new(listing), folder),
        });
    }
    Ok(found)
}

impl Managed {
    pub fn installed(&self) -> bool {
        matches!(self.from, From::Installed(_))
    }

    /// What it asks to do beyond Luau in the app's window, a line each, as
    /// its files say now.
    pub fn asks(&self, own: &Path, shipped: &[PathBuf]) -> Result<Vec<String>, String> {
        let name = package_name(&self.id);
        let contents = match &self.from {
            From::Shipped(_, folder) => Contents::read_bundled(folder, name)?,
            From::Installed(folder) if self.id.starts_with("bundled/") => {
                Contents::read_bundled(folder, name)?
            },
            From::Installed(folder) => Contents::read(folder, name)?,
        };
        Ok(asks(&contents, &writers_over(own, shipped)))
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
            From::Installed(_) => {
                if on && self.asks(own, shipped)? != agreed {
                    return Err("it changed while the user was asked".to_owned());
                }
                set_enabled(own, &self.id, on)
            },
        }
    }
}

/// The one of `plugins` that `asked` names, by its id, or by its title or
/// the last part of its id where no other has that.
pub fn named<'a>(plugins: &'a [Managed], asked: &str) -> Result<&'a Managed, String> {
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
        let read = || managed(&own, &shipped).unwrap();

        let before = read();
        let tally = named(&before, "tally up").unwrap();
        assert_eq!((tally.on, &tally.folder), (false, &None));
        tally.turn(&own, &[], true, &[]).unwrap();

        let after = read();
        assert_eq!(after.len(), 1, "not listed twice");
        let tally = named(&after, "tally").unwrap();
        assert!(tally.on);
        // Its copy is what may be edited, never the app's own.
        let folder = tally.folder.clone().unwrap();
        assert!(folder.starts_with(&own), "{}", folder.display());
        tally.turn(&own, &[], false, &[]).unwrap();
        let after = read();
        assert!(!after[0].on && after[0].folder.is_some());
        assert!(named(&after, "nothing").is_err());
    }

    #[test]
    fn one_that_asks_for_more_than_the_user_agreed_to_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let (own, shipped) = (dir.path().join("own"), dir.path().join("tally"));
        plugin(&shipped, true);
        let shipped = [shipped];
        let tally = managed(&own, &shipped).unwrap().remove(0);
        let asks = tally.asks(&own, &[]).unwrap();
        assert!(!asks.is_empty());
        assert!(tally.turn(&own, &[], true, &[]).is_err());
        assert!(managed(&own, &shipped).unwrap()[0].folder.is_none());

        tally.turn(&own, &[], true, &asks).unwrap();
        let tally = managed(&own, &shipped).unwrap().remove(0);
        tally.turn(&own, &[], false, &[]).unwrap();
        assert!(tally.turn(&own, &[], true, &[]).is_err());
        assert!(!managed(&own, &shipped).unwrap()[0].on);
        let asks = tally.asks(&own, &[]).unwrap();
        tally.turn(&own, &[], true, &asks).unwrap();
        assert!(managed(&own, &shipped).unwrap()[0].on);
    }
}
