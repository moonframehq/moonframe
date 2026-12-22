//! A read-only projection of Cabinet's watched folder. No path crosses the UI boundary.
use {
    moonframe_core::{Data, SHELL},
    moonframe_desktop::{
        BoundedReader, DescribePermit, Description, Error, MAX_BYTES, ObjectRef, ObjectSource,
        ReadOnce, Resolution, ResolvedObject, ShelfOwner,
    },
    moonframe_fs::offer::{self, WavOffer},
    moonframe_providers::{Event, Handle, Native},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
    },
};

#[derive(Clone)]
pub(super) struct Row {
    pub object: ObjectRef,
    pub name: String,
    path: PathBuf,
    stamp: String,
}

impl Row {
    fn offer(&self) -> Result<WavOffer, Error> {
        WavOffer::listed(self.path.clone(), &self.stamp).map_err(code)
    }

    pub fn describe_file(&self) -> Result<Description, Error> {
        self.offer()?;
        Ok(Description::wav(&self.name))
    }
}

fn code(e: offer::Error) -> Error {
    match e {
        offer::Error::Stale => Error::Stale,
        offer::Error::TooLarge => Error::TooLarge,
        offer::Error::Unsupported => Error::Unsupported,
        offer::Error::Denied | offer::Error::Cancelled => Error::Denied,
    }
}

impl ObjectSource for Row {
    fn describe(&self, permit: &DescribePermit) -> Result<Description, Error> {
        if permit.object() != &self.object {
            return Err(Error::Denied);
        }
        self.describe_file()
    }

    fn open(&self, permit: ReadOnce) -> Result<BoundedReader, Error> {
        if permit.object() != &self.object {
            return Err(Error::Denied);
        }
        BoundedReader::new(self.offer()?.snapshot(MAX_BYTES, || false).map_err(code)?)
    }
}

#[derive(Default)]
pub(super) struct Catalog {
    rows: Mutex<BTreeMap<String, Row>>,
    latest: Mutex<(i64, Option<Data>)>,
}

impl Catalog {
    fn rows(&self) -> MutexGuard<'_, BTreeMap<String, Row>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn revision(&self) -> i64 {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    pub fn latest(&self) -> Option<Data> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .clone()
    }

    pub fn send_listing(&self, ui: &Handle) {
        if let Some(message) = self.latest() {
            ui.send(SHELL, message);
        }
    }

    pub fn changed(&self, ui: &Handle, listing: Option<Data>) {
        let revision = {
            let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
            latest.0 += 1;
            if listing.is_some() {
                latest.1 = listing;
            }
            latest.0
        };
        ui.publish(revision.into());
    }

    pub fn selected(&self, key: &str) -> Result<Row, Error> {
        self.rows().get(key).cloned().ok_or(Error::Stale)
    }

    fn project(&self, root: &Path, data: &Data) -> Result<Data, Error> {
        let dir = root.to_str().ok_or(Error::Invalid)?;
        if data.get("path").and_then(Data::as_str) != Some(dir) {
            return Err(Error::Denied);
        }
        let listing = data
            .get("directories")
            .and_then(|v| v.get(dir))
            .ok_or(Error::Busy)?;
        if listing.get("error").and_then(Data::as_str).is_some() {
            return Err(Error::Unavailable);
        }
        let Some(Data::VirtualList(files)) = listing.get("entries") else {
            return Err(Error::Busy);
        };
        if listing.get("partial").and_then(Data::as_bool) != Some(false) {
            return Err(Error::Busy);
        }
        let old = self
            .rows()
            .values()
            .map(|row| (row.path.clone(), row.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut next = BTreeMap::new();
        let mut rows = Vec::new();
        for i in 0..files.len().min(128) {
            let file = files.get(i).ok_or(Error::Stale)?;
            let field = |k| file.get(k).and_then(Data::as_str).ok_or(Error::Invalid);
            let path = PathBuf::from(field("path")?);
            if path.parent() != Some(root) {
                return Err(Error::Denied);
            }
            let name = field("name")?.to_owned();
            let mut key = format!("other-{i}-{}", files.revision());
            let stamp = files.field(i, "wav_revision");
            if let Some(Data::String(stamp)) = &stamp {
                let object = match old.get(&path).filter(|prev| prev.stamp == *stamp) {
                    Some(prev) => prev.object.clone(),
                    None => ObjectRef::wav("workbench", "cabinet", &files.revision().to_string())?,
                };
                key = object.id.as_str().to_owned();
                next.insert(key.clone(), Row {
                    object,
                    name: name.clone(),
                    path,
                    stamp: stamp.clone(),
                });
            }
            rows.push(Data::map([
                ("name", name.into()),
                ("key", key.into()),
                ("wav", stamp.is_some().into()),
                ("size", field("size_label")?.into()),
            ]));
        }
        *self.rows() = next;
        Ok(Data::map([
            ("files", Data::List(rows)),
            ("total", (files.len() as i64).into()),
        ]))
    }

    pub fn listing(&self, root: &Path, data: &Data) -> Option<Data> {
        let snapshot = match self.project(root, data) {
            Ok(snapshot) => snapshot,
            Err(Error::Busy) => return None,
            Err(_) => {
                // Drop stale offers without forwarding paths or OS errors.
                self.rows().clear();
                Data::map([
                    ("files", Data::List(Vec::new())),
                    ("total", 0_i64.into()),
                    ("unavailable", true.into()),
                ])
            },
        };
        Some(Data::map([("cabinet", snapshot)]))
    }

    pub fn watch(
        self: &Arc<Self>,
        root: PathBuf,
        handle: &Handle,
    ) -> Result<Box<dyn Native>, Error> {
        let catalog = self.clone();
        let ui = handle.clone();
        let settings = Data::map([("start", root.to_str().ok_or(Error::Invalid)?.into())]);
        let bridge = Handle::new(
            "fs",
            handle.dir(),
            settings,
            Arc::new(move |event| {
                if let Event::Published { data, .. } = event {
                    let Some(message) = catalog.listing(&root, &data) else {
                        return;
                    };
                    // A native start can precede the shell. Publish a retained
                    // revision only, then send the listing privately on request.
                    catalog.changed(&ui, Some(message));
                }
            }),
        );
        let mut fs = moonframe_fs::native();
        fs.start(&bridge).map_err(|_| Error::Unavailable)?;
        Ok(fs)
    }
}

impl ShelfOwner for Catalog {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        let row = self.selected(object.id.as_str())?;
        if row.object != *object {
            return Err(Error::Stale);
        }
        Ok(Resolution::Ready(ResolvedObject {
            object: object.clone(),
            description: row.describe_file()?,
            source: Arc::new(row),
        }))
    }
}
