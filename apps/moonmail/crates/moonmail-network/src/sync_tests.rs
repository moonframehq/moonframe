use {
    crate::{RemoteFolder, RemoteMessage, RemoteSnapshot, WriteAccess, sync::*},
    moonmail_core::{MailQuery, MailRepository, MailboxRole},
    moonmail_store::{InventoryKind, SyncCheckpoint},
    std::cell::RefCell,
};

/// A folder whose message 3 has nothing in it.
const WITH_EMPTY: &str = "With an empty one";

type FetchHook = Box<dyn FnMut(&str, u32)>;

struct MultiFolder {
    folders: Vec<(RemoteFolder, u32)>,
    current: String,
    fetched: Vec<(String, u32)>,
    on_fetch: Option<FetchHook>,
}

impl IncomingMail for MultiFolder {
    type Error = std::io::Error;

    fn folders(&mut self) -> std::result::Result<Vec<RemoteFolder>, Self::Error> {
        Ok(self
            .folders
            .iter()
            .map(|(f, _)| RemoteFolder {
                name: f.name.clone(),
                delimiter: f.delimiter.clone(),
                selectable: f.selectable,
                role: f.role,
            })
            .collect())
    }

    fn snapshot(&mut self, folder: &str) -> std::result::Result<RemoteSnapshot, Self::Error> {
        self.current = folder.to_owned();
        let count = self
            .folders
            .iter()
            .find(|(f, _)| f.name == folder)
            .map_or(0, |(_, count)| *count);
        Ok(RemoteSnapshot {
            epoch: 11,
            messages: (1..=count)
                .map(|uid| RemoteMessage {
                    gmail: None,
                    keywords: Vec::new(),
                    uid,
                    seen: false,
                    starred: false,
                    size: 80,
                    received_at: 1_700_000_000 + i64::from(uid),
                })
                .collect(),
        })
    }

    fn scan_changes<S>(
        &mut self,
        folder: &str,
        _previous: Option<SyncCheckpoint>,
        mut sink: impl FnMut(u32, u32, InventoryBatch<'_>) -> std::result::Result<(), S>,
    ) -> std::result::Result<ScanOutcome, ScanError<Self::Error, S>> {
        let snap = self.snapshot(folder).map_err(ScanError::Incoming)?;
        let upper = snap.messages.last().map_or(0, |m| m.uid);
        sink(snap.epoch, upper, InventoryBatch::Metadata(&[])).map_err(ScanError::Sink)?;
        for batch in snap.messages.chunks(1000) {
            sink(snap.epoch, upper, InventoryBatch::Metadata(batch)).map_err(ScanError::Sink)?;
        }
        Ok(ScanOutcome::Complete {
            kind: InventoryKind::Full,
            modseq: Some(42),
        })
    }

    fn fetch(&mut self, uid: u32) -> std::result::Result<Option<Vec<u8>>, Self::Error> {
        let folder = self.current.clone();
        self.fetched.push((folder.clone(), uid));
        if let Some(hook) = &mut self.on_fetch {
            hook(&folder, uid);
        }
        if folder == WITH_EMPTY && uid == 3 {
            return Ok(Some(Vec::new()));
        }
        Ok(Some(
            format!(
                "From: sender@example.org\r\nTo: me@example.com\r\nSubject: {folder} {uid}\r\n\r\nBody {uid}"
            )
            .into_bytes(),
        ))
    }
}

impl RemoteChanges for MultiFolder {
    fn flag(
        &mut self,
        _access: &WriteAccess,
        _: u32,
        _: &str,
        _: bool,
    ) -> std::result::Result<(), Self::Error> {
        Ok(())
    }
}

fn folder(name: &str, role: Option<MailboxRole>) -> RemoteFolder {
    RemoteFolder {
        name: name.into(),
        delimiter: Some("/".into()),
        selectable: true,
        role,
    }
}

#[test]
fn breadth_first_hydrates_every_folder_before_backfilling_large_archives()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let account = Account::fastmail("me@example.com")?;
    let mut server = MultiFolder {
        folders: vec![
            (folder("Archive", Some(MailboxRole::Archive)), 150),
            (folder("INBOX", Some(MailboxRole::Inbox)), 5),
            (folder("cardinalmercier", None), 12),
        ],
        current: String::new(),
        fetched: Vec::new(),
        on_fetch: None,
    };
    synchronize_prioritized(
        &mut server,
        &account,
        &mut SyncStore::direct(&mut archive),
        &blobs,
        |_| {},
        || false,
        || false,
        || None,
        |_| {},
        &mut Pass::all(),
    )?;
    // Stage 1: INBOX (5), newest 100 of Archive, all 12 of cardinalmercier.
    // Stage 2: remaining 50 older messages of Archive.
    let first_cardinal = server
        .fetched
        .iter()
        .position(|(name, _)| name == "cardinalmercier")
        .ok_or("cardinalmercier not fetched")?;
    let last_archive = server
        .fetched
        .iter()
        .rposition(|(name, _)| name == "Archive")
        .ok_or("Archive not fetched")?;
    let archive_before_cardinal = server.fetched[..first_cardinal]
        .iter()
        .filter(|(name, _)| name == "Archive")
        .count();
    assert_eq!(archive_before_cardinal, INITIAL_FOLDER_HYDRATION);
    assert!(
        first_cardinal < last_archive,
        "cardinalmercier must hydrate before Archive finishes backfilling"
    );
    assert_eq!(archive.total()?, 167);
    let cardinal_id = archive.mailbox(&account.email, "cardinalmercier")?;
    assert_eq!(
        archive
            .page(
                &MailQuery {
                    mailbox: Some(cardinal_id),
                    ..Default::default()
                },
                50
            )?
            .rows
            .len(),
        12
    );
    let archive_id = archive.mailbox(&account.email, "Archive")?;
    assert!(
        archive.sync_checkpoint(archive_id)?.is_some(),
        "checkpoint publishes once backfill completes"
    );
    Ok(())
}

