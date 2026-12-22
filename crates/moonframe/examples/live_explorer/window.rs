//! The provider waits on this queue. The window never waits on the provider.
use {
    crate::journey::{MINIMUM, SOURCE},
    moonframe_core::{
        ActionPermission, ActionScope, CaptureGrant, Node, SemanticAction, Workspace,
    },
    moonframe_providers::{
        to_json,
        window_agent::{
            WindowAgent,
            proposal::{
                ApprovedPatch,
                threshold::{PendingThreshold, ThresholdGrant, ThresholdMode, ThresholdPreview},
            },
        },
    },
    serde_json::{Value, json},
    std::{
        sync::{
            Arc,
            mpsc::{self, Receiver, SyncSender},
        },
        time::Duration,
    },
};

pub const FILES_OWNER: &str = "explorer#files";
const READ_SCOPE: ActionScope<'static> = ActionScope {
    permission: ActionPermission::Read,
    namespace: None,
};
const FILES: CaptureGrant<'static> = CaptureGrant {
    owner: FILES_OWNER,
    inputs: &["files"],
};
const GRANTS: &[CaptureGrant<'static>] = &[FILES, CaptureGrant {
    owner: "explorer",
    inputs: &["files"],
}];
const LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Pick {
    pub target: SemanticAction,
    pub label: String,
    pub width: u32,
    pub minimum: u32,
    pub shown: bool,
    revision: String,
}

#[derive(Clone, Copy)]
pub struct LayoutFacts {
    pub width: u32,
    pub minimum: u32,
    pub shown: bool,
}

#[derive(Clone)]
pub struct SelectionSnapshot {
    pub target: SemanticAction,
    pub label: String,
    pub revision: String,
    pub snapshot: Value,
    pub layout: Option<LayoutFacts>,
    pub goal: String,
}

impl SelectionSnapshot {
    pub fn to_pick(&self) -> Option<Pick> {
        let layout = self.layout?;
        Some(Pick {
            target: self.target.clone(),
            label: self.label.clone(),
            width: layout.width,
            minimum: layout.minimum,
            shown: layout.shown,
            revision: self.revision.clone(),
        })
    }
}

fn name(row: &Node) -> Option<&str> {
    let Node::Stack(stack) = row else {
        return None;
    };
    stack.children.iter().find_map(|c| {
        if let Node::Text(t) = c {
            Some(t.text.as_str())
        } else {
            None
        }
    })
}

fn inspect(ws: &Workspace, previous: Option<SemanticAction>) -> Result<Pick, String> {
    let list = ws
        .list(FILES.owner, "tree")
        .ok_or("Open the file tree first.")?;
    let mut rows = list.rows.iter().filter(|r| match &previous {
        Some(key) => r.semantic_action() == Some(key),
        None => matches!(r,Node::Stack(s) if s.selected),
    });
    let row = rows
        .next()
        .ok_or("Select a visible file first. For undo, keep the original file visible.")?;
    if rows.next().is_some() {
        return Err("Select exactly one file.".into());
    }
    let target = row
        .semantic_action()
        .filter(|s| s.action == "explorer.select")
        .ok_or("Select a file, not a folder.")?;
    let layout = to_json(
        &row.public_layout()
            .ok_or("No file size is available for this row.")?,
    );
    if layout["feature"] != "file_size" || layout["input"] != "prop" {
        return Err("No public pane width.".into());
    }
    let number = |key: &str| {
        layout[key]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("Unknown width.")
    };
    Ok(Pick {
        target: target.clone(),
        label: name(row).ok_or("Missing filename.")?.into(),
        width: number("width")?,
        minimum: number("minimum")?,
        shown: layout["shown"].as_bool().ok_or("Unknown visibility.")?,
        revision: ws
            .component_revision(FILES.owner, FILES)
            .map_err(|e| e.to_string())?,
    })
}

// Read only the label and trailing cell from the validated replay tree.
// The shell never receives a Node, path, callback or candidate source.
fn sample(node: &Node, pick: &Pick, width: u32) -> Option<Value> {
    match node {
        Node::Stack(row) if node.semantic_action() == Some(&pick.target) => {
            let layout = node.public_layout()?;
            if layout.get("width")?.as_i64()? != i64::from(width) {
                return None;
            }
            let shown = layout.get("shown")?.as_bool()?;
            let Node::Stack(cell) = row.children.last()? else {
                return None;
            };
            let detail = match (shown, cell.children.as_slice()) {
                (true, [Node::Text(t)]) => Some(t.text.as_str()),
                (false, [Node::Spacer]) => None,
                _ => return None,
            };
            let Node::Stack(indent) = row.children.first()? else {
                return None;
            };
            Some(json!({"name":name(node)?,"detail":detail,"indent":indent.frame.width?}))
        },
        Node::Stack(s) => s.children.iter().find_map(|n| sample(n, pick, width)),
        Node::List(l) => l.rows.iter().find_map(|n| sample(n, pick, width)),
        _ => None,
    }
}

