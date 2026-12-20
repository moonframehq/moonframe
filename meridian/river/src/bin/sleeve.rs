//! Trusted nested lab worker. stdin is the supervisor, never an app channel.
// keep-sorted start
#[path = "sleeve/checkpoint.rs"]
mod checkpoint;
#[path = "sleeve/note.rs"]
mod note;
#[path = "sleeve/player.rs"]
mod player;
#[path = "sleeve/studio.rs"]
mod studio;
#[path = "sleeve/surface.rs"]
mod surface;
#[cfg(test)]
#[path = "sleeve/tests.rs"]
mod tests;
#[path = "sleeve/view.rs"]
mod view;
// keep-sorted end

use moonframe_core::Data;
use moonframe_desktop::{ObjectId, TransportCommand, TransportSnapshot};
use serde_json::Value;
use std::{io, path::Path, sync::mpsc, thread};
use surface::{Event, Surface};
use view::App;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn transport(app: &mut App, state: &str, position: &str) {
    app.update(Data::map([
        ("transport", Data::from(state)),
        ("position", Data::from(position)),
    ]));
}

fn sync(app: &mut App, snapshot: TransportSnapshot) {
    let seconds = snapshot.position_frames / u64::from(snapshot.sample_rate);
    transport(
        app,
        snapshot.state.as_str(),
        &format!("00:{seconds:02}  /  00:24"),
    );
}

struct Session {
    dir: std::path::PathBuf,
    art: App,
    studio: App,
    note: note::Note,
    checkpoint_revision: u64,
    // The sleeve remembers a successful drop independently of live mounts.
    recording: Option<ObjectId>,
    document_version: u64,
    edits: u64,
    player: player::Player,
    token: Option<String>,
    hidden: bool,
}

impl Session {
    fn new(root: &Path, dir: &Path, restored: bool) -> Result<Self> {
        let player = player::Player::new()?;
        let (saved, checkpoint_revision, recording) = if restored {
            let state = checkpoint::load(dir, player.recording())?;
            (Some(state.note), state.revision, state.recording)
        } else {
            (None, 0, None)
        };
        let mut session = Self {
            dir: dir.to_owned(),
            art: App::open(root, "artwork")?,
            studio: App::open(root, "studio")?,
            note: note::Note::open(dir, saved)?,
            checkpoint_revision,
            recording,
            document_version: 0,
            edits: 0,
            player,
            token: None,
            hidden: false,
        };
        session
            .studio
            .update(Data::map([("title", Data::from(session.player.title()))]));
        if restored {
            session.art.update(Data::map([
                ("file", Data::from("restored")),
                ("note", Data::String(session.note.text()?)),
            ]));
            if session.recording.is_some() {
                session
                    .art
                    .update(Data::map([("title", Data::from(session.player.title()))]));
                session.input(true, "choose", "")?;
            }
        }
        Ok(session)
    }

    fn artwork_view(&self) -> Result<Value> {
        let mut view = self.art.view()?;
        // The adapter's edit stream is ordered. Distinguish external text
        // changes from acknowledgements of characters already in the entry.
        view["edits"] = self.edits.into();
        view["document_version"] = self.document_version.into();
        Ok(view)
    }