#[test]
fn focusing_a_folder_preempts_large_archive_and_completes_selected_folder_first()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let account = Account::fastmail("me@example.com")?;
    let focus = std::rc::Rc::new(RefCell::new(None::<(u64, String)>));
    let triggered = std::rc::Rc::new(std::cell::Cell::new(false));
    let trigger = focus.clone();
    let flag = triggered.clone();
    let mut server = MultiFolder {
        folders: vec![
            (folder("Archive", Some(MailboxRole::Archive)), 150),
            (folder("cardinalmercier", None), 120),
        ],
        current: String::new(),
        fetched: Vec::new(),
        on_fetch: Some(Box::new(move |name, _| {
            if name == "Archive" && !flag.replace(true) {
                *trigger.borrow_mut() = Some((1, "cardinalmercier".into()));
            }
        })),
    };
    let complete = focus.clone();
    synchronize_prioritized(
        &mut server,
        &account,
        &mut SyncStore::direct(&mut archive),
        &blobs,
        |_| {},
        || false,
        || false,
        || focus.borrow().clone(),
        move |generation| {
            let mut guard = complete.borrow_mut();
            if guard.as_ref().is_some_and(|(g, _)| *g == generation) {
                *guard = None;
            }
        },
        &mut Pass::all(),
    )?;
    assert!(
        focus.borrow().is_none(),
        "satisfied focus request must be cleared"
    );
    let first_cardinal = server
        .fetched
        .iter()
        .position(|(name, _)| name == "cardinalmercier")
        .ok_or("cardinalmercier not fetched")?;
    let last_cardinal = server
        .fetched
        .iter()
        .rposition(|(name, _)| name == "cardinalmercier")
        .ok_or("cardinalmercier not fetched")?;
    assert_eq!(
        first_cardinal, 1,
        "Archive yields right after the user clicks cardinalmercier"
    );
    let cardinal_in_window = server.fetched[first_cardinal..=last_cardinal]
        .iter()
        .filter(|(name, _)| name == "cardinalmercier")
        .count();
    assert_eq!(
        cardinal_in_window, 120,
        "focused folder downloads all 120 messages uninterrupted before Archive resumes"
    );
    assert_eq!(archive.total()?, 270);
    Ok(())
}

#[test]
fn completed_focus_request_does_not_override_later_mailbox_schedules()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut archive = Archive::open(dir.path())?;
    let blobs = FileBlobs::new(dir.path());
    let mut account = Account::fastmail("me@example.com")?;
    account.mailbox_schedules.insert("Archive".into(), 0);
    let focus = std::rc::Rc::new(RefCell::new(Some((1_u64, "Archive".to_owned()))));
    let mut server = MultiFolder {
        folders: vec![
            (folder("INBOX", Some(MailboxRole::Inbox)), 1),
            (folder("Archive", Some(MailboxRole::Archive)), 2),
        ],
        current: String::new(),
        fetched: Vec::new(),
        on_fetch: None,
    };
    let mut refreshes = crate::mailbox_schedule::Refreshes::default();
    let complete = focus.clone();
    synchronize_prioritized(
        &mut server,
        &account,
        &mut SyncStore::direct(&mut archive),
        &blobs,
        |_| {},
        || false,
        || false,
        || focus.borrow().clone(),
        move |generation| {
            let mut guard = complete.borrow_mut();
            if guard.as_ref().is_some_and(|(g, _)| *g == generation) {
                *guard = None;
            }
        },
        &mut Pass::scheduled(&mut refreshes, crate::mailbox_schedule::Trigger::Timer, 15),
    )?;
    assert!(focus.borrow().is_none(), "one-time focus is cleared");
    assert!(
        server.fetched.iter().any(|(name, _)| name == "Archive"),
        "explicit focus overrides manual schedule once"
    );
    // Add a new message to Archive and run a later automatic timer pass
    // with no new focus request: Archive's manual schedule (0) must hold.
    server.folders[1].1 = 3;
    server.fetched.clear();
    synchronize_prioritized(
        &mut server,
        &account,
        &mut SyncStore::direct(&mut archive),
        &blobs,
        |_| {},
        || false,
        || false,
        || focus.borrow().clone(),
        |_| {},
        &mut Pass::scheduled(&mut refreshes, crate::mailbox_schedule::Trigger::Timer, 15),
    )?;
    assert!(
        !server.fetched.iter().any(|(name, _)| name == "Archive"),
        "later automatic pass must honor Archive's manual schedule"
    );
    Ok(())
}

#[test]
fn a_message_that_cannot_be_read_is_skipped_and_counted()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let account = Account::fastmail("me@example.com")?;
    for managed in [false, true] {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let writer = moonmail_store::ArchiveWriter::start(dir.path())?;
        let mut store = if managed {
            SyncStore::managed(dir.path(), writer.handle())?
        } else {
            SyncStore::direct(&mut archive)
        };
        let mut server = MultiFolder {
            folders: vec![(folder(WITH_EMPTY, None), 3)],
            current: String::new(),
            fetched: Vec::new(),
            on_fetch: None,
        };
        let result = synchronize_prioritized(
            &mut server,
            &account,
            &mut store,
            &blobs,
            |_| {},
            || false,
            || false,
            || None,
            |_| {},
            &mut Pass::all(),
        );
        assert!(matches!(result, Err(SyncError::Incomplete(1))));
        drop(store);
        drop(archive);
        assert_eq!(Archive::open(dir.path())?.total()?, 2, "managed: {managed}");
    }
    Ok(())
}
