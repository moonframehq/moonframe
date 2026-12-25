//! A session that comes back: a note, a recording, then Cabinet's tabs.
//! Run with cargo run -p moonframe-app --example desktop_session --no-default-features --features gpui,desktop.
//! Set MOONFRAME_SESSION_CABINET=1 for Cabinet, and MOONFRAME_SESSION_DIR to keep it elsewhere.
//! Quit and run it again to restore. Sound plays only after Allow and Play.

#[path = "desktop_session/storage.rs"]
mod storage;

#[cfg(not(feature = "rune"))]
use moonframe::Moonframe;
#[cfg(feature = "rune")]
use moonframe_rune::Moonframe;
use {
    moonframe_audio::{BitDepth, PreviewPlayer, SystemBackend, encode_wav},
    moonframe_core::{Data, SHELL},
    moonframe_desktop::{
        Documents, DraftStore, EntryId, Error, FieldKind, FileDocuments, FileDrafts, HostId, Kind,
        ObjectId, ObjectRef, ProviderId, Revision, SessionFile, SessionPolicy, ViewSchema,
    },
    moonframe_providers::{
        Handle, Native,
        desktop::session::{DesktopSessionHost, SessionSource},
    },
    std::{
        env, io,
        path::{Path, PathBuf},
        process::ExitCode,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    },
};

const ORIGIN: &str = "desktop-session";
const RATE: u32 = 48_000;

/// A recording made in memory. Allowed until the app quits, never kept.
#[derive(Default)]
struct Recording(AtomicBool);

impl Recording {
    fn bytes() -> Result<Vec<u8>, String> {
        let samples = (0..RATE * 30)
            .map(|frame| {
                let time = f64::from(frame) / f64::from(RATE);
                (0.08 * (time * 220. * std::f64::consts::TAU).sin()) as f32
            })
            .collect();
        encode_wav(&[samples], RATE, BitDepth::Pcm16)
    }
}

impl SessionSource for Recording {
    fn reopen(&self, object: &ObjectRef, asked: bool) -> Result<ObjectRef, Error> {
        if asked {
            self.0.store(true, Ordering::Release);
        }
        if self.0.load(Ordering::Acquire) {
            Ok(object.clone())
        } else {
            Err(Error::Denied)
        }
    }
}

/// Plays the recording when a person presses Play, from where the session
/// left it. The session host has no way to call this.
struct Player {
    recording: Arc<Recording>,
    playing: Option<PreviewPlayer>,
    last: Option<(bool, usize)>,
}

impl Player {
    fn publish(&mut self, handle: &Handle, position: usize) {
        let playing = self.playing.as_ref().is_some_and(PreviewPlayer::is_playing);
        if self.last.replace((playing, position)) != Some((playing, position)) {
            handle.publish(Data::map([
                ("playing", playing.into()),
                ("position", (position as i64).into()),
                ("duration", i64::from(RATE * 30).into()),
            ]));
        }
    }

    fn play(&mut self, from: usize) -> Result<(), String> {
        if !self.recording.0.load(Ordering::Acquire) {
            return Err("allow the recording first".into());
        }
        let failed = |_| "cannot play here".to_owned();
        if self.playing.is_none() {
            let mut player =
                PreviewPlayer::start_owned(&SystemBackend, Recording::bytes()?).map_err(failed)?;
            player.pause();
            self.playing = Some(player);
        }
        let Some(player) = &mut self.playing else {
            return Ok(());
        };
        player.seek(&SystemBackend, from).map_err(failed)?;
        player.resume(&SystemBackend).map_err(failed)
    }
}

impl Native for Player {
    fn start(&mut self, handle: &Handle) -> Result<(), String> {
        handle.publish(Data::map([
            ("playing", false.into()),
            ("duration", i64::from(RATE * 30).into()),
        ]));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        self.playing.as_ref().is_some_and(PreviewPlayer::is_playing)
    }

    fn tick(&mut self, handle: &Handle) {
        let Some(player) = &self.playing else {
            return;
        };
        let position = player.playhead_frame();
        if player.finished().unwrap_or(true) {
            self.playing = None;
        }
        self.publish(handle, position);
    }

