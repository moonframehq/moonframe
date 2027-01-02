//! What no folder holds goes for good, and nothing else with it.
use {
    moonmail_core::{BlobStore, MailRepository, MessageId},
    moonmail_mime::StalwartParser,
    moonmail_store::{Archive, FileBlobs, IncomingMessage},
    std::{fs, path::Path},
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const ME: &str = "me@example.org";

struct Fixture {
    dir: tempfile::TempDir,
    archive: Archive,
    blobs: FileBlobs,
    mailbox: i64,
}

impl Fixture {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let archive = Archive::open(dir.path())?;
        archive.delete_securely()?;
        let mailbox = archive.mailbox(ME, "INBOX")?;
        Ok(Self {
            blobs: FileBlobs::new(dir.path()),
            dir,
            archive,
            mailbox,
        })
    }

    fn add(&mut self, uid: u32, raw: &str) -> Result<MessageId> {
        Ok(self.archive.ingest(
            &StalwartParser::default(),
            &self.blobs,
            IncomingMessage {
                account: ME,
                mailbox: self.mailbox,
                origin: &format!("1:{uid}"),
                epoch: 1,
                uid: Some(uid),
                seen: true,
                starred: false,
                received_at: i64::from(uid),
                raw: raw.as_bytes(),
            },
        )?)
    }

    /// The server has these left.
    fn left(&mut self, uids: &[u32]) -> Result {
        let flags: Vec<_> = uids.iter().map(|uid| (*uid, true, false)).collect();
        self.archive.reconcile(self.mailbox, 1, &flags)?;
        Ok(())
    }
}

fn mail(id: &str, references: &str, word: &str) -> String {
    format!(
        "From: {word} <{word}@example.org>\r\nTo: {ME}\r\nCc: cc-{word}@example.org\r\nSubject: About {word}\r\nMessage-ID: <{id}>\r\n{references}List-Id: <list-{word}.example.org>\r\nList-Unsubscribe: <https://{word}.example.org/leave>\r\n\r\nThe {word} is here.\r\n"
    )
}

/// Whether a file of the archive has `word`, in whatever case.
fn holds(folder: &Path, word: &str) -> Result<bool> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let held = if path.is_dir() {
            holds(&path, word)?
        } else {
            let bytes = fs::read(&path)?.to_ascii_lowercase();
            bytes.windows(word.len()).any(|at| at == word.as_bytes())
        };
        if held {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn a_purged_message_leaves_no_word_and_its_number_is_not_used_again() -> Result {
    let mut f = Fixture::new()?;
    let kept = f.add(1, &mail("kept@x", "", "heron"))?;
    let gone = f.add(
        2,
        &mail("pelican@x", "References: <osprey@x>\r\n", "pelican"),
    )?;
    assert!(f.archive.gone_messages(10)?.is_empty());
    f.left(&[1])?;
    assert_eq!((f.archive.total()?, f.archive.live_total()?), (2, 1));

    let found = f.archive.gone_messages(10)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, gone);
    assert!(!f.archive.blob_in_use(&found[0].blob)?);
    assert!(f.blobs.remove(&found[0].blob)? && !f.blobs.remove(&found[0].blob)?);
    // One that a folder holds stays, even when asked for.
    f.archive.purge_messages(&[gone, kept])?;
    assert!(f.archive.gone_messages(10)?.is_empty());
    f.archive.wal_checkpoint_truncate()?;
    assert!(!holds(f.dir.path(), "pelican")? && !holds(f.dir.path(), "osprey")?);
    assert!(holds(f.dir.path(), "heron")?);
    assert!(f.archive.detail(kept)?.text.contains("heron"));

    // Put back on the server, it is a new message.
    let back = f.add(3, &mail("pelican@x", "", "pelican"))?;
    assert!(back != gone && back != kept);
    assert!(f.archive.detail(back)?.text.contains("pelican"));
    drop(f.archive);
    let archive = Archive::open(f.dir.path())?;
    assert_eq!(archive.live_total()?, 2);
    Ok(())
}

#[test]
fn who_waited_for_an_answer_goes_with_the_message() -> Result {
    let mut f = Fixture::new()?;
    let gone = f.add(
        1,
        &format!("From: pelican@example.org\r\nTo: {ME}\r\nSubject: Lunch?\r\n\r\nWell?\r\n"),
    )?;
    let waiting = |f: &Fixture| -> Result<i64> {
        let db = rusqlite::Connection::open(f.dir.path().join("archive.sqlite3"))?;
        let sql = "SELECT COUNT(*) FROM reply_threads WHERE counterparty LIKE 'pelican%'";
        Ok(db.query_row(sql, [], |row| row.get(0))?)
    };
    assert_eq!(waiting(&f)?, 1);
    f.left(&[])?;
    f.archive.purge_messages(&[gone])?;
    assert_eq!(waiting(&f)?, 0);
    f.archive.reply_zero_sync_dirty()?;
    assert_eq!(waiting(&f)?, 0);
    Ok(())
}

#[test]
fn a_conversation_that_only_a_purged_message_tied_comes_apart() -> Result {
    let mut f = Fixture::new()?;
    let first = f.add(1, &mail("a@x", "", "one"))?;
    let second = f.add(2, &mail("b@x", "", "two"))?;
    let tie = f.add(3, &mail("c@x", "References: <a@x> <b@x>\r\n", "three"))?;
    let answer = f.add(4, &mail("d@x", "References: <a@x>\r\n", "four"))?;
    let of = |archive: &Archive, id| -> Result<Vec<u64>> {
        let mut ids: Vec<_> = archive.thread(id, 10)?.iter().map(|row| row.id.0).collect();
        ids.sort_unstable();
        Ok(ids)
    };
    assert_eq!(of(&f.archive, second)?.len(), 4);
    f.left(&[1, 2, 4])?;
    f.archive.purge_messages(&[tie])?;
    assert_eq!(of(&f.archive, first)?, [first.0, answer.0]);
    assert_eq!(of(&f.archive, second)?, [second.0]);
    Ok(())
}

#[test]
fn an_original_that_another_message_has_is_in_use() -> Result {
    let mut f = Fixture::new()?;
    let raw = mail("same@x", "", "twin");
    f.add(1, &raw)?;
    f.add(2, &raw)?;
    f.left(&[1])?;
    let hash = f.blobs.put(raw.as_bytes())?;
    assert!(f.archive.blob_in_use(&hash)?);
    f.left(&[])?;
    assert!(!f.archive.blob_in_use(&hash)?);
    Ok(())
}
