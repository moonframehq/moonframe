//! Closed synthetic fixture for scripts/explorer/transfer-replay. The caller
//! supplies only a measured width and a structural path from a trusted hit.
//! No live workspace, provider, user files or executable receipt payload.
use {
    moonframe_core::{
        Action, CaptureError, CaptureGrant, Data, Direction, Input, LayoutHit, Node, Stack,
        ViewCause, Workspace,
    },
    serde_json::{Value, json},
    std::{env, fs, process::ExitCode},
    tempfile::TempDir,
};

const OWNER: &str = "sidebar";
const GRANT: CaptureGrant<'static> = CaptureGrant {
    owner: OWNER,
    inputs: &["relay"],
};
const LIST: &str = "conversation-list";
const FILE: &str = "components/conversation-list.luau";
const SITE: &str = "local TIME_BELOW_MINIMUM = 0";
const QUERY: &str = "synthetic-search";
const TIME: &str = "9:42";
type Result<T> = std::result::Result<T, &'static str>;

fn require(ok: bool, reason: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(reason)
    }
}

// Same private publication as relay_shared.rs. Never accept a provider
// dump or serialize Data, nodes, diagnostics or update messages.
fn publication() -> Data {
    let row = |id: &str, name: &str, time: &str, preview: &str, color: &str| {
        Data::map([
            ("id", Data::from(id)),
            ("name", name.into()),
            ("time", time.into()),
            ("preview", preview.into()),
            ("color", color.into()),
        ])
    };
    Data::map([
        (
            "conversations",
            Data::List(vec![
                row("fake", "Example", "9:41", "Hi", "#0000ff"),
                row("b", "Bea", TIME, "Bye", "#ff0000"),
            ]),
        ),
        ("selected", "fake".into()),
        ("filter", "all".into()),
        ("search", "".into()),
    ])
}

fn fixture(width: i64) -> Result<(TempDir, Workspace, String)> {
    let temp = tempfile::tempdir().map_err(|_| "scratch")?;
    let root = temp.path();
    for dir in ["mods/sidebar", "components"] {
        fs::create_dir_all(root.join(dir)).map_err(|_| "scratch")?;
    }
    let shell = r#"return mod { view = function()
        return ui.row { grow=true, gap="none",
            ui.column { class="pane", width=WIDTH, shrink=false, ui.mount "sidebar" },
        }
    end }"#;
    fs::write(
        root.join("main.luau"),
        shell.replace("WIDTH", &width.to_string()),
    )
    .map_err(|_| "shell")?;
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for item in ["style.luau", "mods/sidebar/main.luau"] {
        fs::copy(repo.join("examples/relay").join(item), root.join(item)).map_err(|_| item)?;
    }
    for item in [
        "avatar",
        "count-bubble",
        LIST,
        "kbd",
        "pill-tabs",
        "search-field",
    ] {
        let file = format!("components/{item}.luau");
        fs::copy(repo.join("app").join(&file), root.join(file)).map_err(|_| item)?;
    }
    let before = fs::read_to_string(root.join(FILE)).map_err(|_| LIST)?;
    require(before.matches(SITE).count() == 1, "ambiguous minimum")?;
    let mut ws = Workspace::open_for_window(root, false, None, [("messaging".into(), true)].into());
    require(ws.problems().is_empty(), "fixture load")?;
    ws.set_host("relay", publication());
    Ok((temp, ws, before))
}

fn stack(node: &Node) -> Result<&Stack> {
    match node {
        Node::Stack(s) => Ok(s),
        _ => Err("stack"),
    }
}

fn at<'a>(mut node: &'a Node, path: &[usize]) -> Result<&'a Node> {
    for index in path {
        node = stack(node)?.children.get(*index).ok_or("path")?;
    }
    Ok(node)
}

fn root(ws: &Workspace) -> Result<&Node> {
    ws.slot(OWNER).and_then(|s| s.view()).ok_or("sidebar")
}

