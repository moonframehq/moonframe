//! Each window maintains a set of explicitly selected sources. The list
//! holds paths and small metadata only. Thumbnails are scoped to one page.
use {
    super::{
        catalogue::{Catalogue, Notes},
        files,
        film::Space,
        metadata, process,
    },
    serde_json::{Value, json},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
    tempfile::NamedTempFile,
};

pub(super) const PAGE: usize = 16;
pub(super) struct Entry {
    pub path: PathBuf,
    pub id: Option<String>,
    pub notes: Notes,
    pub thumb: Option<files::Preview>,
    pub gps: Option<[f64; 2]>,
    pub broken: bool,
}

#[derive(Default)]
pub(super) struct Library {
    pub entries: Vec<Entry>,
    pub page: usize,
    pub selected: Option<usize>,
    pub query: String,
    pub stars: u8,
    pub filter: Vec<usize>,
    pub stop: Arc<AtomicBool>,
    pub location: bool,
}

impl Drop for Library {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn check(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Acquire) {
        return Err("Cancelled".into());
    }
    Ok(())
}

pub(super) fn stamp(path: &Path) -> String {
    let Ok(meta) = path.metadata() else {
        return String::new();
    };
    format!("{}:{:?}", meta.len(), meta.modified().ok())
}

pub(super) fn folder(root: &Path, stop: &AtomicBool) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    let mut folders = vec![root.to_owned()];
    let mut seen = 0;
    while let Some(dir) = folders.pop() {
        check(stop)?;
        if !dir
            .canonicalize()
            .is_ok_and(|p| p == dir && p.starts_with(root))
        {
            continue;
        }
        let items = fs::read_dir(&dir).map_err(|_| "Cannot read a selected folder.")?;
        for entry in items.flatten() {
            check(stop)?;
            seen += 1;
            if seen > 100_000 {
                return Err("Choose a smaller folder (up to 100,000 entries).".into());
            }
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && files::supported(&entry.path()) {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    Ok(paths)
}

impl Library {
    pub fn new(paths: Vec<PathBuf>, db: &Catalogue, stop: &AtomicBool) -> Result<Self, String> {
        if paths.is_empty() {
            return Err("No supported photos found.".into());
        }
        let mut library = Self::default();
        for path in paths {
            check(stop)?;
            let id = db.lookup(&path, &stamp(&path))?;
            let notes = id
                .as_ref()
                .map(|id| db.notes(id))
                .transpose()?
                .unwrap_or_default();
            library.entries.push(Entry {
                path,
                id,
                notes,
                gps: None,
                thumb: None,
                broken: false,
            });
        }
        library.search(String::new(), 0);
        Ok(library)
    }

    pub fn select(&mut self, index: usize, id: &str) {
        self.selected = Some(index);
        let entry = &mut self.entries[index];
        if entry.id.as_deref() != Some(id) {
            entry.id = Some(id.to_owned());
            entry.thumb = None;
            entry.gps = None;
            entry.broken = false;
        }
    }

    pub fn refresh(&mut self, id: &str, notes: &Notes) {
        for entry in &mut self.entries {
            if entry.id.as_deref() == Some(id) {
                entry.notes = notes.clone();
            }
        }
        if self.stars == 0 && self.query.is_empty() {
            return;
        }
        let page = self.page;
        let query = std::mem::take(&mut self.query);
        self.search(query, self.stars);
        self.selected = self
            .selected
            .filter(|i| self.filter.binary_search(i).is_ok());
        let page = self
            .selected
            .and_then(|i| self.filter.binary_search(&i).ok())
            .map_or(page, |i| i / PAGE);
        self.page(page);
    }

    pub fn search(&mut self, query: String, stars: u8) {
        self.page = 0;
        self.query = query;
        self.stars = stars;
        let needle = self.query.trim().to_lowercase();
        self.filter = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.notes.rating >= stars
                    && (needle.is_empty()
                        || [e.name(), e.notes.tags.clone(), e.notes.album.clone()]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&needle)))
            })
            .map(|(i, _)| i)
            .collect();
    }

    pub fn page(&mut self, page: usize) {
        self.page = page.min(self.filter.len().saturating_sub(1) / PAGE);
        let keep = self.visible();
        for (i, item) in self.entries.iter_mut().enumerate() {
            if !keep.contains(&i) {
                item.thumb = None;
                item.gps = None;
            }
        }
    }

    pub fn visible(&self) -> Vec<usize> {
        self.filter
            .iter()
            .skip(self.page * PAGE)
            .take(PAGE)
            .copied()
            .collect()
    }

    pub fn snapshot(&self) -> Value {
        let entries = self
            .visible()
            .into_iter()
            .map(|index| {
                let e = &self.entries[index];
                json!({"index":index+1,"id":e.id,"name":e.name(),"notes":e.notes,"broken":e.broken,
                "thumb":e.thumb.as_ref().map(|x|x.path()),"gps":e.gps})
            })
            .collect::<Vec<_>>();
        json!({"entries":entries,"page":self.page+1,"pages":self.filter.len().div_ceil(PAGE),
            "total":self.filter.len(),"selected":self.selected.map(|s|s+1),"query":self.query,"stars":self.stars,"location":self.location})
    }

    pub fn entry(&self, index: usize) -> Result<&Entry, String> {
        self.entries
            .get(index.checked_sub(1).ok_or("Missing photo.")?)
            .ok_or_else(|| "Missing photo.".into())
    }
}

