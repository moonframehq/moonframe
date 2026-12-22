//! A real Cabinet directory across three provider lifetimes. A checkpoint
//! remembers which item was selected but owns neither a grant nor a draft.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        Checkpoint, CollectionAccess, CollectionAnchor, CollectionClient, CollectionQuery,
        CollectionRegistry, CollectionScope, CollectionState, DocumentHistory, Documents, EntryId,
        Error, FileDocuments, HostId, InstanceId, Kind, ProviderEntry, ProviderId, SessionFile,
        SessionPolicy, ViewEntry, ViewSchema,
    },
    moonframe_fs::FolderCollections,
    moonframe_providers::{Event, Handle, from_json},
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

fn with_cabinet<T>(
    dir: &Path,
    run: impl FnOnce(&CollectionClient, CollectionScope, CollectionState) -> T,
) -> T {
    let registry = CollectionRegistry::new();
    let folders = FolderCollections::register(
        &registry,
        HostId::new("cabinet").unwrap(),
        ProviderId::new("fs").unwrap(),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = Handle::new(
        "fs",
        dir,
        from_json(&serde_json::json!({"start":dir})).unwrap(),
        Arc::new(move |event| {
            if matches!(event, Event::Published { .. }) {
                let _ = tx.send(());
            }
        }),
    );
    let cache = tempfile::tempdir().unwrap();
    let mut fs = moonframe_fs::with_collections(
        cache.path().into(),
        None,
        None,
        Default::default(),
        folders.clone(),
    );
    fs.start(&handle).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let scope = loop {
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if let Some(scope) = folders.current() {
            break scope;
        }
    };
    let client = registry.client();
    let query = CollectionQuery::all(scope.clone());
    assert_eq!(client.open(query.clone()).unwrap_err(), Error::Denied);
    let _grant = registry
        .grant(&client, scope.clone(), CollectionAccess::default())
        .unwrap();
    let listing = client.open(query).unwrap();
    run(&client, scope, listing)
}

#[test]
fn restart_after_edit_recovers_selection_but_never_replays_the_old_offset() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let takes = root.join("takes");
    fs::create_dir(&takes).unwrap();
    let track = takes.join("Pacific.wav");
    fs::write(&track, b"original").unwrap();
    let selection = with_cabinet(&takes, |client, scope, list| {
        let page = client.page(&list.handle, list.revision, 0, 1).unwrap();
        assert_eq!(page.items[0].label, "Pacific.wav");
        CollectionAnchor::new(scope, page.items[0].id.clone(), 0)
    });
    let notes = Arc::new(FileDocuments::new());
    let docs = Documents::new(
        HostId::random(),
        ProviderId::random(),
        Kind::text(),
        notes.clone(),
        None,
    );
    let draft = docs.create().unwrap();
    notes.bind(draft.snapshot().document, root.join("sleeve.txt"));
    let edits = DocumentHistory::new(InstanceId::random(), draft.clone());
    let first = edits
        .edit(draft.snapshot().edit, b"album credits".to_vec())
        .unwrap();
    draft.save(None).unwrap();
    let later = edits
        .edit(first.edit, b"private scratch".to_vec())
        .unwrap()
        .receipt
        .unwrap();
    let checked = edits.history().check(&later).unwrap();
    edits.history().undo(&later, &checked.revision).unwrap();
    assert_eq!(draft.content().1.as_slice(), b"album credits");

    let mut policy = SessionPolicy::new();
    let mut checkpoint = Checkpoint::new();
    let document = EntryId::random();
    checkpoint.add_document(document.clone(), draft.reference().unwrap());
    checkpoint.providers.push(ProviderEntry {
        origin: selection.scope.origin.clone(),
        provider: selection.scope.provider.clone(),
    });
    for provider in &checkpoint.providers {
        policy.allow_provider(provider.origin.clone(), provider.provider.clone());
    }
    let schema = ViewSchema::new("sleeve", 1).unwrap();
    checkpoint.views.push(ViewEntry {
        id: EntryId::random(),
        component: schema.component.clone(),
        version: 1,
        document: Some(document),
        anchors: vec![],
        selected: None,
        position: Some(selection),
        state: Default::default(),
    });
    policy.allow_view(schema.anchors()).unwrap();
    let path = root.join("session.json");
    let session = SessionFile::new(&path, policy);
    session.save(0, checkpoint).unwrap();
    draft.close(true).unwrap();
    drop(edits);
    let wire = fs::read_to_string(path).unwrap();
    for private in [
        "album credits",
        "private scratch",
        "Pacific.wav",
        &later.operation().to_string(),
    ] {
        assert!(!wire.contains(private));
    }
    fs::write(takes.join("Atlantic.wav"), b"another").unwrap();
    let restored = session.load().unwrap().unwrap();
    // On filesystems without a creation time a listing is still readable,
    // but neither the folder nor its entries can be identified after restart.
    let persistent = [&takes, &track].iter().all(|path| {
        fs::metadata(path)
            .unwrap()
            .created()
            .is_ok_and(|time| time > std::time::UNIX_EPOCH)
    });
    let selected = |client: &CollectionClient, scope: CollectionScope, list: CollectionState| {
        let view = &restored.views[0];
        let found = view.seek_selection(client, &list);
        if scope != view.position.as_ref().unwrap().scope {
            assert!(!persistent);
            assert_eq!(found, Err(Error::Invalid));
            return None;
        }
        found.unwrap()
    };
    assert_eq!(with_cabinet(&takes, selected), persistent.then_some(1));
    fs::rename(&track, root.join("archived.wav")).unwrap();
    fs::write(track, b"replacement").unwrap();
    assert_eq!(with_cabinet(&takes, selected), None);
}