fn cause(ws: &Workspace) -> Result<String> {
    match ws.slot(OWNER).and_then(|s| s.view_cause()) {
        Some(c @ (ViewCause::Update | ViewCause::Load)) => Ok(c.to_string()),
        _ => Err("draw cause"),
    }
}

fn revision(ws: &Workspace) -> Result<String> {
    ws.component_revision(OWNER, GRANT)
        .map_err(CaptureError::code)
}

// Check the actual timestamp parent independently of the declared decision.
fn decision(row: &Node) -> Result<Value> {
    let layout = row.public_layout().ok_or("decision")?;
    require(
        layout.get("feature").and_then(Data::as_str) == Some("time_inline")
            && row.semantic_action().is_none()
            && !stack(row)?.selected,
        "private target",
    )?;
    let body = stack(at(row, &[1])?)?;
    let line = stack(at(row, &[1, 0])?)?;
    let time = |n: &Node| matches!(n,Node::Text(t) if t.text == TIME);
    let inline = line.children.iter().any(time);
    let below = body.children.get(1).is_some_and(time);
    require(
        body.direction == Direction::Column
            && line.direction == Direction::Row
            && inline != below
            && layout.get("shown").and_then(Data::as_bool) == Some(inline),
        "timestamp parent",
    )?;
    let input = match layout.get("input").and_then(Data::as_str) {
        Some("unknown") => "unknown",
        Some("measured") => "measured",
        _ => return Err("width input"),
    };
    let comparison = match layout.get("comparison").and_then(Data::as_str) {
        Some("<") => Some("<"),
        Some(">=") => Some(">="),
        None => None,
        _ => return Err("comparison"),
    };
    let number = |key| layout.get(key).and_then(Data::as_i64);
    Ok(
        json!({"feature":"time_inline", "input":input, "width":number("width"),
        "minimum":number("minimum").ok_or("minimum")?, "comparison":comparison,
        "owner_line":number("line").ok_or("owner line")?, "shown":inline,
        "parent":if inline {"name-row"} else {"body-column"}}),
    )
}

fn measure(ws: &mut Workspace, width: i64) -> Result<()> {
    let pane = stack(at(ws.shell().view().ok_or("shell")?, &[0])?)?;
    require(
        pane.frame.width == Some(width as f32) && !pane.frame.shrink,
        "pane constraint",
    )?;
    let probe = stack(at(root(ws)?, &[1])?)?;
    let edges = probe.frame.float.ok_or("probe offsets")?;
    require(
        edges.left == Some(0.) && edges.right == Some(0.) && probe.frame.height == Some(0.),
        "probe span",
    )?;
    let Some(Action::Send {
        to: None,
        msg: Data::Map(mut msg),
    }) = probe.measure.clone()
    else {
        return Err("probe message");
    };
    require(msg.get("pane") == Some(&Data::Bool(true)), "probe tag")?;
    msg.insert("width".into(), width.into());
    ws.send(OWNER, OWNER, Data::Map(msg));
    require(
        ws.slot(OWNER)
            .and_then(|s| s.state_field("paneWidth"))
            .and_then(|v| v.as_i64())
            == Some(width),
        "paneWidth state",
    )
}

fn search(node: &Node) -> Option<&Data> {
    match node {
        Node::Input(input) => input.change.as_ref(),
        Node::Stack(s) => s.children.iter().find_map(search),
        _ => None,
    }
}

fn intercept(ws: &mut Workspace) -> Result<usize> {
    require(!ws.has_outgoing(), "unexpected effect")?;
    let event = Input::message(search(root(ws)?).ok_or("search change")?, QUERY);
    ws.send(OWNER, OWNER, event);
    let pending = ws.take_outbox();
    require(
        pending
            == [(
                "relay".into(),
                OWNER.into(),
                Data::map([("cmd", Data::from("set_search")), ("query", QUERY.into())]),
            )]
            && !ws.has_outgoing(),
        "search effect",
    )?;
    Ok(pending.len())
}

