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

pub fn save(dir: &Path, revision: u64, note: ObjectRef, recording: ObjectId) -> Result<u64> {
    Ok(file(dir)?.save(revision, capture(note, recording)?)?)
}

pub fn load(dir: &Path, recording: ObjectId) -> Result<(ObjectRef, u64)> {
    let saved = file(dir)?.load()?.ok_or("missing checkpoint")?;
    let note = saved
        .documents
        .first()
        .ok_or("missing note")?
        .object
        .clone();
    let expected = capture(note.clone(), recording)?;
    if saved.documents != expected.documents
        || saved.views != expected.views
        || saved.providers != expected.providers
        || !saved.placements.is_empty()
    {
        return Err("invalid sleeve checkpoint".into());
    }
    Ok((note, saved.revision()))
}
