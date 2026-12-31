//! The window, drawn again offscreen at any time of a log.

use {
    super::{LOG, SOURCES, data, texts::CUT},
    crate::{
        app::{Hub, Launch, MainWindow, MoonframeApp},
        backends::Backends,
    },
    gpui_kit::{
        AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Modifiers, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, ScrollDelta,
        ScrollEvent, Size, component::Root, point, px, size,
    },
    image::RgbaImage,
    moonframe_packages::paths::Folders,
    moonframe_providers::Natives,
    moonframe_replay::{
        Button, Event, Look, Reader, Take, apply,
        said::{Back, Said},
    },
    serde_json::Value,
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        fs, io,
        path::{Component, Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// Frames drawn before the first picture, for what starts slowly.
const SETTLE: usize = 4;

/// A whole log, with what has to be known ahead.
pub(super) struct Day {
    /// Where the recording is, with the routes its maps show.
    #[cfg(feature = "map")]
    folder: PathBuf,
    pub(super) take: Take,
    pub(super) events: Vec<(u64, Event)>,
    pub(super) said: Said,
    /// When answers were coming in, in order.
    coming: Vec<(u64, u64)>,
    /// From when to when there is nothing worth showing, in order.
    skipped: Vec<(u64, u64)>,
    /// When the user did something, an answer came or a mod changed: a film's
    /// pauses are between those. Other data of the host's is no part of it: what
    /// the app takes of memory changes every few seconds with nobody there, so
    /// no pause would be left. What it came to shows once the film goes on.
    pub(super) busy: Vec<u64>,
    pub(super) end: u64,
    pub(super) look: Look,
}

impl Day {
    pub(super) fn read(folder: &Path) -> Result<Self, String> {
        let path = folder.join(LOG);
        let failed = |error: io::Error| format!("{}: {error}", path.display());
        let mut reader = Reader::open(&path).map_err(failed)?;
        let (mut events, mut busy, mut look) = (Vec::new(), Vec::new(), None);
        let (mut take, mut skipped) = (Take::Day, Vec::new());
        let (mut said, mut chats) = (Said::new(take.answers_every()), Value::Null);
        while let Some((at, event, _)) = reader.next_event().map_err(failed)? {
            match &event {
                Event::Host(key, patch) if key == "chat" => {
                    apply(&mut chats, patch.clone()).map_err(|error| error.to_string())?;
                    said.note(at, &mut chats);
                    busy.push(at);
                },
                Event::Look(seen) => {
                    look.get_or_insert_with(|| seen.clone());
                    busy.push(at);
                },
                Event::Start { take: of, .. } => {
                    take = *of;
                    said = Said::new(take.answers_every());
                },
                Event::Skip(from) => skipped.push((*from, at)),
                Event::Host(..) | Event::HostGone(_) | Event::End | Event::Picture(_) => {},
                _ => busy.push(at),
            }
            events.push((at, event));
        }
        Ok(Self {
            end: events.last().map_or(0, |(at, _)| *at),
            look: look.ok_or("the log never says how large the window was")?,
            #[cfg(feature = "map")]
            folder: folder.to_owned(),
            take,
            coming: said.coming(),
            skipped,
            events,
            said,
            busy,
        })
    }

    /// Whether more of an answer shows at a time than just before.
    fn is_coming(&self, at: u64) -> bool {
        let next = self.coming.partition_point(|(_, to)| *to < at);
        self.coming.get(next).is_some_and(|(from, _)| *from <= at)
    }

    /// Whether what came right before `at` is not worth showing.
    pub(super) fn is_skipped_to(&self, at: u64) -> bool {
        self.skipped.iter().any(|(_, to)| *to == at)
    }

    /// When what is worth showing goes on: at `at` itself mostly.
    pub(super) fn worth(&self, at: u64) -> u64 {
        let skipped = self
            .skipped
            .iter()
            .find(|(from, to)| (*from..*to).contains(&at));
        skipped.map_or(at, |(_, to)| *to)
    }

    /// The most points across and down the window ever had.
    pub(super) fn largest(&self) -> (f32, f32) {
        let looks = self.events.iter().filter_map(|(_, event)| match event {
            Event::Look(look) => Some(window_size(look)),
            _ => None,
        });
        looks.fold((1., 1.), |(width, height), size| {
            (
                size.width.as_f32().max(width),
                size.height.as_f32().max(height),
            )
        })
    }
}

/// The window's own size: a log has it as mods read it, at the zoom.
fn window_size(look: &Look) -> Size<Pixels> {
    let zoomed = |points: u32| px(points as f32 * look.zoom);
    size(zoomed(look.width), zoomed(look.height))
}

/// Where the time went.
#[derive(Default)]
pub(super) struct Took {
    pub(super) views: Duration,
    pub(super) frames: Duration,
    pub(super) pictures: Duration,
    pub(super) drawn: usize,
}

pub(super) struct Player {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    app: Entity<MoonframeApp>,
    day: Day,
    next: usize,
    hosts: BTreeMap<String, Value>,
    states: BTreeMap<String, Value>,
    /// What changed since the views last ran.
    new_hosts: BTreeSet<String>,
    new_states: BTreeSet<String>,
    new_files: bool,
    /// Words for fields that are not drawn yet, and whether any are new since
    /// they were last tried: a field that is never drawn draws nothing.
    fields: HashMap<String, String>,
    new_fields: bool,
    /// The button held down, for what the pointer drags.
    held: Option<MouseButton>,
    pub(super) pointer: Option<(f32, f32)>,
    pub(super) clicked: Option<u64>,
    pub(super) scale: f32,
    pub(super) took: Took,
    /// What came of putting the messages back, in the last views run.
    pub(super) back: Back,
    /// The user's folder as it was, which the log's files go in.
    own: PathBuf,
    _user: tempfile::TempDir,
}

/// The user's folder again, without their mods and style of today: the log
/// has those of the day.
fn user_folder(folders: &Folders) -> io::Result<(tempfile::TempDir, Folders)> {
    let kept = tempfile::Builder::new()
        .prefix("moonframe-replay-")
        .tempdir()?;
    let then = Folders {
        user: Some(kept.path().to_owned()),
        ..folders.clone()
    };
    let link = |from: &Path, to: &Path, not: &[&str]| -> io::Result<()> {
        fs::create_dir_all(to)?;
        let Ok(entries) = fs::read_dir(from) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !not.iter().any(|not| name == *not) {
                std::os::unix::fs::symlink(entry.path(), to.join(name))?;
            }
        }
        Ok(())
    };
    if let Some(user) = &folders.user {
        let mut not = vec!["profiles"];
        // With a profile, the user's own style and theme follow into it, and
        // are today's.
        if folders.profile.is_none() {
            not.extend(SOURCES);
        }
        link(user, kept.path(), &not)?;
    }
    if let (Some(from), Some(to), true) = (folders.own(), then.own(), folders.profile.is_some()) {
        link(&from, &to, SOURCES)?;
    }
    Ok((kept, then))
}

impl Player {
    pub(super) fn open(folders: &Folders, day: Day) -> Result<Self, String> {
        let (user, then) = user_folder(folders).map_err(|error| error.to_string())?;
        let own = then.own().ok_or("no folder of the user's")?;
        let mut cx = HeadlessAppContext::with_platform(
            crate::render_entry::window::text_system(),
            Arc::new(crate::assets::Assets::new(None)),
            gpui_platform_capture::current_headless_renderer,
        );
        // Pictures and documents are read on threads of their own.
        cx.allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::actions::bind_keys(cx);
            // Pictures too far apart to show how something moves show it where
            // it went.
            cx.set_reduce_motion(day.take == Take::Day);
        });
        // Nothing moves by a clock the log has no part in, nor asks for more.
        crate::motion::set_film_time(cx.update(|cx| cx.background_executor().now()));
        #[cfg(feature = "map")]
        crate::render::map::offline::begin(&day.folder);
        let roots = then.roots();
        let mut workspace =
            crate::capabilities::open_for_window(roots.clone(), day.look.dark, None);
        workspace.start_replay();
        let chrome = workspace.chrome();
        // No folder it could keep anything in.
        let nowhere = Folders {
            builtin: own.join("nothing"),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let backends = Arc::new(Backends::local("replay"));
        let views = crate::launch::built_in_views();
        let empty = moonframe_core::Workspace::open(own.join("nothing"), false);
        cx.update(|cx| {
            let launch = Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: Default::default(),
                folders: nowhere.clone(),
                backends: backends.clone(),
                views: views.clone(),
                chrome,
                windows: Default::default(),
            };
            // Of an app with nothing in it, so that no provider is found.
            Hub::install(&empty, Natives::default(), launch, cx);
        });
        let mut app = None;
        let wanted = window_size(&day.look);
        let window = cx
            .open_window(wanted, |window, cx| {
                let view = cx.new(|cx| {
                    let mut app =
                        MoonframeApp::new(workspace, chrome, nowhere, backends, views, window, cx);
                    app.keep_layers(roots);
                    app
                });
                app = Some(view.clone());
                let view = cx.new(|cx| MainWindow::new(view, None, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            })
            .map_err(|error| format!("cannot open a window offscreen: {error}"))?;
        Ok(Self {
            cx,
            window: window.into(),
            app: app.ok_or("the window opened without the app")?,
            day,
            next: 0,
            hosts: BTreeMap::new(),
            states: BTreeMap::new(),
            new_hosts: BTreeSet::new(),
            new_states: BTreeSet::new(),
            new_files: false,
            fields: HashMap::new(),
            new_fields: false,
            held: None,
            pointer: None,
            clicked: None,
            scale: 2.,
            took: Took::default(),
            back: Back::default(),
            own,
            _user: user,
        })
    }

    pub(super) fn day(&self) -> &Day {
        &self.day
    }

    /// Lets `time` pass for all that moves by itself. Whether anything may look
    /// different for it.
    pub(super) fn pass(&mut self, time: Duration) -> Result<bool, String> {
        if self.day.take == Take::Day {
            return Ok(false);
        }
        self.cx.advance_clock(time);
        let now = self.cx.update(|cx| cx.background_executor().now());
        crate::motion::set_film_time(now);
        self.draw()?;
        Ok(true)
    }

    /// Goes on to a time of the log. Whether anything may look different.
    pub(super) fn go_to(&mut self, at: u64) -> Result<bool, String> {
        let before = (self.pointer, self.took.drawn);
        let mut moved = None;
        while let Some((when, event)) = self
            .day
            .events
            .get(self.next)
            .filter(|(when, _)| *when <= at)
            .cloned()
        {
            self.next += 1;
            match event {
                Event::Move(x, y) => {
                    self.pointer = Some((x, y));
                    moved = Some((x, y));
                },
                event => self.hear(when, event)?,
            }
        }
        self.show(at)?;
        if let Some(to) = moved {
            self.point(to)?;
        }
        Ok(before != (self.pointer, self.took.drawn))
    }

    /// Moves the pointer there, with the button it holds.
    fn point(&mut self, (x, y): (f32, f32)) -> Result<(), String> {
        self.input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: self.held,
            modifiers: Modifiers::default(),
        }))?;
        self.draw()
    }

    fn hear(&mut self, at: u64, event: Event) -> Result<(), String> {
        let change = |of: &mut BTreeMap<String, Value>, key: &str, patch| {
            apply(of.entry(key.to_owned()).or_default(), patch)
                .map_err(|error| format!("{key} at {at} ms: {error}"))
        };
        match event {
            Event::Host(key, patch) => {
                change(&mut self.hosts, &key, patch)?;
                self.new_hosts.insert(key);
            },
            Event::HostGone(key) => {
                self.hosts.remove(&key);
                self.new_hosts.insert(key);
            },
            Event::State(key, patch) => {
                change(&mut self.states, &key, patch)?;
                self.new_states.insert(key);
            },
            Event::Look(look) => {
                self.show(at)?;
                let app = self.app.clone();
                self.in_window(|window, cx| {
                    let wanted = window_size(&look);
                    // The app hears of it itself, so not in an update of it.
                    if window.viewport_size() != wanted {
                        window.resize(wanted);
                        window.bounds_changed(cx);
                    }
                    app.update(cx, |app, cx| app.replay_look(&look, window, cx));
                })?;
                self.draw()?;
            },
            Event::Source(name, text) => {
                self.source(&name, text)
                    .map_err(|error| format!("{name}: {error}"))?;
                self.new_files = true;
            },
            Event::Field(key, text) => {
                self.fields.insert(key, text);
                self.new_fields = true;
                self.show(at)?;
            },
            Event::Down(x, y, button, clicks) => {
                self.show(at)?;
                (self.pointer, self.clicked) = (Some((x, y)), Some(at));
                // What is under it hears that it is there first.
                self.point((x, y))?;
                self.held = Some(mouse(button));
                self.input(PlatformInput::MouseDown(MouseDownEvent {
                    button: mouse(button),
                    position: point(px(x), px(y)),
                    click_count: clicks as usize,
                    ..Default::default()
                }))?;
                self.draw()?;
            },
            Event::Up(x, y, button, clicks) => {
                self.show(at)?;
                // Where it was dragged to, which a move may not have said.
                if self.pointer != Some((x, y)) {
                    self.pointer = Some((x, y));
                    self.point((x, y))?;
                }
                self.held = None;
                self.input(PlatformInput::MouseUp(MouseUpEvent {
                    button: mouse(button),
                    position: point(px(x), px(y)),
                    click_count: clicks as usize,
                    ..Default::default()
                }))?;
                self.draw()?;
            },
            Event::Wheel(x, y, by_x, by_y, fine) => {
                self.show(at)?;
                let delta = match fine {
                    true => ScrollDelta::Pixels(point(px(by_x), px(by_y))),
                    false => ScrollDelta::Lines(point(by_x, by_y)),
                };
                self.input(PlatformInput::Scroll(ScrollEvent {
                    position: point(px(x), px(y)),
                    delta,
                    ..Default::default()
                }))?;
                self.draw()?;
            },
            Event::Start { .. }
            | Event::End
            | Event::Move(..)
            | Event::Picture(_)
            | Event::Skip(_) => {},
        }
        Ok(())
    }

    /// Writes a file of the user's as it was, in the folder made for it only.
    fn source(&self, name: &str, text: Option<String>) -> io::Result<()> {
        let path = source_path(&self.own, name)?;
        let Some(text) = text else {
            return fs::remove_file(path);
        };
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        fs::write(path, text)
    }

    /// Runs the views on what changed, if anything did, and draws.
    fn show(&mut self, at: u64) -> Result<(), String> {
        if self.hosts.contains_key("chat") && self.day.is_coming(at) {
            self.new_hosts.insert("chat".to_owned());
        }
        if self.new_hosts.is_empty()
            && self.new_states.is_empty()
            && !self.new_files
            && !self.new_fields
        {
            return Ok(());
        }
        let since = Instant::now();
        let (mut hosts, mut back) = (Vec::new(), None);
        for key in std::mem::take(&mut self.new_hosts) {
            let value = self.hosts.get(&key).map(|value| {
                if key != "chat" {
                    return data(value);
                }
                let mut value = value.clone();
                back = Some(self.day.said.put_back(at, &mut value, CUT));
                data(&value)
            });
            hosts.push((key, value));
        }
        self.back = back.unwrap_or(self.back);
        self.new_fields = false;
        let states: Vec<_> = std::mem::take(&mut self.new_states)
            .into_iter()
            .filter_map(|key| Some((data(self.states.get(&key)?), key)))
            .collect();
        let reload = std::mem::take(&mut self.new_files);
        let app = self.app.clone();
        self.cx.update_entity(&app, |app, cx| {
            for (key, value) in hosts {
                app.workspace.replay_host(&key, value);
            }
            for (state, key) in states {
                app.workspace.replay_state(&key, state);
            }
            if reload {
                app.workspace.reload();
            }
            app.workspace.replay_settle();
            cx.notify();
        });
        self.took.views += since.elapsed();
        self.draw()?;
        if self.fields.is_empty() {
            return Ok(());
        }
        let (app, mut fields) = (self.app.clone(), std::mem::take(&mut self.fields));
        fields = self.in_window(move |window, cx| {
            app.update(cx, |app, cx| {
                fields.retain(|key, text| !app.replay_field(key, text, window, cx));
            });
            fields
        })?;
        self.fields = fields;
        self.draw()
    }

    #[cfg(test)]
    pub(super) fn with_app<R>(&mut self, f: impl FnOnce(&MoonframeApp) -> R) -> R {
        let app = self.app.clone();
        self.cx.update(|cx| f(app.read(cx)))
    }

    fn in_window<R>(
        &mut self,
        f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> R,
    ) -> Result<R, String> {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .map_err(|error| format!("the window is gone: {error}"))
    }

    fn input(&mut self, event: PlatformInput) -> Result<(), String> {
        self.in_window(|window, cx| {
            window.dispatch_event(event, cx);
        })
    }

    pub(super) fn draw(&mut self) -> Result<(), String> {
        let since = Instant::now();
        self.cx.run_until_parked();
        self.in_window(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        self.cx.run_until_parked();
        self.took.frames += since.elapsed();
        self.took.drawn += 1;
        Ok(())
    }

    pub(super) fn settle(&mut self) -> Result<(), String> {
        (0..SETTLE).try_for_each(|_| self.draw())
    }

    /// Draws at `scale` pixels a point, as the screen of a picture had.
    pub(super) fn set_scale(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            self.cx
                .simulate_window_scale_factor_change(self.window, scale);
        }
    }

    /// How wide the window is, in points.
    pub(super) fn width(&mut self) -> Result<f32, String> {
        self.in_window(|window, _| window.viewport_size().width.into())
    }

    pub(super) fn picture(&mut self) -> Result<RgbaImage, String> {
        let since = Instant::now();
        let picture = self
            .cx
            .capture_screenshot(self.window)
            .map_err(|error| format!("cannot take a picture: {error}"))?;
        self.took.pictures += since.elapsed();
        self.scale = picture.width() as f32 / self.width()?;
        Ok(picture)
    }
}