#[derive(Default)]
struct Host {
    job: Option<PendingThreshold<'static>>,
    preview: Option<(u64, Pick, ThresholdPreview<'static>)>,
}

type Wake = Arc<dyn Fn() + Send + Sync>;
type Job = Box<dyn FnOnce(&Workspace, &mut Host) + Send>;
pub struct Window {
    bind: Receiver<Wake>,
    wake: Option<Wake>,
    queue: SyncSender<Job>,
}

pub fn connect() -> (WindowAgent, Window) {
    let (install, bind) = mpsc::sync_channel(1);
    let (queue, jobs) = mpsc::sync_channel::<Job>(1);
    let mut host = Host::default();
    let agent = WindowAgent::local_host(
        move |wake| {
            let _ = install.try_send(wake);
        },
        move |ws| {
            if let Ok(job) = jobs.try_recv() {
                job(ws, &mut host);
            }
        },
    );
    (agent, Window {
        bind,
        wake: None,
        queue,
    })
}

impl Window {
    fn call<T: Send + 'static>(
        &mut self,
        run: impl FnOnce(&Workspace, &mut Host) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        if self.wake.is_none() {
            self.wake = Some(
                self.bind
                    .recv_timeout(LIMIT)
                    .map_err(|_| "Window not connected.")?,
            );
        }
        let wake = self.wake.as_ref().ok_or("Window closed.")?;
        let (send, recv) = mpsc::sync_channel(1);
        self.queue
            .try_send(Box::new(move |ws, host| {
                let _ = send.try_send(run(ws, host));
            }))
            .map_err(|_| "Window busy.")?;
        wake();
        recv.recv_timeout(LIMIT)
            .map_err(|_| "Window did not answer.")?
    }

    pub fn inspect(&mut self, previous: Option<SemanticAction>) -> Result<Pick, String> {
        self.call(move |ws, host| {
            host.preview = None;
            inspect(ws, previous)
        })
    }

    pub fn tree_ready(&mut self) -> bool {
        self.call(|ws, _| Ok(ws.list(FILES.owner, "tree").is_some()))
            .unwrap_or(false)
    }

