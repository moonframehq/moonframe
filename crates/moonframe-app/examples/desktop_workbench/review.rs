//! The only inbound commands are private GPUI callbacks. Luau receives
//! presentation data and places the buttons, never an approval capability.
// keep-sorted start
mod history;
mod panel;
// keep-sorted end

use {
    history::Project,
    moonframe::{Moonframe, WindowAgent},
    moonframe_core::{Data, Node, SHELL, Workspace},
    moonframe_desktop::Error,
    moonframe_providers::{Handle, Native},
    std::{
        cell::{Cell, RefCell},
        path::PathBuf,
        rc::Rc,
        sync::{Arc, Mutex},
    },
};

pub(super) const NAME: &str = "room_layout";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    // keep-sorted start
    Apply,
    Back,
    Explain,
    Preview,
    Undo,
    Verify,
    // keep-sorted end
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    // keep-sorted start
    Checking,
    Declined,
    Explained,
    Home,
    Preview,
    Stale,
    Unverified,
    Verified,
    // keep-sorted end
}

struct Review {
    source: PathBuf,
    project: Project,
    serial: u64,
    phase: Phase,
    // Pin the shell and layout independently of editing, playback progress
    // and file selection. Every presentation consumes the previous serial.
    proposal: Option<(u64, u64)>,
}

impl Review {
    fn new(source: PathBuf) -> Result<Self, Error> {
        Ok(Self {
            source,
            project: Project::new()?,
            serial: 1,
            phase: Phase::Home,
            proposal: None,
        })
    }

    fn compact(&self) -> bool {
        self.project.version() % 2 == 1
    }

    fn height(&self) -> i64 {
        if self.compact() ^ (self.phase == Phase::Preview) {
            28
        } else {
            40
        }
    }

    fn actions(&self) -> &'static [Action] {
        use Action::*;
        match self.phase {
            Phase::Checking => &[Verify],
            Phase::Preview if self.compact() => &[Back, Undo],
            Phase::Preview => &[Back, Apply],
            Phase::Explained => &[Back, Preview],
            _ if self.compact() => &[Explain, Preview],
            _ => &[Explain],
        }
    }

    fn display(&self) -> Data {
        let undo = self.compact();
        let current = if undo {
            "Compact · 28 px"
        } else {
            "Roomy · 40 px"
        };
        let (title, detail) = match self.phase {
            Phase::Home => ("", ""),
            Phase::Explained if undo => (
                current,
                "Compact fits more tracks. Undo restores larger targets.",
            ),
            Phase::Explained => (
                current,
                "Larger rows are easier to click. Compact reduces scrolling.",
            ),
            Phase::Preview if undo => (
                "Review undo   ·   28 → 40 px",
                "Restore larger targets for this session only.",
            ),
            Phase::Preview => (
                "Review compact   ·   40 → 28 px",
                "Fit more recordings in Cabinet for this session only.",
            ),
            Phase::Checking => (current, "Checking the live rows…"),
            Phase::Verified if undo => ("Compact verified · 28 px", ""),
            Phase::Verified => ("Undo verified · 40 px", ""),
            Phase::Declined => ("Preview declined", ""),
            Phase::Stale => (current, "The view changed. Start a new review."),
            Phase::Unverified => (current, "Couldn’t verify the live rows. Check Cabinet."),
        };
        Data::map([
            ("serial", self.serial.to_string().into()),
            ("height", self.height().into()),
            ("title", title.into()),
            (
                "summary",
                matches!(self.phase, Phase::Verified | Phase::Declined).into(),
            ),
            ("detail", detail.into()),
            ("preview", (self.phase == Phase::Preview).into()),
            ("undo", undo.into()),
            ("mac", cfg!(target_os = "macos").into()),
        ])
    }

    fn matches(&self, ws: &Workspace) -> bool {
        let Some(slot) = ws.slot(SHELL) else {
            return false;
        };
        if slot.source() != Some(&self.source)
            || slot.error().is_some()
            || ws.host_value(NAME) != Some(&self.display())
        {
            return false;
        }
        let Some(view) = slot.view() else {
            return false;
        };
        let mut rows = false;
        let mut panel = false;
        let mut pending = vec![view];
        while let Some(node) = pending.pop() {
            match node {
                Node::Stack(stack) if stack.key.as_deref() == Some("cabinet-list") => {
                    if rows
                        || stack.children.is_empty()
                        || stack.children.len() > 128
                        || !stack.children.iter().all(|child| {
                            matches!(child, Node::Stack(row)
                            if row.frame.height == Some(self.height() as f32) && !row.frame.shrink)
                        })
                    {
                        return false;
                    }
                    rows = true;
                },
                Node::Stack(stack) => pending.extend(&stack.children),
                Node::View(view) if view.name == NAME => {
                    if panel
                        || view.id != NAME
                        || view.props.as_str() != Some(&self.serial.to_string())
                    {
                        return false;
                    }
                    panel = true;
                },
                _ => {},
            }
        }
        rows && panel
    }

    fn decide(&mut self, ws: &Workspace, serial: u64, action: Action) -> bool {
        if serial != self.serial || !self.actions().contains(&action) {
            return false;
        }
        // A callback can already be queued when the palette takes focus.
        // Leave the proposal intact until its buttons are visible again.
        if let Some(Node::Stack(root)) = ws.slot(SHELL).and_then(|slot| slot.view())
            && root
                .children
                .iter()
                .any(|node| matches!(node, Node::Overlay(panel) if panel.open && panel.backdrop))
        {
            return false;
        }
        let generation = ws.desktop_generation(SHELL);
        let live = generation.map(|g| (g, self.project.version()));
        let current = self.matches(ws)
            && live.is_some()
            && (self.proposal.is_none() || self.proposal == live);
        self.serial += 1;
        self.proposal = None;
        self.phase = match action {
            Action::Verify if !current => Phase::Unverified,
            _ if !current => Phase::Stale,
            Action::Explain => {
                self.proposal = live;
                Phase::Explained
            },
            Action::Preview => {
                self.proposal = live;
                Phase::Preview
            },
            Action::Back if self.phase == Phase::Preview => Phase::Declined,
            Action::Back => Phase::Home,
            Action::Apply | Action::Undo => {
                let version = self.project.version();
                if self.project.publish(version).is_ok() {
                    self.proposal = generation.map(|g| (g, self.project.version()));
                    Phase::Checking
                } else {
                    Phase::Unverified
                }
            },
            Action::Verify => Phase::Verified,
        };
        true
    }
}

