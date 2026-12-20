//! Each registration owns its checkpoint. Private notes are separate drafts.
//! All I/O runs on the native provider worker, never during view or audio ticks.
use {
    super::{
        ART, Data, Desk, Error, Point, Rect, SOUND, ScreenId, WindowId, int, shelf::Tray, sound,
    },
    moonframe_desktop::{
        AppId, AppIdentity, AppSessions, Availability, Checkpoint, ComponentId, DocumentEntry,
        Draft, DraftStore, EntryId, FieldKind, FileDrafts, Frame, ObjectId, ObjectRef, Placement,
        ProviderEntry, RestoreHost, SessionDisplay, SessionFile, SessionPolicy, ViewEntry,
        ViewSchema, ViewValue, WindowState,
    },
    std::{
        path::Path,
        sync::mpsc::{Sender, channel},
    },
};

const MAX_NOTE: usize = 64 * 1024;

#[derive(Default)]
pub(super) struct Project {
    artwork: Option<Owner>,
    studio: Option<Owner>,
    pub(super) print: i32,
    pub(super) zoom: bool,
    press: Option<String>,
    log: Option<String>,
}

struct Owner {
    app: AppId,
    sessions: AppSessions,
    revision: u64,
    drafts: FileDrafts,
}

// RestoreHost accepts only the three window IDs belonging to this screen.
// No saved provider or document may ask for access, even in an edited file.
struct Windows {
    screen: ScreenId,
    placed: Sender<(WindowId, Frame)>,
}

fn windows(screen: ScreenId) -> std::ops::RangeInclusive<u64> {
    if screen == ART {
        1..=3
    } else {
        4..=6
    }
}

fn window(screen: ScreenId, id: &EntryId) -> Result<WindowId, Error> {
    windows(screen)
        .find(|i| format!("panel-{i}") == id.as_str())
        .map(WindowId)
        .ok_or(Error::Invalid)
}

impl RestoreHost for Windows {
    fn provider(&mut self, _: &ProviderEntry) -> Result<(), Error> {
        Err(Error::Denied)
    }

    fn document(&mut self, _: &DocumentEntry, _: bool) -> Result<ObjectRef, Error> {
        Err(Error::Denied)
    }