    fn file_action(&mut self, key: &str) -> Result<&'static str> {
        match key {
            "check" => self.note.check(),
            "reload" => {
                self.note.reload()?;
                Ok("saved")
            },
            "copy" => {
                self.note.keep_both()?;
                match checkpoint::save(
                    &self.dir,
                    self.checkpoint_revision,
                    self.note.reference()?,
                    self.recording.clone(),
                ) {
                    Ok(revision) => self.checkpoint_revision = revision,
                    Err(error) => {
                        eprintln!("checkpoint failed: {error}");
                        return Ok("copy only");
                    },
                }
                Ok("saved")
            },
            _ => Err("unknown file action".into()),
        }
    }

    fn input(&mut self, studio: bool, key: &str, value: &str) -> Result<()> {
        if !studio && key == "drop" {
            if self.token.as_deref() != Some(value) {
                println!("declined unmatched drop");
                return Ok(());
            }
            self.player.accept(value)?;
            self.recording = Some(self.player.recording());
            self.art
                .update(Data::map([("title", Data::from(self.player.title()))]));
            self.token = None;
        } else {
            let app = if studio {
                &mut self.studio
            } else {
                &mut self.art
            };
            if !app.dispatch(key, value)? {
                return Ok(());
            }
            match key {
                "choose" => self.token = Some(self.player.prepare()?),
                "cancel" => {
                    self.player.cancel()?;
                    println!("cancel no grant");
                    self.token = Some(self.player.prepare()?);
                },
                "edit" => {
                    let view = self.art.view()?;
                    self.note
                        .edit(view["note"].as_str().ok_or("missing note")?)?;
                    self.edits += 1;
                    return Ok(());
                },
                "check" | "copy" | "reload" => {
                    let file = match self.file_action(key) {
                        Ok(file) => file,
                        Err(error) => {
                            eprintln!("{key} failed: {error}");
                            if key == "copy" {
                                "save failed"
                            } else {
                                "check again"
                            }
                        },
                    };
                    self.document_version += 1;
                    self.art.update(Data::map([
                        ("file", Data::from(file)),
                        ("note", Data::String(self.note.text()?)),
                    ]));
                    return Ok(());
                },
                "pause" => self.player.control(studio, TransportCommand::Pause)?,
                "resume" => self.player.control(studio, TransportCommand::Resume)?,
                "seek" => self.player.control(
                    studio,
                    TransportCommand::Seek {
                        frame: if studio {
                            96000
                        } else {
                            48000
                        },
                    },
                )?,
                "hide" | "show" => {
                    self.hidden = key == "hide";
                    self.player.visible(!self.hidden)?;
                    if self.hidden {
                        transport(&mut self.art, "hidden", "Player hidden");
                    }
                },
                "close" => {
                    self.player.close();
                    transport(&mut self.art, "closed", "Controls in Studio");
                },
                "detach" => self.player.detach()?,
                _ => return Ok(()),
            }
        }
        if let Some(s) = self.player.snapshot(true) {
            sync(&mut self.studio, s);
        }
        if !self.hidden
            && let Some(s) = self.player.snapshot(false)
        {
            sync(&mut self.art, s);
        }
        Ok(())
    }

    fn replacement(&mut self, root: &Path) -> Result<()> {
        self.player.replace()?;
        self.studio = App::open(root, "studio")?;
        self.studio
            .update(Data::map([("title", Data::from(self.player.title()))]));
        self.token = None;
        self.hidden = false;
        transport(&mut self.art, "idle", "Permission required");
        Ok(())
    }
}

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or("requires nested lab root")?;
    let root = Path::new(&root);
    let dir = std::env::current_dir()?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    if !display
        .strip_prefix("wayland-")
        .is_some_and(|suffix| suffix.parse::<u32>().is_ok())
        || std::env::var_os("XDG_RUNTIME_DIR").as_deref() != Some(dir.as_os_str())
        || !dir.starts_with("/tmp")
        || std::env::var_os("WAYLAND_SOCKET").is_some()
    {
        return Err("requires private nested runtime".into());
    }
    let mut session = Session::new(
        root,
        &dir,
        std::env::args().nth(2).as_deref() == Some("restore"),
    )?;
    let (tx, rx) = mpsc::sync_channel(64);
    let supervisor = tx.clone();
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(std::result::Result::ok) {
            if supervisor.send(Event::Supervisor(line)).is_err() {
                return;
            }
        }
        let _ = supervisor.send(Event::Supervisor("quit".into()));
    });
    let mut artwork = Surface::spawn(root, "artwork", tx.clone())?;
    artwork.draw(session.artwork_view()?)?;
    let spawn_studio = || Surface::spawn(root, "studio", tx.clone());
    let mut studio = studio::Studio::default();
    for event in rx {
        let mut exit = None;
        match event {
            Event::Supervisor(key) => match key.as_str() {
                "studio" => studio.start(spawn_studio)?,
                "kill" => studio.kill()?,
                "quit" => break,
                _ => return Err("unknown supervisor command".into()),
            },
            Event::Exit(id) if id == artwork.id() => return Err("artwork lost".into()),
            Event::Exit(id) => exit = Some(id),
            Event::Input(id, line) => {
                let source = studio.owns(id);
                if !source && id != artwork.id() {
                    continue;
                }
                let data: Value = serde_json::from_str(&line)?;
                session.input(
                    source,
                    data["key"].as_str().ok_or("missing key")?,
                    data["value"].as_str().unwrap_or_default(),
                )?;
            },
        }
        studio.present(&mut session, root, exit, spawn_studio)?;
        artwork.draw(session.artwork_view()?)?;
    }
    Ok(())
}
