//! The thread every `ui.luau` component runs on. A [`Module`] is not `Send`,
//! so each is loaded here and only its trees, errors and sends leave. One
//! thread serves the app: a component runs only when it loads or one of its
//! controls sends it a message, and each call is held to the tighter
//! budgets, so they take turns without starving one another, and never the
//! window's frame.

use {
    super::{MAX_DATA, MAX_NODES, MAX_VIEW_TEXT, MAX_VIEW_VALUES, Waker, check},
    crate::{Data, Node, Stylesheet, component::Library, module::Module},
    std::{
        collections::{BTreeMap, HashMap},
        rc::Rc,
        sync::{
            Arc, OnceLock,
            mpsc::{self, Receiver, Sender},
        },
    },
};

/// Components loaded at once across the app; loading another pauses the
/// one loaded longest ago.
pub(super) const MAX_RUNNING: usize = 16;
/// Where a component's sends go: the mod that drew it.
const PARENT: &str = "parent";

pub(super) enum Job {
    /// Loads `source` and draws it, replacing what ran at `key` before.
    Load {
        group: u64,
        key: String,
        run: u64,
        source: Arc<str>,
        sheet: Box<Stylesheet>,
        reply: Sender<Outcome>,
        waker: Option<Waker>,
    },
    /// Hands a message to the component's `update`: from one of its
    /// controls the person used (`by_person`), or from its mod.
    Message {
        group: u64,
        key: String,
        msg: Data,
        by_person: bool,
    },
    /// The workspace forgot it: drops it.
    Drop { group: u64, key: String },
    /// A workspace went: drops its components.
    Forget { group: u64 },
}

/// What a component did, for the workspace that shows it.
#[derive(Debug)]
pub(super) enum Outcome {
    /// Its view, or why it failed.
    Drawn {
        key: String,
        run: u64,
        tree: Result<Box<Node>, String>,
    },
    /// What `init` or `update` sent to `parent`, and whether a control the
    /// person used caused it.
    Sent {
        key: String,
        run: u64,
        data: Data,
        by_person: bool,
    },
    /// Unloaded to make room for another; it runs again when asked.
    Paused { key: String, run: u64 },
}

impl Outcome {
    pub(super) fn run(&self) -> (&str, u64) {
        match self {
            Self::Drawn { key, run, .. }
            | Self::Sent { key, run, .. }
            | Self::Paused { key, run } => (key, *run),
        }
    }
}

/// The sender to the shared thread, started on first use.
pub(super) fn jobs() -> &'static Sender<Job> {
    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("moonframe-luau-mount".into())
            .spawn(move || Worker::default().run(&receiver));
        if let Err(error) = spawned {
            // Every load then stays Starting.
            tracing::warn!(%error, "cannot start the ui.luau thread");
        }
        sender
    })
}

struct Running {
    module: Module,
    sheet: Box<Stylesheet>,
    reply: Sender<Outcome>,
    waker: Option<Waker>,
    run: u64,
    loaded: u64,
}

impl Running {
    fn tell(&self, outcome: Outcome) {
        let _ = self.reply.send(outcome);
        if let Some(waker) = &self.waker {
            waker();
        }
    }
}

#[derive(Default)]
pub(super) struct Worker {
    running: HashMap<(u64, String), Running>,
    loads: u64,
    library: Library,
}

impl Worker {
    fn run(mut self, jobs: &Receiver<Job>) {
        while let Ok(job) = jobs.recv() {
            self.handle(job);
        }
    }

    pub(super) fn handle(&mut self, job: Job) {
        match job {
            Job::Load {
                group,
                key,
                run,
                source,
                sheet,
                reply,
                waker,
            } => self.load((group, key), run, &source, sheet, reply, waker),
            Job::Message {
                group,
                key,
                msg,
                by_person,
            } => self.update(&(group, key), &msg, by_person),
            Job::Drop { group, key } => {
                self.running.remove(&(group, key));
            },
            Job::Forget { group } => self.running.retain(|(owner, _), _| *owner != group),
        }
    }