    fn receive(&mut self, handle: &Handle, from: &str, message: Data) {
        if from != SHELL {
            return;
        }
        let frame = |name| {
            message
                .get(name)
                .and_then(Data::as_f64)
                .map(|frame| frame.clamp(0., f64::from(RATE * 30 - 1)) as usize)
        };
        let done = if let Some(from) = frame("play") {
            self.play(from).map(|()| from)
        } else if let Some(at) = frame("seek") {
            match &mut self.playing {
                Some(player) => player
                    .seek(&SystemBackend, at)
                    .map(|()| at)
                    .map_err(|_| "cannot seek".into()),
                None => Ok(at),
            }
        } else if let (Some(at), Some(player)) = (frame("pause"), &mut self.playing) {
            player.pause();
            let _ = at;
            Ok(player.playhead_frame())
        } else {
            return;
        };
        match done {
            Ok(position) => self.publish(handle, position),
            Err(problem) => handle.fail(problem),
        }
    }
}

/// The app's folder with the providers only this host has. The same profile
/// still opens elsewhere without them.
fn app_dir(data: &Path, app: &str, natives: &[&str]) -> io::Result<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let shipped = repo.join("apps").join(app);
    let source = if shipped.is_dir() {
        shipped
    } else {
        repo.join("examples").join(app)
    };
    storage::stage(&source, data, app, natives)
}

fn object(provider: &str, kind: Kind) -> Result<ObjectRef, Error> {
    Ok(ObjectRef {
        origin: HostId::new(ORIGIN)?,
        provider: ProviderId::new(provider)?,
        kind,
        id: ObjectId::new(provider)?,
        revision: Revision::new("1")?,
    })
}

fn notes(data: &Path) -> Result<Moonframe, Box<dyn std::error::Error>> {
    let note = data.join("Session notes.md");
    let session = data.join("session.json");
    storage::seed(&session, &note, b"Change me, then quit without saving.\n")?;
    let (origin, notes, audio) = (
        HostId::new(ORIGIN)?,
        ProviderId::new("notes")?,
        ProviderId::new("audio")?,
    );
    let files = Arc::new(FileDocuments::new());
    files.bind(ObjectId::new("notes")?, &note);
    // Save a Copy always picks this name here. A real host opens a save
    // panel and binds what the person chose.
    files.bind(ObjectId::new("copy")?, data.join("Session notes copy.md"));
    let drafts: Arc<dyn DraftStore> = Arc::new(FileDrafts::open(data.join("drafts"))?);
    let documents = Documents::new(
        origin.clone(),
        notes.clone(),
        Kind::text(),
        files,
        Some(drafts),
    );
    let mut policy = SessionPolicy::new();
    policy.allow_provider(origin.clone(), notes.clone());
    policy.allow_provider(origin.clone(), audio.clone());
    policy.allow_view(ViewSchema::new("note.editor", 1)?)?;
    policy
        .allow_view(ViewSchema::new("player.transport", 1)?.field("position", FieldKind::Number))?;
    let recording = Arc::new(Recording::default());
    let host = DesktopSessionHost::new(SessionFile::new(session, policy))
        .with_object(EntryId::new("note")?, object("notes", Kind::text())?)
        .with_object(EntryId::new("song")?, object("audio", Kind::audio())?)
        .with_documents(origin.clone(), notes, documents)
        .with_source(origin, audio, recording.clone())
        .with_save_target(Arc::new(|_| ObjectId::new("copy").ok()));
    Ok(Moonframe::new("desktop-session")
        .title("Desktop Session")
        .app_id("dev.moonframe.desktop-session")
        .app_dir(app_dir(data, "desktop-session", &[
            "desktop_session",
            "session_player",
        ])?)
        .native("desktop_session", move || host.provider(SHELL))
        .native("session_player", move || Player {
            recording: recording.clone(),
            playing: None,
            last: None,
        }))
}

fn cabinet(data: &Path) -> Result<Moonframe, Box<dyn std::error::Error>> {
    let mut policy = SessionPolicy::new();
    policy.allow_view(ViewSchema::new("cabinet.tabs", 1)?.anchors())?;
    let host = DesktopSessionHost::new(SessionFile::new(data.join("cabinet.json"), policy));
    Ok(Moonframe::new("desktop-session-cabinet")
        .title("Cabinet")
        .app_id("dev.moonframe.desktop-session-cabinet")
        .app_dir(app_dir(data, "cabinet", &["desktop_session"])?)
        .native("desktop_session", move || host.provider("tabs")))
}

fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
    // The app itself reads the command line.
    let data = storage::default_folder(env::var_os("MOONFRAME_SESSION_DIR"))?;
    let data = storage::private_folder(&data)?;
    println!("Session in {}", data.display());
    let app = if env::var_os("MOONFRAME_SESSION_CABINET").is_some_and(|on| on == "1") {
        cabinet(&data)?
    } else {
        notes(&data)?
    };
    Ok(app.run())
}