impl Entry {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

pub(super) struct Thumb {
    pub file: files::Preview,
    pub id: String,
    pub stamp: String,
    pub gps: Option<[f64; 2]>,
}

pub(super) fn thumbnail(path: &Path, root: &Path, location: bool) -> Result<Thumb, String> {
    let stamp = stamp(path);
    let bytes = files::read(path)?;
    let source = files::decode(&bytes, path)?;
    let image = super::project::fit(&source, 340);
    let file = files::preview(root, &process::encode(&image, Space::Srgb))?;
    let gps = if location {
        metadata::gps(&bytes)
    } else {
        None
    };
    Ok(Thumb {
        file,
        id: files::identity(&bytes),
        stamp,
        gps,
    })
}

/// Copy only fully decoded originals into an app-managed, content-addressed
/// roll. The source volume is never written to.
pub(super) fn ingest(
    paths: Vec<PathBuf>,
    state: &Path,
    stop: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    use std::io::Write;
    let dest = state.join("originals");
    fs::create_dir_all(&dest).map_err(|_| "Cannot create import folder.")?;
    let dest = dest
        .canonicalize()
        .map_err(|_| "Cannot access import folder.")?;
    let mut imported = std::collections::BTreeMap::new();
    for path in paths {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let bytes = files::read(&path)?;
        let id = files::identity(&bytes);
        if imported.contains_key(&id) {
            continue;
        }
        files::decode(&bytes, &path)?;
        let extension = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Jpeg) => "jpg".to_owned(),
            Ok(image::ImageFormat::Png) => "png".to_owned(),
            _ if files::supported(&path) => path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase(),
            _ => return Err("Choose a supported image format.".into()),
        };
        let target = dest.join(format!("{id}.{extension}"));
        let error = "Could not stage import. Check free space.";
        if !target.exists() {
            let mut stage = NamedTempFile::new_in(&dest).map_err(|_| error)?;
            stage.write_all(&bytes).map_err(|_| error)?;
            stage.as_file().sync_all().map_err(|_| error)?;
            if files::identity(&files::read(stage.path())?) != id {
                return Err("Copy verification failed.".into());
            }
            publish(stage, &target, stop)?;
        } else if files::identity(&files::read(&target)?) != id {
            return Err("Existing copy is damaged.".into());
        }
        imported.insert(id, target);
    }
    Ok(imported.into_values().collect())
}

fn publish(stage: NamedTempFile, target: &Path, stop: &AtomicBool) -> Result<(), String> {
    check(stop)?;
    stage
        .persist_noclobber(target)
        .map_err(|_| "Could not publish the import.")?;
    Ok(())
}

#[test]
#[allow(clippy::unwrap_used)]
fn cancelled_after_copy_never_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let stage = NamedTempFile::new_in(dir.path()).unwrap();
    let path = stage.path().to_owned();
    let target = dir.path().join("final");
    fs::write(&path, b"complete").unwrap();
    let stop = AtomicBool::new(true);
    assert!(publish(stage, &target, &stop).is_err());
    assert!(!path.exists() && !target.exists());
}
