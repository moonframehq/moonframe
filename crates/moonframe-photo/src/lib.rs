//! Film Lab's on-demand native worker. Only private window-scoped replies,
//! no publication, periodic timers or file access from the UI thread.

// keep-sorted start
#[cfg(target_os = "macos")]
mod apple;
mod catalogue;
mod files;
mod film;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod integration;
mod jobs;
mod library;
mod metadata;
mod process;
mod project;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

use {
    catalogue::Catalogue,
    film::Recipe,
    jobs::{Exports, Indexer, Input, Output, Source, Tiles},
    library::Library,
    moonframe_core::Data,
    moonframe_providers::{Handle, Native, from_json, given, take_save, to_json},
    project::Project,
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::{Path, PathBuf},
    },
};

const OWNER: &str = "film-lab#shown";
const PICK: &str = "Choose a file in Film Lab’s system picker.";

pub fn native(images: PathBuf, state: PathBuf) -> Box<dyn Native> {
    Box::new(Photo {
        images,
        state,
        windows: BTreeMap::new(),
    })
}

struct Photo {
    images: PathBuf,
    state: PathBuf,
    windows: BTreeMap<u64, Session>,
}

fn reply(result: Result<Value, String>) -> Data {
    result
        .and_then(|v| from_json(&v).map_err(|_| "Invalid preview metadata.".into()))
        .unwrap_or_else(|why| Data::map([("problem", Data::String(why))]))
}

impl Native for Photo {
    fn start(&mut self, _: &Handle) -> Result<(), String> {
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, host: &Handle) {
        for (&window, s) in &mut self.windows {
            let send = |v| host.send_to_origin(Some(window).into(), OWNER, reply(v));
            if let Some(indexed) = s.indexer.drain() {
                send(indexed.map(|lib| {
                    s.library = lib;
                    s.project = None;
                    s.tiles.start(&mut s.library, &self.images, host);
                    s.snapshot()
                }));
            }
            if let Some(job) = s.exports.drain() {
                send(Ok(job));
            }
            match s.tiles.drain(&mut s.library, &s.db) {
                Ok(true) => send(Ok(json!({"tiles":s.library.snapshot()}))),
                Ok(false) => {},
                Err(e) => send(Err(e)),
            }
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let Some(window) = host.origin().window() else {
            return;
        };
        if from.is_empty() && message.get("closed").and_then(Data::as_bool) == Some(true) {
            self.windows.remove(&window);
            return;
        }
        if from != OWNER {
            return;
        }
        let result = (|| {
            let session = match self.windows.entry(window) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(Session::new(&self.state)?)
                },
            };
            let request = serde_json::from_value(to_json(&message))
                .map_err(|_| "Invalid Film Lab request.")?;
            session.request(request, &self.images, &self.state, host)
        })();
        host.send(from, reply(result));
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Panel {
    Open,
    Folder,
    Import,
    Card,
    Save,
    Batch,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Watch,
    Credits,
    Panel {
        kind: Panel,
    },
    Open {
        path: PathBuf,
        token: String,
    },
    Folder {
        path: PathBuf,
        token: String,
    },
    Import {
        paths: Vec<PathBuf>,
        token: String,
    },
    Card {
        path: PathBuf,
        token: String,
    },
    Roll,
    #[cfg(target_os = "macos")]
    Apple {
        camera: bool,
    },
    Dismiss,
    StopImport,
    Review {
        text: String,
    },
    Decide {
        accept: bool,
    },
    Save {
        path: PathBuf,
        token: String,
        #[serde(default)]
        metadata: bool,
    },
    Batch {
        path: PathBuf,
        token: String,
        indices: Vec<usize>,
        #[serde(default)]
        metadata: bool,
    },
    Cancel,
    Backup,
    Develop {
        recipe: Recipe,
        #[serde(default)]
        draft: bool,
    },
    History {
        redo: bool,
    },
    Variant {
        new: bool,
    },
    Inspect {
        center: [f32; 2],
    },
    Select {
        index: usize,
    },
    Page {
        page: usize,
    },
    Search {
        query: String,
        stars: u8,
    },
    Location {
        enabled: bool,
    },
    Organize {
        rating: u8,
        tags: String,
        album: String,
    },
    Apply {
        indices: Vec<usize>,
    },
    Grid,
    Close,
}

struct Session {
    panel: Option<(Panel, String)>,
    project: Option<Project>,
    db: Catalogue,
    library: Library,
    tiles: Tiles,
    exports: Exports,
    indexer: Indexer,
}

fn granted(path: PathBuf) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(PICK.into());
    }
    let real = path.canonicalize().map_err(|_| PICK)?;
    if !given::given(&real, |who| who == OWNER) {
        return Err(PICK.into());
    }
    Ok(real)
}

