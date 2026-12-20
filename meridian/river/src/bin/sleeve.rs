//! Trusted nested lab worker. stdin is the supervisor, never an app channel.
// keep-sorted start
#[path = "sleeve/checkpoint.rs"]
mod checkpoint;
#[path = "sleeve/note.rs"]
mod note;
#[path = "sleeve/player.rs"]
mod player;
#[path = "sleeve/surface.rs"]
mod surface;
#[path = "sleeve/view.rs"]
mod view;
// keep-sorted end

use moonframe_core::Data;
use moonframe_desktop::{TransportCommand, TransportSnapshot};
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
    player: player::Player,
    token: Option<String>,
    hidden: bool,
}

impl Session {
    fn new(root: &Path, dir: &Path, restored: bool) -> Result<Self> {
        let mut session = Self {
            dir: dir.to_owned(),
            art: App::open(root, "artwork")?,
            studio: App::open(root, "studio")?,
            note: note::Note::open(dir, restored)?,
            player: player::Player::new()?,
            token: None,
            hidden: false,
        };
        session
            .studio
            .update(Data::map([("title", Data::from(session.player.title()))]));
        if restored {
            checkpoint::verify(dir, session.note.reference()?, session.player.recording())?;
            session.art.update(Data::map([
                ("file", Data::from("restored")),
                ("note", Data::String(session.note.text()?)),
                ("title", Data::from(session.player.title())),
            ]));
            session.input(true, "choose", "")?;
        }
        Ok(session)
    }

    fn input(&mut self, studio: bool, key: &str, value: &str) -> Result<()> {
        if !studio && key == "drop" {
            if self.token.as_deref() != Some(value) {
                println!("declined unmatched drop");
                return Ok(());
            }
            self.player.accept(value)?;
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
                    return Ok(());
                },
                "check" | "copy" | "reload" => {
                    let file = if key == "check" {
                        self.note.check()?
                    } else {
                        self.note.resolve(key == "copy")?;
                        if key == "copy" && self.player.snapshot(true).is_some() {
                            checkpoint::save(
                                &self.dir,
                                self.note.reference()?,
                                self.player.recording(),
                            )?;
                        }
                        "saved"
                    };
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
    artwork.draw(session.art.view()?)?;
    let mut studio: Option<Surface> = None;
    let mut replaced = false;
    for event in rx {
        match event {
            Event::Supervisor(key) => match key.as_str() {
                "studio" if studio.is_none() => {
                    studio = Some(Surface::spawn(root, "studio", tx.clone())?)
                },
                "kill" => studio.as_mut().ok_or("no Studio")?.kill()?,
                "quit" => break,
                _ => return Err("unknown supervisor command".into()),
            },
            Event::Exit(_) if replaced => return Err("replacement lost".into()),
            Event::Exit(pid) => {
                replaced = true;
                let dead = studio
                    .take()
                    .filter(|s| s.id() == pid)
                    .ok_or("artwork lost")?;
                drop(dead);
                session.replacement(root)?;
                studio = Some(Surface::spawn(root, "studio", tx.clone())?);
            },
            Event::Input(pid, line) => {
                let data: Value = serde_json::from_str(&line)?;
                let source = studio.as_ref().is_some_and(|s| s.id() == pid);
                if !source && pid != artwork.id() {
                    continue;
                }
                session.input(
                    source,
                    data["key"].as_str().ok_or("missing key")?,
                    data["value"].as_str().unwrap_or_default(),
                )?;
            },
        }
        artwork.draw(session.art.view()?)?;
        if let Some(surface) = &mut studio {
            let mut view = session.studio.view()?;
            view["ticket"] = serde_json::json!(session.token);
            surface.draw(view)?;
        }
    }
    Ok(())
}

#[test]
fn sleeve_workflow() -> Result<()> {
    use std::fs;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root
        .join("target")
        .join(moonframe_desktop::RequestId::random().as_str());
    fs::create_dir_all(&dir)?;
    let original = dir.join("original.txt");
    fs::write(&original, "")?;
    let mut s = Session::new(root, &dir, false)?;
    s.input(false, "edit", "sea")?;
    s.input(true, "choose", "")?;
    let old = s.token.clone().ok_or("no ticket")?;
    s.input(true, "cancel", "")?;
    s.input(false, "drop", &old)?;
    assert!(s.player.snapshot(true).is_none());
    let current = s.token.clone().ok_or("no fresh ticket")?;
    s.input(false, "drop", &current)?;
    assert_eq!(s.art.view()?["text"][1], "Tidal Light");
    s.input(false, "pause", "")?;
    s.input(true, "seek", "")?;
    s.input(false, "preview", "")?;
    s.input(false, "approve", "")?;
    s.input(false, "seek", "")?;
    s.input(false, "edit", "sea glass")?;
    s.input(false, "undo", "")?;
    let after = s.art.view()?;
    assert_eq!(after["text"][2], "original");
    assert_eq!(after["text"][3], "00:06  /  00:24");
    assert_eq!(after["note"], "sea glass");
    s.input(false, "hide", "")?;
    let hidden = s.art.view()?;
    s.input(true, "resume", "")?;
    s.input(true, "seek", "")?;
    assert_eq!(s.art.view()?, hidden);
    s.input(false, "show", "")?;
    assert_eq!(s.art.view()?["text"][3], "00:12  /  00:24");
    fs::write(&original, "outside")?;
    s.input(false, "check", "")?;
    assert_eq!(s.art.view()?["text"][4], "conflict");
    s.input(false, "copy", "")?;
    assert_eq!(fs::read_to_string(&original)?, "outside");
    assert_eq!(fs::read_to_string(dir.join("copy.txt"))?, "sea glass");
    s.replacement(root)?;
    s.input(false, "drop", &current)?;
    assert!(s.player.snapshot(false).is_none());
    drop(s);
    let fresh = Session::new(root, &dir, true)?;
    assert_eq!(fresh.art.view()?["note"], "sea glass");
    assert_ne!(fresh.token, Some(current));
    assert!(fresh.player.snapshot(true).is_none());
    drop(fresh);
    fs::remove_dir_all(dir)?;
    Ok(())
}