    fn view(
        &mut self,
        view: &ViewEntry,
        doc: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        window(self.screen, &view.id)?;
        if doc.is_some() {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn place(&mut self, p: &Placement) -> Result<(), Error> {
        self.placed
            .send((window(self.screen, &p.view)?, p.frame))
            .map_err(|_| Error::Unavailable)
    }
}

fn frame(r: Rect) -> Frame {
    Frame {
        x: r.x as f32,
        y: r.y as f32,
        width: r.width as f32,
        height: r.height as f32,
    }
}

fn checkpoint(desk: &Desk, screen: ScreenId, app: &AppId) -> Result<Checkpoint, Error> {
    let mut saved = Checkpoint::new();
    let defaults = desk.frames();
    for i in windows(screen) {
        let id = EntryId::new(format!("panel-{i}"))?;
        let mut view = ViewEntry {
            id: id.clone(),
            component: ComponentId::new(app.as_str())?,
            version: 1,
            document: None,
            anchors: vec![],
            selected: None,
            position: None,
            state: Default::default(),
        };
        if i == 1 {
            view.state.insert(
                "proof".into(),
                ViewValue::Number(desk.project.print.max(1) as u64),
            );
            view.state
                .insert("zoom".into(), ViewValue::Flag(desk.project.zoom));
            view.state.insert(
                "split".into(),
                ViewValue::Flag(desk.layout.dragging() && !desk.pulling),
            );
            view.state.insert(
                "art".into(),
                ViewValue::Flag(desk.layout.front() == Some(ART)),
            );
        } else if i == 5 {
            view.state.insert(
                "clip".into(),
                ViewValue::Choice(sound::NAMES[desk.sound.track()].into()),
            );
        }
        saved.views.push(view);
        let mut rect = desk.layout.window_rect(WindowId(i)).ok_or(Error::Invalid)?;
        if i == 3
            && let Some(home) = desk.note_home
        {
            rect.x = home.x;
            rect.y = home.y;
        }
        // Leave untouched panels responsive to the next viewport.
        if rect == defaults[i as usize - 1].2 {
            continue;
        }
        saved.placements.push(Placement {
            view: id,
            state: WindowState::Windowed,
            frame: frame(rect),
            display: None,
            screen: Some(frame(desk.layout.output())),
        });
    }
    Ok(saved)
}

impl Owner {
    fn open(desk: &mut Desk, dir: &Path, screen: ScreenId, apply: bool) -> Result<Self, Error> {
        let tray = desk.tray.as_ref().ok_or(Error::Unavailable)?;
        let (app, instance) = tray.identity(screen)?;
        let name = app.as_str();
        let mut policy = SessionPolicy::new();
        let schema = ViewSchema::new(name, 1)?;
        policy.allow_view(if screen == ART {
            schema
                .field("proof", FieldKind::Number)
                .field("zoom", FieldKind::Flag)
                .field("split", FieldKind::Flag)
                .field("art", FieldKind::Flag)
        } else {
            schema.field(
                "clip",
                FieldKind::Choice(sound::NAMES.iter().map(|s| s.to_string()).collect()),
            )
        })?;
        let drafts = FileDrafts::open(dir.join(format!("{name}-drafts")))?;
        let mut sessions = AppSessions::default();
        let (placed, positions) = channel();
        sessions.bind(
            tray.runtime(),
            app.clone(),
            AppIdentity::TrustedChild,
            instance,
            SessionFile::new(dir.join(format!("{name}.json")), policy),
            Windows { screen, placed },
        )?;
        let bounds = frame(desk.layout.output());
        let revision = sessions
            .restore(tray.runtime(), &[SessionDisplay {
                id: ObjectId::new("meridian")?,
                bounds,
                work_area: bounds,
            }])
            .remove(&app)
            .ok_or(Error::Unavailable)??;
        let session = sessions.session(tray.runtime(), &app)?;
        let saved = session.checkpoint();
        if !saved.documents.is_empty()
            || !saved.providers.is_empty()
            || saved
                .views
                .iter()
                .any(|v| session.view(&v.id) != Some(Availability::Ready))
        {
            return Err(Error::Unsupported);
        }
        if apply {
            let note = drafts
                .load(&ObjectId::new("note")?)?
                .map(|d| {
                    if d.content.len() > MAX_NOTE {
                        return Err(Error::TooLarge);
                    }
                    String::from_utf8(d.content).map_err(|_| Error::Invalid)
                })
                .transpose()?;
            if screen == ART {
                desk.project.press = note;
            } else {
                desk.project.log = note;
            }
            for view in &saved.views {
                match window(screen, &view.id)?.0 {
                    1 => {
                        if let Some(ViewValue::Number(index @ 1..=6)) = view.state.get("proof") {
                            desk.project.print = *index as i32;
                        }
                        desk.project.zoom = view.state.get("zoom") == Some(&ViewValue::Flag(true));
                        if view.state.get("art") == Some(&ViewValue::Flag(false))
                            && desk.layout.front() == Some(ART)
                        {
                            desk.layout.rotate_next();
                        }
                        if view.state.get("split") == Some(&ViewValue::Flag(true)) {
                            desk.peek();
                        }
                    },
                    5 => {
                        if let Some(ViewValue::Choice(name)) = view.state.get("clip")
                            && let Some(track) = sound::NAMES.iter().position(|s| *s == name)
                        {
                            desk.sound.select(track);
                        }
                    },
                    _ => {},
                }
            }
            for (id, f) in positions.try_iter() {
                if let Some(rect) = desk.layout.window_rect(id) {
                    desk.layout
                        .move_window(id, desk.clamp(rect, Point::new(f.x as i32, f.y as i32)));
                }
            }
        }
        Ok(Self {
            app,
            sessions,
            revision,
            drafts,
        })
    }

    fn save(&mut self, tray: &Tray, saved: Checkpoint) -> Result<(), Error> {
        self.revision = self
            .sessions
            .save(tray.runtime(), &self.app, self.revision, saved)?;
        Ok(())
    }
}

impl Desk {
    pub(super) fn open_owner(&mut self, screen: ScreenId, apply: bool) {
        let Some(dir) = self.storage.clone() else {
            return;
        };
        let owner = Owner::open(self, &dir, screen, apply)
            .map_err(|_| {
                self.notice = "Session unavailable · Changes in memory";
            })
            .ok();
        if screen == ART {
            self.project.artwork = owner;
        } else {
            self.project.studio = owner;
        }
    }

    pub(super) fn checkpoint_event(
        &mut self,
        m: &Data,
        moving: Option<(WindowId, Point)>,
        pulling: bool,
        carrying: bool,
    ) {
        match m.get("action").and_then(Data::as_str) {
            Some("cycle" | "peek" | "launch") => self.save_screen(ART),
            // Escape can end a divider pull or just dismiss a menu mid-pull.
            // Only the resulting, settled layout belongs in the checkpoint.
            Some("cancel") if !carrying && !self.pulling => self.save_screen(ART),
            Some("arrange") => {
                self.save_screen(ART);
                self.save_screen(SOUND);
            },
            Some("pointer") if m.get("phase").and_then(Data::as_str) == Some("up") => {
                if let Some((id, _)) = moving {
                    self.save_screen(if id.0 <= 3 {
                        ART
                    } else {
                        SOUND
                    });
                } else if pulling {
                    self.save_screen(ART);
                }
            },
            Some("load" | "next-clip") => self.save_screen(SOUND),
            Some("sound") if m.get("op").and_then(Data::as_str) == Some("track") => {
                self.save_screen(SOUND)
            },
            _ => {},
        }
    }

    pub(super) fn release_seed(&mut self) {
        self.project.press = None;
        self.project.log = None;
    }

    pub(super) fn forget_studio(&mut self) {
        self.project.studio = None;
    }

    pub(super) fn seed(&self) -> Data {
        Data::map([
            ("print", int(self.project.print.max(1))),
            ("zoom", self.project.zoom.into()),
            (
                "press",
                self.project.press.as_deref().map_or(Data::Nil, Data::from),
            ),
            (
                "log",
                self.project.log.as_deref().map_or(Data::Nil, Data::from),
            ),
        ])
    }

    pub(super) fn save_note(&mut self, id: i32, value: &str) {
        let owner = match id {
            3 => &self.project.artwork,
            6 => &self.project.studio,
            _ => return,
        };
        if let Some(owner) = owner {
            let result = ObjectId::new("note").and_then(|key| {
                if value.len() > MAX_NOTE {
                    return Err(Error::TooLarge);
                }
                owner.drafts.keep(&key, &Draft {
                    base: None,
                    content: value.as_bytes().to_vec(),
                })
            });
            if result.is_err() {
                self.notice = "Draft not saved";
            }
        }
    }

    pub(super) fn save_screen(&mut self, screen: ScreenId) {
        let owner = if screen == ART {
            &self.project.artwork
        } else {
            &self.project.studio
        };
        let (Some(owner), Some(tray)) = (owner, &self.tray) else {
            return;
        };
        let saved = checkpoint(self, screen, &owner.app);
        let owner = if screen == ART {
            &mut self.project.artwork
        } else {
            &mut self.project.studio
        };
        if let Some(owner) = owner
            && saved.and_then(|saved| owner.save(tray, saved)).is_err()
        {
            self.notice = "Session not saved";
        }
    }
}