// Publish only. The producer can restart without inheriting a command
// channel from the app. An idle provider has no timer.
#[derive(Clone)]
struct Output(Arc<Mutex<(Data, Option<Handle>)>>);

impl Native for Output {
    fn start(&mut self, ui: &Handle) -> Result<(), String> {
        let mut state = self.0.lock().map_err(|_| "Layout unavailable")?;
        state.1 = Some(ui.clone());
        ui.publish(state.0.clone());
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, _: &Handle, _: &str, _: Data) {}
}

struct Channel {
    review: RefCell<Review>,
    mounted: Cell<bool>,
    pending: Cell<Option<(u64, Action)>>,
    wake: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Channel {
    fn send(&self, serial: u64, action: Action) {
        if self.review.borrow().serial == serial
            && self.pending.get().is_none()
            && let Some(wake) = self.wake.borrow().as_ref()
        {
            self.pending.set(Some((serial, action)));
            wake();
        }
    }

    fn connect(review: Review) -> (Rc<Self>, Output, WindowAgent) {
        let output = Output(Arc::new(Mutex::new((review.display(), None))));
        let channel = Rc::new(Self {
            review: RefCell::new(review),
            mounted: Cell::new(false),
            pending: Cell::new(None),
            wake: RefCell::new(None),
        });
        let bind = channel.clone();
        let drain = channel.clone();
        let publisher = output.clone();
        let agent = WindowAgent::local_host(
            move |wake| *bind.wake.borrow_mut() = Some(wake),
            move |ws| {
                let Some((serial, action)) = drain.pending.take() else {
                    return;
                };
                let Ok(mut state) = publisher.0.try_lock() else {
                    return;
                };
                let mut review = drain.review.borrow_mut();
                if review.decide(ws, serial, action) {
                    state.0 = review.display();
                    if let Some(ui) = &state.1 {
                        ui.publish(state.0.clone());
                    }
                }
            },
        );
        (channel, output, agent)
    }
}

pub(super) fn install(app: Moonframe, source: PathBuf) -> Result<Moonframe, Error> {
    let (channel, output, agent) = Channel::connect(Review::new(source)?);
    Ok(app
        .window_agent(agent)
        .native(NAME, move || output.clone())
        .view(NAME, move |init, window, cx| {
            panel::Panel::new(init, window, cx, channel.clone())
        }))
}

#[cfg(test)]
pub(super) struct Driver {
    channel: Rc<Channel>,
    agent: WindowAgent,
    pub(super) output: Box<dyn Native>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
impl Driver {
    pub(super) fn new(ws: &mut Workspace, source: PathBuf) -> Self {
        let (channel, output, mut agent) = Channel::connect(Review::new(source).unwrap());
        agent.install(ws, Arc::new(|| {}));
        Self {
            channel,
            agent,
            output: Box::new(output),
        }
    }

    pub(super) fn initial(source: PathBuf) -> Data {
        Review::new(source).unwrap().display()
    }

    pub(super) fn press(&mut self, ws: &Workspace, key: &'static str) -> bool {
        use moonframe::gpui_kit::{Keystroke, OperatingSystem};
        let serial = self.channel.review.borrow().serial;
        let stroke = Keystroke::parse_with_os(
            key,
            if cfg!(target_os = "macos") {
                OperatingSystem::Mac
            } else {
                OperatingSystem::Linux
            },
        )
        .unwrap();
        let taken = self.channel.shortcut(serial, &stroke);
        self.agent.drain(ws);
        taken
    }

    pub(super) fn observe(&mut self, ws: &Workspace) {
        self.channel
            .send(self.channel.review.borrow().serial, Action::Verify);
        self.agent.drain(ws);
    }

    pub(super) fn old_click(&mut self, ws: &Workspace, serial: u64) {
        self.channel.send(serial, Action::Apply);
        self.agent.drain(ws);
    }

    pub(super) fn version(&self) -> u64 {
        self.channel.review.borrow().project.version()
    }
}
