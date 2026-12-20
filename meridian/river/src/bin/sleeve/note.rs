use super::Result;
use moonframe_desktop::{
    ConflictChoice, Document, DocumentState, Documents, FileDocuments, HostId, Kind, ObjectId,
    ObjectRef, ProviderId, Revision,
};
use std::{path::Path, sync::Arc};

pub struct Note {
    doc: Document,
    copy: ObjectId,
}
impl Note {
    pub fn open(dir: &Path, restored: bool) -> Result<Self> {
        let storage = Arc::new(FileDocuments::new());
        let copy = ObjectId::new("copy")?;
        let original = ObjectId::new("original")?;
        storage.bind(original.clone(), dir.join("original.txt"));
        storage.bind(copy.clone(), dir.join("copy.txt"));
        let object = ObjectRef {
            origin: HostId::new("artwork")?,
            provider: ProviderId::new("notes")?,
            kind: Kind::text(),
            id: if restored {
                copy.clone()
            } else {
                original
            },
            revision: Revision::new("1")?,
        };
        let owner = Documents::new(
            object.origin.clone(),
            object.provider.clone(),
            object.kind.clone(),
            storage,
            None,
        );
        Ok(Self {
            doc: owner.open(&object)?,
            copy,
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
    pub fn resolve(&self, both: bool) -> Result<()> {
        if both {
            self.doc.save_as(self.copy.clone())?;
        } else {
            let external = self
                .doc
                .snapshot()
                .external
                .ok_or("missing external note")?;
            self.doc.resolve(ConflictChoice::TakeTheirs { external })?;
        }
        Ok(())
    }
}
