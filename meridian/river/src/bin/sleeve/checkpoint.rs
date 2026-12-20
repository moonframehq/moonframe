//! Only a note reference and a Cabinet selection survive the lab session.
//! Never persist tickets, runtime targets, grants, commands or sample bytes.
use super::Result;
use moonframe_desktop::{
    Checkpoint, ComponentId, EntryId, HostId, ObjectId, ObjectRef, ProviderId, SessionFile,
    SessionPolicy, ViewEntry, ViewSchema,
};
use std::path::Path;

fn file(dir: &Path) -> Result<SessionFile> {
    let mut policy = SessionPolicy::new();
    policy.allow_provider(HostId::new("artwork")?, ProviderId::new("notes")?);
    policy.allow_view(ViewSchema::new("sleeve", 1)?.anchors())?;
    Ok(SessionFile::new(dir.join("session.json"), policy))
}

fn capture(note: ObjectRef, recording: ObjectId) -> Result<Checkpoint> {
    let mut state = Checkpoint::new();
    let document = EntryId::new("note")?;
    state.add_document(document.clone(), note);
    state.views.push(ViewEntry {
        id: EntryId::new("artwork")?,
        component: ComponentId::new("sleeve")?,
        version: 1,
        document: Some(document),
        anchors: vec![recording.clone()],
        selected: Some(recording),
        position: None,
        state: Default::default(),
    });
    Ok(state)
}

pub fn save(dir: &Path, note: ObjectRef, recording: ObjectId) -> Result<()> {
    file(dir)?.save(0, capture(note, recording)?)?;
    Ok(())
}

pub fn verify(dir: &Path, note: ObjectRef, recording: ObjectId) -> Result<()> {
    let saved = file(dir)?.load()?.ok_or("missing checkpoint")?;
    let expected = capture(note, recording)?;
    if saved.documents != expected.documents || saved.views != expected.views {
        return Err("note or selection changed since checkpoint".into());
    }
    Ok(())
}