fn run(width: i64, path: &[usize]) -> Result<Value> {
    let (dir, mut ws, before) = fixture(width)?;
    let unknown = decision(at(root(&ws)?, path)?)?;
    require(
        unknown["input"] == "unknown"
            && unknown["width"].is_null()
            && unknown["comparison"].is_null(),
        "unknown fallback",
    )?;
    let prior = revision(&ws)?;
    measure(&mut ws, width)?;
    let hit = LayoutHit::record(&ws, OWNER, at(root(&ws)?, path)?).ok_or("hit")?;
    require(
        matches!(
            hit.resolve(&ws, CaptureGrant {
                owner: OWNER,
                inputs: &[]
            }),
            Err(CaptureError::Denied)
        ),
        "missing grant",
    )?;
    let (picked, row) = hit.resolve(&ws, GRANT).map_err(CaptureError::code)?;
    let original = decision(row)?;
    require(
        prior != picked && original["width"] == width && original["input"] == "measured",
        "measurement",
    )?;
    let update = cause(&ws)?;
    let capture = ws
        .capture_component(OWNER, picked, GRANT)
        .map_err(CaptureError::code)?;
    let after = before.replace(SITE, "local TIME_BELOW_MINIMUM = 280");
    let picked = capture.revision();
    let draws = [(&capture, GRANT)];
    let job = ws
        .prepare_component_change(LIST, &before, &after, &draws)
        .map_err(CaptureError::code)?;
    let mut candidate = None;
    let views = job
        .run_inert(|_, old, new| {
            let layout = |tree: &Node| stack(at(tree, path).ok()?).ok()?.extras.layout.clone();
            let first = layout(&old).ok_or(CaptureError::Missing)?;
            let second = layout(new).ok_or(CaptureError::Missing)?;
            if !matches!(
                first.threshold_transition(&second, "time_inline", 0, 280),
                Some((_, _, true))
            ) {
                return Err(CaptureError::Unsupported);
            }
            candidate = Some(new.clone());
            Ok(())
        })
        .map_err(CaptureError::code)?;
    let preview = at(views.first().ok_or("preview")?.view(), path)?;
    require(stack(preview)?.action.is_none(), "active preview")?;
    let projected = decision(preview)?;
    ws.checked_component_path(LIST, &before, &draws)
        .map_err(CaptureError::code)?;
    fs::write(dir.path().join(FILE), after).map_err(|_| "scratch reload")?;
    ws.reload();
    let loaded = revision(&ws)?;
    require(
        loaded != picked && matches!(hit.resolve(&ws, GRANT), Err(CaptureError::Stale)),
        "stale hit",
    )?;
    require(
        candidate.as_ref() == Some(root(&ws)?),
        "candidate != loaded",
    )?;
    let result = decision(at(root(&ws)?, path)?)?;
    require(projected == result, "inert != loaded")?;
    let reload = cause(&ws)?;
    let sends = intercept(&mut ws)?;
    Ok(json!({
        "unmeasured":{"revision":prior,"decision":unknown},
        "measure":{"from":prior,"to":picked,"pane":width,"probe":[1],"paneWidth":width},
        "pick":{"revision":picked,"path":path,"cause":update,"decision":original},
        "preview":{"base":picked,"decision":projected,"inert":true},
        "loaded":{"base":picked,"revision":loaded,"cause":reload,"decision":result,"full_tree_equal":true},
        "search_probe":{"from":loaded,"intercepted":sends,"delivered":0},
    }))
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let width = args.next().and_then(|s| s.parse::<i64>().ok());
    let path = args
        .next()
        .filter(|s| s.len() <= 64)
        .and_then(|s| serde_json::from_str::<Vec<usize>>(&s).ok());
    let result = match (width, path) {
        (Some(w @ (260 | 280 | 320)), Some(p)) if args.next().is_none() => run(w, &p),
        _ => Err("measurement or path"),
    };
    match result {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        },
        Err(reason) => {
            eprintln!("unavailable: {reason}");
            ExitCode::FAILURE
        },
    }
}
