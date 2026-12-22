//! A document and a player restored by a second process, with no window or
//! sound device. Run with
//! `cargo run -p moonframe-desktop --example session_restore`.
//!
//! The first process edits a note, seeks a recording and exits without
//! saving. Each later one is a new process over the same folder.
use {
    moonframe_audio::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, PreviewPlayer,
        encode_wav,
    },
    moonframe_desktop::{
        Availability, Checkpoint, ComponentId, Document, DocumentEntry, Documents, EntryId, Error,
        FieldKind, FileDocuments, FileDrafts, HostId, Kind, ObjectId, ObjectRef, Placement,
        ProviderEntry, ProviderId, RestoreHost, RestoredSession, Revision, SessionFile,
        SessionPolicy, ViewEntry, ViewSchema, ViewValue,
    },
    std::{
        collections::BTreeMap,
        env, fs,
        path::{Path, PathBuf},
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Counts starts instead of making sound.
#[derive(Default)]
struct Speaker(AtomicUsize);

struct Playing(usize);

impl PlaybackStream for Playing {
    fn playhead_frame(&self) -> usize {
        self.0
    }

    fn levels(&self) -> Vec<f32> {
        vec![]
    }

    fn set_looping(&self, _: bool) {}

    fn finished(&self) -> bool {
        false
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}

impl AudioBackend for Speaker {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        vec![]
    }

    fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        Err("a preview never records".into())
    }

    fn start_play(
        &self,
        _: Vec<Vec<f32>>,
        _: u32,
        from: usize,
        _: usize,
        _: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(Playing(from)))
    }
}

struct Host {
    documents: Documents,
    note: Option<Document>,
    player_running: bool,
    position: usize,
    speaker: Speaker,
}

impl RestoreHost for Host {
    fn provider(&mut self, entry: &ProviderEntry) -> Result<(), Error> {
        if entry.provider.as_str() == "audio" && !self.player_running {
            return Err(Error::Unavailable);
        }
        Ok(())
    }