    #[cfg(test)]
    pub(super) fn running(&self) -> usize {
        self.running.len()
    }

    fn load(
        &mut self,
        at: (u64, String),
        run: u64,
        source: &str,
        sheet: Box<Stylesheet>,
        reply: Sender<Outcome>,
        waker: Option<Waker>,
    ) {
        self.running.remove(&at);
        if self.running.len() >= MAX_RUNNING
            && let Some(oldest) = self
                .running
                .iter()
                .min_by_key(|(_, running)| running.loaded)
                .map(|(at, _)| at.clone())
            && let Some(paused) = self.running.remove(&oldest)
        {
            paused.tell(Outcome::Paused {
                key: oldest.1,
                run: paused.run,
            });
        }
        let key = at.1.clone();
        let module = Module::load_source(&key, source, &self.library);
        self.loads += 1;
        let mut running = match module {
            Ok(module) => Running {
                module,
                sheet,
                reply,
                waker,
                run,
                loaded: self.loads,
            },
            Err(error) => {
                let outcome = Outcome::Drawn {
                    key,
                    run,
                    tree: Err(error.to_string()),
                };
                let _ = reply.send(outcome);
                if let Some(waker) = waker {
                    waker();
                }
                return;
            },
        };
        // What `init` sends to `parent` leaves like an update's: how a
        // component asks its mod for what it shows (a live block's queries).
        let sends = running.module.take_pending();
        let tree = view(&mut running);
        let failed = tree.is_err();
        if !failed {
            to_parent(&running, &key, sends, false);
        }
        running.tell(Outcome::Drawn { key, run, tree });
        if !failed {
            self.running.insert(at, running);
        }
    }

    fn update(&mut self, at: &(u64, String), msg: &Data, by_person: bool) {
        let Some(running) = self.running.get_mut(at) else {
            return;
        };
        let (key, run) = (at.1.clone(), running.run);
        let sends = match running.module.update(msg) {
            Ok(sends) => sends,
            Err(error) => {
                running.tell(Outcome::Drawn {
                    key,
                    run,
                    tree: Err(error.to_string()),
                });
                self.running.remove(at);
                return;
            },
        };
        to_parent(running, &key, sends, by_person);
        let tree = view(running);
        let failed = tree.is_err();
        running.tell(Outcome::Drawn { key, run, tree });
        if failed {
            self.running.remove(at);
        }
    }
}

/// Hands on the first of `sends` that goes to `parent`, one per call (load
/// or message): a newer one would bury it, and nothing else is the
/// component's to reach.
fn to_parent(running: &Running, key: &str, sends: Vec<crate::module::Send>, by_person: bool) {
    let Some(send) = sends.into_iter().find(|send| send.to == PARENT) else {
        return;
    };
    if check::size(&send.msg) <= MAX_DATA {
        running.tell(Outcome::Sent {
            key: key.to_owned(),
            run: running.run,
            data: send.msg,
            by_person,
        });
    } else {
        tracing::debug!(%key, "a ui.luau send over {MAX_DATA} bytes was dropped");
    }
}

/// Its view with no `app`, checked against what a component may draw.
fn view(running: &mut Running) -> Result<Box<Node>, String> {
    thread_local! {
        static NO_APP: Rc<crate::module::AppData> = Rc::default();
    }
    let app = NO_APP.with(Rc::clone);
    // Measured before it is read, so a view naming one long string many
    // times is refused before it is copied.
    let (node, ..) = crate::read::limit::within(MAX_NODES, MAX_VIEW_TEXT, MAX_VIEW_VALUES, || {
        running
            .module
            .render_view(&app, &running.sheet, &BTreeMap::new(), false, None)
    })
    .map_err(|error| error.to_string())?;
    check::tree(&node)?;
    Ok(Box::new(node))
}
