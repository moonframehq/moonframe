use {
    super::{
        canvas::Canvas,
        config::{App, Config},
        images::ImageLoader,
        input::{Action, Grab},
        model::Model,
        protocol::*,
    },
    meridian_layout::{Point, Rect, WindowId},
    meridian_look::{Look, Painter, PanelInfo, ScreenInfo, WindowInfo},
    rustix::fs::inotify::{self, WatchFlags},
    std::{
        collections::HashMap,
        fs,
        os::fd::OwnedFd,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        time::{Instant, SystemTime, UNIX_EPOCH},
    },
    wayland_client::QueueHandle,
};

pub struct Client {
    pub id: u64,
    pub window: Window,
    pub node: Node,
    pub title: String,
    pub app_id: String,
    /// The app in `desktop.json`, once its app id is known.
    pub app: Option<usize>,
    pub placed: bool,
    /// A size the app has not answered yet.
    pub proposed: Option<(i32, i32)>,
    pub actual: Option<(i32, i32)>,
    pub shown: bool,
    pub frame: Option<(Canvas, Decoration)>,
    pub drawn: Option<WindowInfo>,
}

pub struct Backdrop {
    pub canvas: Canvas,
    pub shell: ShellSurface,
    pub node: Node,
    pub drawn: Option<ScreenInfo>,
}

pub struct Panel {
    pub canvas: Canvas,
    pub shell: ShellSurface,
    pub node: Node,
    pub width: i32,
    pub drawn: Option<PanelInfo>,
    pub height: i32,
}

pub struct Desk {
    pub wm: Manager,
    /// Tells when a file of the current look changes.
    pub watch: OwnedFd,
    pub config: Config,
    pub folder: PathBuf,
    pub look: Look,
    pub painter: Painter,
    pub images: ImageLoader,
    pub model: Model,
    pub compositor: wl_compositor::WlCompositor,
    pub shm: wl_shm::WlShm,
    pub keys: Option<Keys>,
    pub bound: Vec<(Key, Action, bool)>,
    pub outputs: Vec<(Output, Rect)>,
    pub seats: Vec<Seat>,
    pub pointer: Option<wl_pointer::WlPointer>,
    pub cursor: Canvas,
    /// The surface under the pointer and where on it.
    pub over: Option<(wl_surface::WlSurface, f64, f64)>,
    pub at: Point,
    pub actions: Vec<Action>,
    pub grab: Option<Grab>,
    pub clients: Vec<Client>,
    pub backdrops: Vec<Backdrop>,
    pub panel: Option<Panel>,
    pub children: Vec<Child>,
    /// Apps to start with the desktop.
    pub starting: Vec<usize>,
    pub next: u64,
    pub focus: Option<Option<u64>>,
    /// Where everything was put last, back to front.
    pub placed: Vec<Place>,
    /// The left button is down.
    pub down: bool,
    pub minute: String,
    pub quitting: Option<Instant>,
    pub stopping: bool,
    pub finished: bool,
    pub unavailable: bool,
}

/// A surface's position, and the screen its window is cut to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Screen(u64, i32),
    Window(u64, i32, i32, i32),
    Panel(i32, i32),
}

pub fn painter() -> Painter {
    Painter::new(
        &[Path::new("/usr/share/fonts")],
        &["Inter", "DejaVu Sans"],
        &["DejaVu Sans Mono"],
    )
}

/// Every folder with a `look.luau`, in a steady order.
fn looks(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let found = entry.path().join("look.luau").is_file();
            found.then(|| entry.file_name().to_str().map(str::to_owned))?
        })
        .collect();
    names.sort_unstable();
    names
}

impl Desk {
    pub fn client(&self, id: u64) -> Option<&Client> {
        self.clients.iter().find(|c| c.id == id)
    }

    pub fn create_surfaces(&mut self, qh: &QueueHandle<Self>) {
        let wm = self.wm.clone();
        let shell = |compositor: &wl_compositor::WlCompositor| {
            let canvas = Canvas::new(compositor, qh);
            let shell = wm.get_shell_surface(&canvas.surface, qh, ());
            let node = shell.get_node(qh, ());
            (canvas, shell, node)
        };
        for _ in &self.config.screens {
            let (canvas, shell, node) = shell(&self.compositor);
            self.backdrops.push(Backdrop {
                canvas,
                shell,
                node,
                drawn: None,
            });
        }
        let (canvas, shell, node) = shell(&self.compositor);
        self.panel = Some(Panel {
            canvas,
            shell,
            node,
            width: 0,
            height: 0,
            drawn: None,
        });
    }

