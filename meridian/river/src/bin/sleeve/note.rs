use super::Result;
use moonframe_desktop::{
    ConflictChoice, Document, DocumentState, Documents, FileDocuments, HostId, Kind, ObjectId,
    ObjectRef, ProviderId, Revision,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct Note {
    doc: Document,
    storage: Arc<FileDocuments>,
    dir: PathBuf,
    next: u64,
}

fn copy_name(number: u64) -> String {
    if number == 1 {
        "copy".into()
    } else {
        format!("copy-{number}")
    }
}

impl Note {
    pub fn open(dir: &Path, saved: Option<ObjectRef>) -> Result<Self> {
        let storage = Arc::new(FileDocuments::new());
        let owner = Documents::new(
            HostId::new("artwork")?,
            ProviderId::new("notes")?,
            Kind::text(),
            storage.clone(),
            None,
        );
        let restoring = saved.is_some();
        let (object, name, next) = if let Some(object) = saved {
            // Never bind an arbitrary checkpoint string as a path.
            let id = object.id.as_str();
            let number = if id == "copy" {
                1
            } else {
                id.strip_prefix("copy-")
                    .ok_or("unknown copy")?
                    .parse::<u64>()?
            };
            let name = copy_name(number);
            if number == 0 || id != name {
                return Err("invalid copy".into());
            }
            (
                object,
                name,
                number.checked_add(1).ok_or("invalid copy number")?,
            )
        } else {
            (
                ObjectRef {
                    origin: HostId::new("artwork")?,
                    provider: ProviderId::new("notes")?,
                    kind: Kind::text(),
                    id: ObjectId::new("original")?,
                    revision: Revision::new("1")?,
                },
                "original".to_owned(),
                1,
            )
        };
        storage.bind(object.id.clone(), dir.join(format!("{name}.txt")));
        let doc = owner.open(&object)?;
        if restoring && doc.reference().as_ref() != Some(&object) {
            return Err("note changed since checkpoint".into());
        }
        Ok(Self {
            doc,
            storage,
            dir: dir.to_owned(),
            next,
        })
    }
    pub fn reference(&self) -> Result<ObjectRef> {
        self.doc
            .reference()
            .ok_or("note has no saved revision".into())
    }
    pub fn text(&self) -> Result<String> {
        Ok(std::str::from_utf8(&self.doc.content().1)?.to_owned())
    }
    pub fn edit(&self, text: &str) -> Result<()> {
        self.doc
            .edit(self.doc.snapshot().edit, text.as_bytes().to_vec())?;
        Ok(())
    }
    pub fn check(&self) -> Result<&'static str> {
        Ok(if self.doc.refresh()?.state == DocumentState::Conflict {
            "conflict"
        } else {
            "current"
        })
    }
    pub fn keep_both(&mut self) -> Result<()> {
        let name = copy_name(self.next);
        self.next = self.next.checked_add(1).ok_or("no copy numbers left")?;
        let id = ObjectId::new(&name)?;
        let old = self.doc.snapshot().document;
        self.storage
            .bind(id.clone(), self.dir.join(format!("{name}.txt")));
        // save_as uses no-replace creation. Never overwrite an occupied name,
        // even when a file appears after the button is pressed.
        let result = self.doc.save_as(id.clone());
        self.storage.unbind(if result.is_ok() {
            &old
        } else {
            &id
        });
        result?;
        Ok(())
    }
    pub fn reload(&self) -> Result<()> {
        let external = self
            .doc
            .snapshot()
            .external
            .ok_or("missing external note")?;
        self.doc.resolve(ConflictChoice::TakeTheirs { external })?;
        Ok(())
    }
}
