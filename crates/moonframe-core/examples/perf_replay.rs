//! Headless worker for scripts/perf/replay. Only synthetic numeric events enter.
use {
    moonframe_core::{
        Acting, Action, Data, ListSource, ListWindow, SharedList, ViewAct, Workspace,
    },
    serde_json::{Value, json},
    std::{
        fs, io,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const COUNT: usize = 10_000;
const OWNER: &str = "inbox";

// A publication rotates stable identities and edits one conversation.
#[derive(Debug)]
struct Inbox {
    shift: usize,
    revision: u64,
    edits: Vec<usize>,
    reads: Arc<AtomicUsize>,
}

impl Inbox {
    fn id(&self, index: usize) -> usize {
        (index + self.shift) % COUNT
    }
}

impl ListSource for Inbox {
    fn len(&self) -> usize {
        COUNT
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn get(&self, index: usize) -> Option<Data> {
        if index >= COUNT {
            return None;
        }
        self.reads.fetch_add(1, Ordering::Relaxed);
        let id = self.id(index);
        Some(Data::map([
            ("id", format!("thread/{id}").into()),
            ("name", format!("Contact {id}").into()),
            ("preview", format!("Note {id}.{}!", self.edits[id]).into()),
            ("time", "9:41".into()),
        ]))
    }
}

fn fixture() -> Result<(tempfile::TempDir, Workspace)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("mods/inbox"))?;
    fs::create_dir(root.join("components"))?;
    fs::write(
        root.join("main.luau"),
        r#"return mod { view=function() return ui.mount "inbox" end }"#,
    )?;
    fs::write(
        root.join("mods/inbox/main.luau"),
        include_str!("perf_replay/inbox.luau"),
    )?;
    macro_rules! component {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!("../../../app/components/", $name, ".luau")),
            )
        };
    }
    for (name, source) in [
        // keep-sorted start
        component!("avatar"),
        component!("conversation-list"),
        component!("count-bubble"),
        // keep-sorted end
    ] {
        fs::write(root.join(format!("components/{name}.luau")), source)?;
    }
    let ws = Workspace::open_for_window(root, false, None, [("messaging".into(), true)].into());
    Ok((dir, ws))
}

struct Run {
    ws: Workspace,
    inbox: Arc<Inbox>,
    window: ListWindow,
    selected: String,
    clicks: i64,
}

impl Run {
    fn step(&mut self, event: &Value) -> Result<Value> {
        let number = |key: &str| {
            event[key]
                .as_u64()
                .filter(|n| *n < COUNT as u64)
                .map(|n| n as usize)
                .ok_or("invalid event index")
        };
        let before = self.ws.views_run();
        self.inbox.reads.store(0, Ordering::Relaxed);
        let elapsed = match event["kind"].as_str() {
            Some("update") => {
                let mut edits = self.inbox.edits.clone();
                edits[number("edit")?] += 1;
                self.inbox = Arc::new(Inbox {
                    revision: self.inbox.revision + 1,
                    shift: number("shift")?,
                    edits,
                    reads: self.inbox.reads.clone(),
                });
                let topic = SharedList::new(self.inbox.clone()).into();
                let start = Instant::now();
                self.ws.set_host("items", topic);
                start.elapsed()
            },
            Some("scroll") => {
                self.window = ListWindow {
                    start: number("start")?,
                    len: 16,
                };
                let start = Instant::now();
                self.ws.set_list_window(OWNER, "threads", self.window);
                start.elapsed()
            },
            Some("click") => {
                let id = format!("thread/{}", number("id")?);
                let reference = self
                    .ws
                    .view_tree(OWNER, &|_| true, &|_, _| None)?
                    .nodes
                    .into_iter()
                    .find(|n| n.semantic.as_ref().is_some_and(|a| a.id == id))
                    .ok_or("click target missing")?
                    .reference;
                let start = Instant::now();
                let Acting::Send { owner, action } =
                    self.ws
                        .view_act(OWNER, &|_| true, &reference, &ViewAct::Click)?
                else {
                    return Err("click did not send".into());
                };
                let command = self.ws.dispatch(&owner, &action);
                let elapsed = start.elapsed();
                if owner != OWNER
                    || command.is_some()
                    || !matches!(action, Action::Send { to: None, ref msg } if msg == &Data::map([("select", id.clone().into())]))
                {
                    return Err("wrong click delivery".into());
                }
                self.selected = id;
                self.clicks += 1;
                elapsed
            },
            _ => return Err("unknown event".into()),
        };
        let work = json!({"reads":self.inbox.reads.load(Ordering::Relaxed),"views":self.ws.views_run()-before});
        Ok(json!({"ns": elapsed.as_nanos() as u64, "work":work, "output":self.observe()?}))
    }

    fn observe(&self) -> Result<Value> {
        if !self.ws.problems().is_empty() {
            return Err(format!("workspace problems: {:?}", self.ws.problems()).into());
        }
        let slot = self.ws.slot(OWNER).ok_or("missing mod")?;
        if slot.state_field("selected") != Some(self.selected.clone().into())
            || slot.state_field("clicks").and_then(|v| v.as_i64()) != Some(self.clicks)
        {
            return Err("selection state or delivery count changed".into());
        }
        let list = self.ws.list(OWNER, "threads").ok_or("missing list")?;
        let range = self.window.range(COUNT);
        let tree = self.ws.view_tree(OWNER, &|_| true, &|_, _| None)?;
        let rows = tree
            .nodes
            .iter()
            .filter_map(|n| n.semantic.as_ref().map(|a| (n, a)));
        if tree.truncated
            || list.count != COUNT
            || list.start != range.start
            || list.rows.len() != range.len()
            || rows.clone().count() != range.len()
        {
            return Err("wrong list window or incomplete view".into());
        }
        for (index, (node, action)) in range.zip(rows) {
            let id = self.inbox.id(index);
            let key = format!("thread/{id}");
            if action.id != key
                || action.action != "inbox.open"
                || node.disabled
                || !node.local_message
                || node.selected != (key == self.selected)
                || !node
                    .name
                    .contains(&format!("Note {id}.{}!", self.inbox.edits[id]))
            {
                return Err(format!("incorrect row at {index}: {node:?}").into());
            }
        }
        Ok(
            json!({"tree":tree.lines(),"start":list.start,"count":list.count,
                  "selected":self.selected,"clicks":self.clicks}),
        )
    }
}

fn main() -> Result<()> {
    let input: Value = serde_json::from_reader(io::stdin().lock())?;
    let events = input["events"].as_array().ok_or("expected events")?;
    let (_dir, mut ws) = fixture()?;
    ws.set_host(
        "reuse",
        Data::Bool(input["reuse"].as_bool().ok_or("expected reuse")?),
    );
    let mut run = Run {
        ws,
        inbox: Arc::new(Inbox {
            shift: 0,
            revision: 0,
            edits: vec![0; COUNT],
            reads: Arc::default(),
        }),
        window: ListWindow::FIRST,
        selected: String::new(),
        clicks: 0,
    };
    for (index, event) in events.iter().enumerate() {
        let result = run
            .step(event)
            .map_err(|e| format!("event {index} {event}: {e}"))?;
        println!("{result}");
    }
    Ok(())
}