    /// Load a look. A mistake in it leaves the current one on screen.
    pub fn wear(&mut self, name: &str) -> bool {
        let candidate = match Look::load(&self.folder.join(name)) {
            Ok(look) => look,
            Err(err) => {
                println!("look {name} failed: {err}");
                return false;
            },
        };
        if let Err(err) = self.verify_look(&candidate) {
            println!("look {name} failed: {err}");
            return false;
        }
        self.follow(name);
        self.config.look = name.to_owned();
        (self.model.insets, self.model.bar) = (candidate.frame, candidate.bar);
        self.look = candidate;
        self.painter.mark_stale();
        self.images.bump();
        self.redraw();
        println!("look {name}");
        true
    }

    /// Watch a look's folder. Editors save by writing or by renaming.
    pub fn follow(&self, name: &str) {
        let events = WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO | WatchFlags::DELETE;
        if let Err(err) = inotify::add_watch(&self.watch, self.folder.join(name), events) {
            println!("look {name} is not watched: {err}");
        }
    }

    pub fn next_look(&mut self) {
        let names = looks(&self.folder);
        let at = names.iter().position(|n| *n == self.config.look);
        if let Some(name) = names.get(at.map_or(0, |i| (i + 1) % names.len().max(1))) {
            self.wear(&name.clone());
        }
    }

    pub fn redraw(&mut self) {
        self.placed.clear();
        // Mark surfaces dirty without clearing their last good drawings or hits.
        for client in &mut self.clients {
            client.drawn = None;
            if let Some((canvas, _)) = &mut client.frame {
                canvas.dirty = true;
            }
        }
        for backdrop in &mut self.backdrops {
            backdrop.drawn = None;
            backdrop.canvas.dirty = true;
        }
        if let Some(panel) = &mut self.panel {
            panel.drawn = None;
            panel.canvas.dirty = true;
        }
        self.cursor.dirty = true;
    }

    pub fn app_running(&self, index: usize) -> Option<u64> {
        let found = self.clients.iter().find(|c| c.app == Some(index));
        found.map(|c| c.id)
    }

    /// Bring an app forward, or start it when it has no window.
    pub fn open(&mut self, id: &str) {
        let Some(index) = self.config.apps.iter().position(|a| a.id == id) else {
            return;
        };
        match self.app_running(index) {
            Some(window) => self.model.select(window),
            None => self.launch(index),
        }
    }

    pub fn launch(&mut self, index: usize) {
        let app = &self.config.apps[index];
        let Some((program, args)) = app.command.split_first() else {
            return;
        };
        // Stdin is the compositor's socket. An app must open its own.
        let child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(child) => {
                println!("launch {}", app.id);
                self.children.push(child);
            },
            Err(err) => println!("launch {} failed: {err}", app.id),
        }
    }

    pub fn reap(&mut self) {
        self.children
            .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    }

    pub fn place(&mut self, id: u64) {
        let Some(i) = self.clients.iter().position(|c| c.id == id) else {
            return;
        };
        let app_id = &self.clients[i].app_id;
        let app = self.config.apps.iter().position(|a| a.app_id == *app_id);
        let (screen, size, at) = match app.map(|a| &self.config.apps[a]) {
            Some(App {
                screen, size, at, ..
            }) => (*screen, *size, at.map(|(x, y)| Point::new(x, y))),
            None => (self.model.front().0 as usize, (480, 320), None),
        };
        self.clients[i].app = app;
        self.clients[i].placed = true;
        self.model
            .open(id, meridian_layout::ScreenId(screen as u64), size, at);
        self.model.select(id);
    }

    /// Hours and minutes, UTC.
    pub fn time() -> (String, u64) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let minutes = now / 60;
        let text = format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60);
        (text, 60 - now % 60)
    }

    pub fn surface_owner(&self, surface: &wl_surface::WlSurface) -> Option<(&Canvas, Owner)> {
        for (i, backdrop) in self.backdrops.iter().enumerate() {
            if backdrop.canvas.surface == *surface {
                return Some((&backdrop.canvas, Owner::Screen(i as u64)));
            }
        }
        if let Some(panel) = &self.panel
            && panel.canvas.surface == *surface
        {
            return Some((&panel.canvas, Owner::Panel));
        }
        self.clients.iter().find_map(|client| {
            let (canvas, _) = client.frame.as_ref()?;
            let stack = self.model.stack_of(client.id)?.id;
            (canvas.surface == *surface).then_some((canvas, Owner::Frame(stack)))
        })
    }

    pub fn names(&self) -> HashMap<u64, String> {
        self.clients
            .iter()
            .map(|c| {
                let app = c.app.map(|a| self.config.apps[a].title.as_str());
                let title = if c.title.is_empty() {
                    app.unwrap_or("Untitled")
                } else {
                    &c.title
                };
                (c.id, title.to_owned())
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Screen(u64),
    Panel,
    Frame(WindowId),
}