/// Where the log's file `name` goes in `own`. Only what a recorder keeps
/// ([`SOURCES`]), and never through a link: the rest of the folder
/// links to the user's real one.
fn source_path(own: &Path, name: &str) -> io::Result<PathBuf> {
    let name = Path::new(name);
    let plain = name
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    let folder = name.extension().is_none_or(|kind| kind != "luau");
    let kept = SOURCES.iter().any(|source| name.starts_with(source))
        && !(folder && name.components().count() < 2);
    if !plain || !kept {
        return Err(io::Error::other("not a file a window is drawn from"));
    }
    let mut path = own.to_owned();
    for part in name.components() {
        path.push(part);
        if path.is_symlink() {
            return Err(io::Error::other("a link, which is not followed"));
        }
    }
    Ok(path)
}

fn mouse(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Middle => MouseButton::Middle,
        Button::Right => MouseButton::Right,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_log_writes_only_the_mods_and_style_made_for_it() {
        let (own, real) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let own = own.path();
        fs::create_dir(own.join("mods")).unwrap();
        for link in ["packages", "mods/linked"] {
            std::os::unix::fs::symlink(real.path(), own.join(link)).unwrap();
        }
        for name in [
            "style.luau",
            "main.luau",
            "components/x.luau",
            "mods/window-1/main.luau",
        ] {
            assert_eq!(source_path(own, name).unwrap(), own.join(name));
        }
        let refused = [
            "",
            "mods",
            "components",
            "packages.toml",
            "packages/x.luau",
            "mods/linked/x.luau",
            "mods/../packages/x.luau",
            "../x",
            "/tmp/x",
        ];
        for name in refused {
            assert!(source_path(own, name).is_err(), "{name}");
        }
    }
}
