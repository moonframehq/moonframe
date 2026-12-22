//! A small player in a disposable folder: controls drawn by one component, a
//! playback position from the host, and a note kept by the view.
use {
    moonframe_core::{CaptureError, CaptureGrant, Data, Node, SHELL, Workspace},
    moonframe_providers::{
        desktop::{
            DesktopError,
            review::{LayoutEdit, LayoutReview, ReviewAccess, ReviewScope},
        },
        window_agent::WindowAgent,
    },
    std::{
        error::Error,
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex,
            mpsc::{self, Receiver, SyncSender},
        },
        time::{Duration, Instant},
    },
};

pub const CONTROLS: &str = r#"local GAP = 24
return component {
    example = { position = 0 },
    build = function(props)
        return ui.row {
            style = { gap = GAP },
            ui.text "Pause",
            ui.text(`Frame {props.position}`),
        }
    end,
}
"#;

const MAIN: &str = r#"local controls = use "controls"
return mod {
    init = function(previous) return previous or { note = "" } end,
    update = function(state, msg)
        state.note = msg.note
        return state
    end,
    view = function(state, app)
        return ui.column {
            controls { position = app.player.position },
            ui.text(state.note),
        }
    end,
}
"#;

pub type Fallible<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;
type Act = Box<dyn FnOnce(&mut Workspace) + Send>;

enum Event {
    // keep-sorted start
    Act(Act, SyncSender<()>),
    Wake,
    // keep-sorted end
}

/// The window thread's side: the running view and its event queue.
pub struct Window {
    ws: Workspace,
    agent: WindowAgent,
    events: Receiver<Event>,
    /// Sizes the host was asked to show, oldest first.
    pub shown: Arc<Mutex<Vec<f32>>>,
    /// Time the review took from this thread at each wake.
    pub busy: Arc<Mutex<Vec<Duration>>>,
}

/// What a worker can do to that window, as the person or the host would.
#[derive(Clone)]
pub struct Remote(mpsc::Sender<Event>);

impl Remote {
    pub fn act(&self, run: impl FnOnce(&mut Workspace) + Send + 'static) -> Fallible {
        let (done, wait) = mpsc::sync_channel(1);
        self.0
            .send(Event::Act(Box::new(run), done))
            .map_err(|_| "window closed")?;
        Ok(wait.recv()?)
    }

    pub fn seek(&self, frame: i64) -> Fallible {
        self.act(move |ws| {
            ws.set_host("player", Data::map([("position", frame.into())]));
        })
    }

    pub fn type_note(&self, note: &'static str) -> Fallible {
        self.act(move |ws| ws.send(SHELL, SHELL, Data::map([("note", note.into())])))
    }

    /// The spacing, position and note on screen.
    pub fn screen(&self) -> Fallible<(f32, String, String)> {
        let (send, read) = mpsc::sync_channel(1);
        self.act(move |ws| {
            let _ = send.send(ws.shell().view().and_then(read_screen));
        })?;
        read.recv()?.ok_or_else(|| "unexpected view".into())
    }
}

fn read_screen(view: &Node) -> Option<(f32, String, String)> {
    let Node::Stack(root) = view else {
        return None;
    };
    let mut texts = Vec::new();
    collect(view, &mut texts);
    let [_, position, note] = texts.as_slice() else {
        return None;
    };
    Some((gap(root.children.first()?)?, position.clone(), note.clone()))
}

fn collect(node: &Node, texts: &mut Vec<String>) {
    match node {
        Node::Text(text) => texts.push(text.text.to_string()),
        Node::Stack(stack) => stack
            .children
            .iter()
            .for_each(|child| collect(child, texts)),
        _ => {},
    }
}

/// The one spacing this demo edits, wherever the component's row ended up.
fn gap(node: &Node) -> Option<f32> {
    let Node::Stack(stack) = node else {
        return None;
    };
    stack
        .look
        .style
        .gap
        .or_else(|| stack.children.iter().find_map(gap))
}

/// Only spacing may differ: the same words in the same order.
fn same_words(_: usize, old: Node, new: &Node) -> Result<(), CaptureError> {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    collect(&old, &mut before);
    collect(new, &mut after);
    if before != after {
        return Err(CaptureError::Unsupported);
    }
    Ok(())
}

pub fn spacing(from: u32, to: u32) -> LayoutEdit {
    let source = |gap| CONTROLS.replace("GAP = 24", &format!("GAP = {gap}"));
    LayoutEdit {
        before: source(from),
        after: source(to),
        from,
        to,
    }
}

pub fn source(root: &Path) -> PathBuf {
    root.join("components/controls.luau")
}

pub fn open(root: &Path, access: ReviewAccess) -> Fallible<(Window, Remote, Arc<LayoutReview>)> {
    fs::create_dir(root.join("components"))?;
    fs::write(root.join("main.luau"), MAIN)?;
    fs::write(source(root), CONTROLS)?;
    // As an app window opens: the component gallery would be one more consumer.
    let mut ws = Workspace::open_for_window(root, false, None, Default::default());
    ws.set_host("player", Data::map([("position", 0_i64.into())]));
    if !ws.problems().is_empty() {
        return Err(format!("{:?}", ws.problems()).into());
    }

    let (send, events) = mpsc::channel();
    let remote = Remote(send.clone());
    let reload = remote.clone();
    let shown = Arc::new(Mutex::new(Vec::new()));
    let seen = shown.clone();
    let (mut agent, review) = LayoutReview::connect(
        root.canonicalize()?,
        ReviewScope {
            component: "controls".into(),
            grants: vec![CaptureGrant {
                owner: SHELL,
                inputs: &["player"],
            }],
            subject: "Controls spacing".into(),
            note: Some("Playback and the note stay as they are.".into()),
            check: same_words,
        },
        access,
        Box::new(move |_, preview| {
            let view = preview.views.first().and_then(|(_, ws)| ws.shell().view());
            if let (Some(gap), Ok(mut seen)) = (view.and_then(gap), seen.lock()) {
                seen.push(gap);
            }
        }),
        Box::new(move || {
            reload
                .act(Workspace::reload)
                .map_err(|_| DesktopError::Unavailable)
        }),
    )?;
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = send.send(Event::Wake);
        }),
    );
    Ok((
        Window {
            ws,
            agent,
            events,
            shown,
            busy: Arc::default(),
        },
        remote,
        review,
    ))
}

impl Window {
    /// Run the window while `work` drives it from a worker, as an app does.
    pub fn run<T: Send + 'static>(
        mut self,
        work: impl FnOnce() -> Fallible<T> + Send + 'static,
    ) -> Fallible<T> {
        let worker = std::thread::spawn(work);
        // Every remote lives in the worker's closure or the agent. Poll the
        // worker only between events, since the agent's waker stays alive.
        loop {
            match self.events.recv_timeout(Duration::from_millis(20)) {
                Ok(Event::Wake) => {
                    let start = Instant::now();
                    self.agent.drain(&self.ws);
                    if let Ok(mut busy) = self.busy.lock() {
                        busy.push(start.elapsed());
                    }
                },
                Ok(Event::Act(run, done)) => {
                    run(&mut self.ws);
                    let _ = done.send(());
                },
                Err(_) if worker.is_finished() => break,
                Err(_) => {},
            }
        }
        worker.join().map_err(|_| "worker panicked")?
    }
}