    fn document(&mut self, entry: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error> {
        if entry.object.provider.as_str() == "audio" {
            // Access ended with the process that had it.
            return asked.then(|| entry.object.clone()).ok_or(Error::Denied);
        }
        let document = match self.documents.recover(&entry.object.id)? {
            Some(draft) => draft,
            None => self.documents.open(&entry.object)?,
        };
        let found = document.reference().ok_or(Error::Stale)?;
        self.note = Some(document);
        Ok(found)
    }

    fn view(
        &mut self,
        entry: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        if let Some(ViewValue::Number(frame)) = entry.state.get("position") {
            self.position = usize::try_from(*frame).map_err(|_| Error::Invalid)?;
        }
        let shown = document.map_or("ready", |(available, _)| available.as_str());
        println!("  {}: {shown}", entry.id);
        Ok(())
    }

    fn place(&mut self, _: &Placement) -> Result<(), Error> {
        Ok(())
    }
}

fn reference(provider: &str, kind: Kind) -> Outcome<ObjectRef> {
    Ok(ObjectRef {
        origin: HostId::new("example")?,
        provider: ProviderId::new(provider)?,
        kind,
        id: ObjectId::new(provider)?,
        revision: Revision::new("1")?,
    })
}

fn view(id: &str, component: &str, document: &str) -> Outcome<ViewEntry> {
    Ok(ViewEntry {
        id: EntryId::new(id)?,
        component: ComponentId::new(component)?,
        version: 1,
        document: Some(EntryId::new(document)?),
        anchors: Vec::new(),
        selected: None,
        position: None,
        state: BTreeMap::new(),
    })
}

fn open(dir: &Path) -> Outcome<(SessionFile, Host)> {
    let (origin, notes) = (HostId::new("example")?, ProviderId::new("notes")?);
    let files = Arc::new(FileDocuments::new());
    files.bind(ObjectId::new("notes")?, dir.join("note.md"));
    let drafts = Arc::new(FileDrafts::open(dir.join("drafts"))?);
    let mut policy = SessionPolicy::new();
    policy.allow_provider(origin.clone(), notes.clone());
    policy.allow_provider(origin.clone(), ProviderId::new("audio")?);
    policy.allow_view(ViewSchema::new("note.editor", 1)?)?;
    policy
        .allow_view(ViewSchema::new("player.transport", 1)?.field("position", FieldKind::Number))?;
    Ok((SessionFile::new(dir.join("session.json"), policy), Host {
        documents: Documents::new(origin, notes, Kind::text(), files, Some(drafts)),
        note: None,
        player_running: env::var_os("PLAYER_MISSING").is_none(),
        position: 0,
        speaker: Speaker::default(),
    }))
}

fn write(dir: &Path) -> Outcome {
    let (file, host) = open(dir)?;
    let note = host.documents.open(&reference("notes", Kind::text())?)?;
    note.edit(1, b"not saved yet".to_vec())?;
    note.keep_draft()?;
    let mut session = Checkpoint::new();
    session.add_document(
        EntryId::new("note")?,
        note.reference().ok_or("no reference")?,
    );
    session.add_document(EntryId::new("song")?, reference("audio", Kind::audio())?);
    let mut player = view("player", "player.transport", "song")?;
    player
        .state
        .insert("position".into(), ViewValue::Number(24_000));
    session.views = vec![view("editor", "note.editor", "note")?, player];
    println!("  saved session {}", file.save(0, session)?);
    Ok(())
}

fn read(dir: &Path) -> Outcome {
    let (file, mut host) = open(dir)?;
    let session = file.load()?.ok_or("no session")?;
    let policy = file.policy().clone();
    let mut restored = RestoredSession::restore(session, &policy, &mut host);
    if let Some(note) = &host.note {
        let now = note.snapshot();
        let (_, text) = note.content();
        println!("  note {:?}: {}", now.state, String::from_utf8_lossy(&text));
    }
    if host.speaker.0.load(Ordering::Relaxed) != 0 {
        return Err("restoring must not play".into());
    }
    println!("  silent at frame {}", host.position);
    // What pressing Allow, then Play does.
    if restored.authorize(&EntryId::new("song")?, &mut host)? == Availability::Ready {
        let wav = encode_wav(&[vec![0.; 48_000]], 48_000, BitDepth::Pcm16)?;
        let mut player =
            PreviewPlayer::start_owned(&host.speaker, wav).map_err(|error| format!("{error:?}"))?;
        player
            .seek(&host.speaker, host.position)
            .map_err(|error| format!("{error:?}"))?;
        println!("  played from {} after asking", player.playhead_frame());
    }
    Ok(())
}

fn child(role: &str, dir: &Path, player: bool) -> Outcome {
    let mut command = Command::new(env::current_exe()?);
    command.arg(role).arg(dir);
    if !player {
        command.env("PLAYER_MISSING", "1");
    }
    if !command.status()?.success() {
        return Err(format!("{role} failed").into());
    }
    Ok(())
}

fn main() -> Outcome {
    let mut args = env::args_os().skip(1);
    if let (Some(role), Some(dir)) = (args.next(), args.next()) {
        let dir = PathBuf::from(dir);
        return if role == "write" {
            write(&dir)
        } else {
            read(&dir)
        };
    }
    let dir = tempfile::tempdir()?;
    let note = dir.path().join("note.md");
    fs::write(&note, "saved before")?;
    println!("First launch");
    child("write", dir.path(), true)?;
    println!("Restart");
    child("read", dir.path(), true)?;
    println!("Restart after another app changed the note, without the player");
    fs::write(&note, "changed elsewhere")?;
    child("read", dir.path(), false)?;
    println!("Restart after the note was deleted");
    fs::remove_file(&note)?;
    child("read", dir.path(), true)
}
