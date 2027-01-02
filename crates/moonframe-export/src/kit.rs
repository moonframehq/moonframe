//! The player and its components, as Simple ships them
//! (`scripts/player_kit.py` builds the folder).

use {
    crate::{
        Cancel, Digest, Error, at,
        digest::{Parts, copy},
    },
    moonframe_player_kit::{
        FORMAT,
        layout::{PROFILE, TOOLBOX},
    },
    serde::Deserialize,
    std::{
        collections::{BTreeMap, BTreeSet},
        fs::{self, File},
        io,
        path::{Path, PathBuf},
    },
};

const LISTING: &str = "kit.json";
pub(crate) const PLAYER: &str = "moonframe-player";

/// A kit whose every file is the one it was built with.
#[derive(Clone, Debug)]
pub struct Kit {
    folder: PathBuf,
    listing: Listing,
    /// Of `kit.json`, which has that of every other file.
    pub(crate) digest: Digest,
}

#[derive(Clone, Debug, Deserialize)]
struct Listing {
    player: String,
    format: u32,
    components: BTreeSet<String>,
    files: BTreeMap<String, Digest>,
}

impl Kit {
    /// Reads and checks the kit in `folder`.
    pub fn open(folder: &Path, cancel: &Cancel) -> Result<Self, Error> {
        let damaged = |what: String| Error::Kit(what);
        let path = folder.join(LISTING);
        let bytes = fs::read(&path).map_err(at(&path))?;
        let listing: Listing =
            serde_json::from_slice(&bytes).map_err(|error| damaged(error.to_string()))?;
        if listing.format != FORMAT {
            return Err(damaged(format!("its format is {}", listing.format)));
        }
        let found = files(folder)?;
        let listed: BTreeSet<&String> = listing.files.keys().collect();
        if let Some(odd) = found
            .iter()
            .collect::<BTreeSet<_>>()
            .symmetric_difference(&listed)
            .next()
        {
            return Err(damaged(format!("{odd} is missing or extra")));
        }
        if !listing.files.contains_key(PLAYER) {
            return Err(damaged(format!("{PLAYER} is missing")));
        }
        let mut digest = Parts::default();
        digest.add(&bytes);
        let kit = Self {
            folder: folder.to_owned(),
            listing,
            digest: digest.digest(),
        };
        for name in kit.files() {
            kit.copy(name, &mut io::sink(), cancel)?;
        }
        Ok(kit)
    }

    /// The release of the player in it.
    pub fn player(&self) -> &str {
        &self.listing.player
    }

    /// Every component a window may `use` besides its own.
    pub fn components(&self) -> &BTreeSet<String> {
        &self.listing.components
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &String> {
        self.listing.files.keys()
    }

    /// Writes the file `name` to `to`, if it still is what it was built as.
    pub(crate) fn copy(
        &self,
        name: &str,
        to: &mut impl io::Write,
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let path = self.folder.join(name);
        let mut file = File::open(&path).map_err(at(&path))?;
        let found = copy(&mut file, to, cancel).map_err(|error| error.at(&path))?;
        if self.listing.files.get(name) != Some(&found) {
            return Err(Error::Kit(format!("{name} changed")));
        }
        Ok(())
    }

    /// The source of its component `name`, from the layer a window's `use`
    /// would take it from.
    pub(crate) fn component(&self, name: &str) -> Option<String> {
        if !self.listing.components.contains(name) {
            return None;
        }
        [PROFILE, TOOLBOX].into_iter().find_map(|layer| {
            let path = format!("{layer}/components/{name}.luau");
            self.listing.files.get(&path)?;
            fs::read_to_string(self.folder.join(path)).ok()
        })
    }
}

/// Every file in `folder` but its listing, by its path there.
fn files(folder: &Path) -> Result<BTreeSet<String>, Error> {
    let mut found = BTreeSet::new();
    let mut folders = vec![String::new()];
    while let Some(inside) = folders.pop() {
        let path = folder.join(&inside);
        for entry in fs::read_dir(&path).map_err(at(&path))? {
            let entry = entry.map_err(at(&path))?;
            let kind = entry.file_type().map_err(at(&path))?;
            let name = format!("{inside}{}", entry.file_name().to_string_lossy());
            if kind.is_dir() {
                folders.push(format!("{name}/"));
            } else if !kind.is_file() {
                return Err(Error::Kit(format!("{name} is not a file")));
            } else if name != LISTING {
                found.insert(name);
            }
        }
    }
    Ok(found)
}