impl Session {
    fn new(state: &Path) -> Result<Self, String> {
        Ok(Self {
            panel: None,
            project: None,
            db: Catalogue::open(state)?,
            library: Library::default(),
            tiles: Tiles::default(),
            exports: Exports::default(),
            indexer: Indexer::default(),
        })
    }

    fn redeem(&mut self, kind: Panel, token: String) -> Result<(), String> {
        if self.panel.take() != Some((kind, token)) {
            return Err(PICK.into());
        }
        Ok(())
    }

    fn selection(&self, indices: Vec<usize>) -> Result<Vec<(PathBuf, String)>, String> {
        let selected: BTreeSet<_> = indices.into_iter().collect();
        if selected.is_empty() || selected.len() > library::PAGE {
            return Err("Mark photos on the current page first.".into());
        }
        let visible = self.library.visible();
        selected
            .into_iter()
            .map(|index| {
                let e = self.library.entry(index)?;
                if !visible.contains(&(index - 1)) || e.broken {
                    return Err("Selection is unavailable.".into());
                }
                Ok((
                    e.path.clone(),
                    e.id.clone().ok_or("Wait for the thumbnails to load.")?,
                ))
            })
            .collect()
    }

    fn request(
        &mut self,
        request: Request,
        root: &Path,
        state: &Path,
        host: &Handle,
    ) -> Result<Value, String> {
        let missing = "Open a photo first.";
        if self.indexer.busy()
            && !matches!(
                request,
                Request::Watch | Request::Close | Request::Cancel | Request::StopImport
            )
        {
            return Err("Opening the library…".into());
        }
        match request {
            Request::StopImport => self.indexer = Indexer::default(),
            Request::Credits => {
                const TERMS: &str = concat!(
                    include_str!("../profiles/CHANGELOG.txt"),
                    "\n",
                    include_str!("../profiles/FILM_DATA_LICENSE.txt")
                );
                return Ok(json!({"credits":TERMS}));
            },
            Request::Watch => {
                self.panel = None;
                if let Some(p) = &mut self.project
                    && p.draft
                {
                    p.develop(root, &mut self.db, p.recipe, false, None)?;
                }
            },
            Request::Panel { kind } => {
                let mut bytes = [0; 16];
                getrandom::fill(&mut bytes).map_err(|_| "Could not start the picker.")?;
                let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                self.panel = Some((kind, token.clone()));
                return Ok(json!({"panel":kind,"token":token}));
            },
            Request::Open { path, token } => {
                self.redeem(Panel::Open, token)?;
                self.project = Some(Project::open(&granted(path)?, root, &self.db)?);
                self.library = Library::default();
                self.tiles = Tiles::default();
            },
            Request::Folder { path, token } => {
                self.redeem(Panel::Folder, token)?;
                self.indexer
                    .start(host, state, Input::Browse(granted(path)?))?;
            },
            Request::Card { path, token } => {
                self.redeem(Panel::Card, token)?;
                self.indexer
                    .start(host, state, Input::Card(granted(path)?))?;
            },
            Request::Import { paths, token } => {
                self.redeem(Panel::Import, token)?;
                let paths = paths
                    .into_iter()
                    .map(granted)
                    .collect::<Result<Vec<_>, _>>()?;
                self.indexer.start(host, state, Input::Picked(paths))?;
            },
            Request::Roll => self.indexer.start(host, state, Input::Roll)?,
            #[cfg(target_os = "macos")]
            Request::Apple { camera } => {
                self.indexer.start(host, state, Input::Apple { camera })?
            },
            Request::Dismiss => {
                if !self.exports.busy() {
                    self.exports.status = None;
                }
            },
            Request::Review { text } => {
                self.project.as_mut().ok_or(missing)?.review(root, &text)?
            },
            Request::Decide { accept } => {
                self.project
                    .as_mut()
                    .ok_or(missing)?
                    .decide(root, &mut self.db, accept)?
            },
            Request::Develop { recipe, draft } => {
                self.project.as_mut().ok_or(missing)?.develop(
                    root,
                    &mut self.db,
                    recipe,
                    draft,
                    None,
                )?;
            },
            Request::History { redo } => {
                self.project
                    .as_mut()
                    .ok_or(missing)?
                    .history(root, &mut self.db, redo)?
            },
            Request::Variant { new } => {
                self.project
                    .as_mut()
                    .ok_or(missing)?
                    .variant(root, &mut self.db, new)?
            },
            Request::Inspect { center } => self
                .project
                .as_mut()
                .ok_or(missing)?
                .inspect(root, center)?,
            Request::Select { index } => {
                let path = &self.library.entry(index)?.path;
                let project = Project::open(path, root, &self.db)?;
                self.library.selected = Some(index - 1);
                self.library.entries[index - 1].id = Some(project.id.clone());
                self.project = Some(project);
            },
            Request::Page { page } => {
                self.library.page(page.saturating_sub(1));
                self.tiles.start(&mut self.library, root, host);
            },
            Request::Search { query, stars } => {
                self.library.search(query, stars);
                self.library.page(0);
                self.tiles.start(&mut self.library, root, host);
            },
            Request::Location { enabled } => {
                self.library.location = enabled;
                for e in &mut self.library.entries {
                    e.gps = None;
                    if enabled {
                        e.thumb = None;
                    }
                }
                self.tiles.start(&mut self.library, root, host);
            },
            Request::Organize {
                rating,
                tags,
                album,
            } => {
                let p = self.project.as_mut().ok_or(missing)?;
                self.db.organize(&p.id, rating, &tags, &album)?;
                p.notes = self.db.notes(&p.id)?;
            },
            Request::Apply { indices } => {
                let p = self.project.as_ref().ok_or(missing)?;
                if p.readonly {
                    return Err("Cannot apply an unknown recipe.".into());
                }
                let recipe = p.recipe;
                let selection = self.selection(indices)?;
                let ids = selection
                    .iter()
                    .map(|(_, id)| id.as_str())
                    .collect::<BTreeSet<_>>();
                self.db
                    .save_many(&ids.into_iter().collect::<Vec<_>>(), recipe, true)?;
                if let Some(project) = self.project.as_mut() {
                    project.notes = self.db.notes(&project.id)?;
                }
                for (_, id) in selection {
                    let notes = self.db.notes(&id)?;
                    for e in self
                        .library
                        .entries
                        .iter_mut()
                        .filter(|e| e.id.as_ref() == Some(&id))
                    {
                        e.notes = notes.clone();
                    }
                }
            },
            Request::Save {
                path,
                token,
                metadata,
            } => {
                self.redeem(Panel::Save, token)?;
                self.authorize_write(&path)?;
                let p = self.project.as_ref().ok_or(missing)?;
                if p.readonly {
                    return Err("Cannot export an unknown recipe.".into());
                }
                if !path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("png"))
                {
                    return Err("Use a .png filename for the export.".into());
                }
                return Ok(self.exports.start(
                    vec![Output {
                        source: Source::Loaded(p.source.clone()),
                        recipe: p.recipe,
                        path,
                    }],
                    metadata,
                    host,
                ));
            },
            Request::Batch {
                path,
                token,
                indices,
                metadata,
            } => {
                self.redeem(Panel::Batch, token)?;
                self.authorize_write(&path)?;
                let mut outputs = vec![];
                for (i, (source, id)) in self.selection(indices)?.into_iter().enumerate() {
                    let recipe = self.db.recipe(&id)?.unwrap_or_default();
                    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
                    let dest = path.join(format!("{:02}-{stem}.png", i + 1));
                    outputs.push(Output {
                        source: Source::File(source, id),
                        recipe,
                        path: dest,
                    });
                }
                std::fs::create_dir(&path)
                    .map_err(|_| "Choose a new folder name for the batch.")?;
                return Ok(self.exports.start(outputs, metadata, host));
            },
            Request::Cancel => self.exports.cancel(),
            Request::Backup => self.db.backup(state)?,
            Request::Grid => {
                self.project = None;
                self.library.selected = None;
            },
            Request::Close => {
                self.exports.cancel();
                self.indexer = Indexer::default();
                self.project = None;
                self.tiles = Tiles::default();
                self.library = Library::default();
                self.panel = None;
            },
        }
        if let Some(p) = &self.project
            && let Some(i) = self.library.selected
        {
            self.library.entries[i].notes = p.notes.clone();
        }
        Ok(self.snapshot())
    }

    fn snapshot(&self) -> Value {
        json!({"apple":cfg!(target_os="macos"),"indexing":self.indexer.busy(),"photo":self.project.as_ref().map(Project::snapshot),"empty":self.project.is_none(),
            "library":(!self.library.entries.is_empty()).then(||self.library.snapshot()),"job":self.exports.status})
    }

    fn authorize_write(&self, path: &Path) -> Result<(), String> {
        if !path.is_absolute() || !take_save(OWNER, path) {
            return Err(PICK.into());
        }
        if path.exists() {
            return Err("Choose a new name. Film Lab never replaces files.".into());
        }
        if self.exports.busy() {
            return Err("An export is still running.".into());
        }
        Ok(())
    }
}