    pub fn snapshot(&mut self) -> Result<Option<SelectionSnapshot>, String> {
        self.call(move |ws, _| {
            let goal = ws
                .shell()
                .state()
                .and_then(Result::ok)
                .and_then(|s| to_json(&s)["goal"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let Some(list) = ws.list(FILES.owner, "tree") else {
                return Ok(None);
            };
            let mut rows = list
                .rows
                .iter()
                .filter(|r| matches!(r, Node::Stack(s) if s.selected));
            let Some(row) = rows.next() else {
                return Ok(None);
            };
            if rows.next().is_some() {
                return Ok(None);
            }
            let Some(target) = row
                .semantic_action()
                .filter(|s| s.action == "explorer.select")
                .cloned()
            else {
                return Ok(None);
            };
            let label = name(row).unwrap_or_default().to_owned();
            let action = ws
                .query_action(FILES.owner, READ_SCOPE, &target)
                .map_err(|e| e.code().to_owned())?;
            let revision = ws
                .component_revision(FILES.owner, FILES)
                .map_err(|e| e.code().to_owned())?;
            let layout = row.public_layout().and_then(|raw| {
                let json = to_json(&raw);
                if json["feature"] != "file_size" || json["input"] != "prop" {
                    return None;
                }
                let width = u32::try_from(json["width"].as_u64()?).ok()?;
                let minimum = u32::try_from(json["minimum"].as_u64()?).ok()?;
                let shown = json["shown"].as_bool()?;
                Some(LayoutFacts {
                    width,
                    minimum,
                    shown,
                })
            });
            Ok(Some(SelectionSnapshot {
                target,
                label,
                revision,
                snapshot: to_json(&action.data()),
                layout,
                goal,
            }))
        })
    }

    pub fn query_action(&mut self, owner: &str, target: SemanticAction) -> Result<Value, String> {
        let owner = owner.to_owned();
        self.call(move |ws, _| {
            if owner != FILES.owner {
                return Err("unauthorized".into());
            }
            ws.query_action(FILES.owner, READ_SCOPE, &target)
                .map(|snap| to_json(&snap.data()))
                .map_err(|e| e.code().to_owned())
        })
    }

    pub fn explain_action(
        &mut self,
        owner: &str,
        target: SemanticAction,
        revision: &str,
    ) -> Result<Value, String> {
        let owner = owner.to_owned();
        let revision = revision.to_owned();
        self.call(move |ws, _| {
            if owner != FILES.owner {
                return Err("unauthorized".into());
            }
            ws.explain_causal(
                FILES.owner,
                READ_SCOPE,
                &target,
                &revision,
                None,
                false,
                None,
            )
            .map(|report| to_json(&report.data()))
            .map_err(|e| e.code().to_owned())
        })
    }

    pub fn loaded_revision_for(
        &mut self,
        target: SemanticAction,
        expected_minimum: u32,
        before_revision: &str,
    ) -> Result<Option<String>, String> {
        let before = before_revision.to_owned();
        self.call(move |ws, _| {
            let current = ws
                .component_revision(FILES.owner, FILES)
                .map_err(|e| e.code().to_owned())?;
            if current == before {
                return Ok(None);
            }
            let Some(list) = ws.list(FILES.owner, "tree") else {
                return Ok(None);
            };
            let matches = list
                .rows
                .iter()
                .find(|r| r.semantic_action() == Some(&target))
                .and_then(|r| r.public_layout())
                .and_then(|raw| to_json(&raw)["minimum"].as_u64())
                .is_some_and(|m| m == u64::from(expected_minimum));
            Ok(matches.then_some(current))
        })
    }

    pub fn discard(&mut self) -> Result<(), String> {
        self.call(|_, host| {
            host.preview = None;
            Ok(())
        })
    }

    pub fn preview(
        &mut self,
        ticket: u64,
        pick: Pick,
        next: Option<u32>,
        inverse: Option<Arc<ThresholdMode>>,
    ) -> Result<Value, String> {
        let mode = next
            .map(|value| {
                ThresholdGrant::new(
                    "explorer",
                    SOURCE,
                    pick.target.clone(),
                    "file_size",
                    "SIZE_MIN_WIDTH",
                    MINIMUM,
                    &[(
                        "size",
                        value,
                        &format!("Show file sizes from {value} points"),
                    )],
                )
                .map(ThresholdMode::Apply)
            })
            .transpose()
            .map_err(|e| e.to_string())?;
        let rev = pick.revision.clone();
        let job = self.call(move |ws, host| {
            let mode = mode
                .as_ref()
                .or(inverse.as_deref())
                .ok_or("No edit to undo.")?;
            let (pending, job) = mode
                .prepare_local(ws, FILES.owner, &rev, next.map(|_| "size"), GRANTS)
                .map_err(|e| format!("Cannot preview ({e}). Inspect again."))?;
            host.job = Some(pending);
            Ok(job)
        })?;
        let mut comparisons = Vec::new();
        for width in [210, 239, 280] {
            let (old, new) = job
                .sample_width("paneWidth", width)
                .map_err(|e| format!("Cannot compare widths ({e})."))?;
            let before = sample(&old, &pick, width).ok_or("Missing original row.")?;
            let after = sample(&new, &pick, width).ok_or("Missing proposed row.")?;
            comparisons.push(json!({"width":width,"before":before,"after":after}));
        }
        let checked = job.run().map_err(|e| format!("Replay failed ({e})."))?;
        self.call(move |ws, host| {
            let preview = host
                .job
                .take()
                .ok_or("Expired preview.")?
                .finish(checked)
                .map_err(|e| e.to_string())?;
            if ws.component_revision(FILES.owner, FILES).as_ref() != Ok(&pick.revision) {
                return Err("The file tree changed. Inspect again.".into());
            }
            let sample = sample(preview.view(), &pick, pick.width).ok_or("Missing preview row.")?;
            if !comparisons
                .iter()
                .any(|row| row["width"] == pick.width && row["after"] == sample)
            {
                return Err("Width comparison disagrees with the checked preview.".into());
            }
            host.preview = Some((ticket, pick, preview));
            Ok(json!(comparisons))
        })
    }

    pub fn approve(
        &mut self,
        ticket: u64,
        source: String,
    ) -> Result<(ApprovedPatch, Option<Applied>), String> {
        self.call(move |ws, host| {
            let (_, pick, preview) = host
                .preview
                .take()
                .filter(|(id, ..)| *id == ticket)
                .ok_or("Preview expired.")?;
            let (patch, undo) = preview
                .approve(ws, &source)
                .map_err(|e| format!("Approval refused ({e}). Inspect again."))?;
            Ok((
                patch,
                undo.map(|record| Applied {
                    pick,
                    inverse: Arc::new(ThresholdMode::Undo(record)),
                }),
            ))
        })
    }
}

pub struct Applied {
    pub pick: Pick,
    pub inverse: Arc<ThresholdMode>,
}
