//! Unified opt-in `--agent` / `--agent-stdio` / `--agent-socket <path>`
//! attachment for GPUI and Rune windows.
//!
//! Disabled by default and refused in sealed builds. Runs protocol I/O and
//! candidate replays strictly off the UI thread, wakes the window only while
//! serving a request (zero idle redraws), and reuses `ReviewBridge`,
//! `ReviewController`, `LayoutReviewAdapter`, `ThresholdReviewAdapter`, and
//! `WindowAgent::with_causal_inspection`.

use {
    super::{
        discover::HostState,
        session::{SharedBridge, serve_ndjson},
    },
    moonframe_core::{ActionPermission, CaptureGrant, LayoutObservation, SemanticAction},
    moonframe_providers::window_agent::{AgentClient, WindowAgent, review::ReviewBridge},
    std::{
        io,
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    },
};
#[cfg(unix)]
use {
    serde_json::{Value, json},
    std::{
        fs,
        io::{BufRead, BufReader, Write},
        path::Path,
    },
};

pub(super) const MAX_GOAL_BYTES: usize = 512;

/// Where the opt-in unified `--agent` protocol listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentTransport {
    Stdio,
    #[cfg(unix)]
    Socket(PathBuf),
}

/// Parsed CLI configuration for opt-in `--agent` attachment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentConfig {
    pub transport: AgentTransport,
    pub goal: Option<String>,
    #[cfg(unix)]
    pub review_socket: Option<PathBuf>,
}

/// Optional explicit Inspect Element pick forwarded by a renderer host.
#[derive(Clone, Debug)]
pub(crate) struct RecordedPick {
    pub(crate) owner: String,
    pub(crate) action: Option<(String, SemanticAction)>,
    pub(crate) layout: Option<LayoutObservation>,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
// Native picking and ReviewBridge workspace callbacks run on the window
// thread. Keep separate renderer/test threads from sharing inspection picks.
thread_local! {
    static PICK_GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static LAST_PICK: std::cell::RefCell<Option<RecordedPick>> = const {
        std::cell::RefCell::new(None)
    };
}

#[allow(dead_code)]
pub(crate) fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn record_pick(pick: RecordedPick) {
    if !is_active() {
        return;
    }
    clear_pick();
    LAST_PICK.with(|slot| *slot.borrow_mut() = Some(pick));
}

pub(crate) fn clear_pick() {
    LAST_PICK.with(|slot| *slot.borrow_mut() = None);
    PICK_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
}

pub(super) fn pick_generation() -> u64 {
    PICK_GENERATION.with(std::cell::Cell::get)
}

pub(super) fn current_pick() -> Option<RecordedPick> {
    LAST_PICK.with(|slot| slot.borrow().clone())
}

/// Build a read-only `WindowAgent` with Track 3 v2 causal inspection enabled.
pub fn causal_window_agent(grant: CaptureGrant<'_>) -> (WindowAgent, AgentClient) {
    let (agent, client) = WindowAgent::new(grant);
    (
        agent
            .with_actions(ActionPermission::Read)
            .with_causal_inspection(),
        client,
    )
}

/// Extract `--agent`, `--agent-stdio`, or `--agent-socket <path>` from `argv`.
/// Stops before subcommands so `moonframe pane new --agent NAME` stays intact.
/// Always refused in sealed builds.
pub fn parse_cli(argv: Vec<String>) -> Result<(Vec<String>, Option<AgentConfig>), String> {
    let mut rest = Vec::with_capacity(argv.len());
    let mut transport: Option<AgentTransport> = None;
    let mut seen_dir = false;
    let mut i = 0;

    while i < argv.len() {
        let arg = &argv[i];
        if arg == "--" {
            rest.extend(argv[i..].iter().cloned());
            break;
        }
        if !arg.starts_with('-') {
            if is_subcommand(arg, argv.get(i + 1).map(String::as_str), seen_dir) {
                rest.extend(argv[i..].iter().cloned());
                break;
            }
            seen_dir = true;
            rest.push(arg.clone());
            i += 1;
            continue;
        }
        if let Some(next_transport) = parse_agent_flag(arg, argv.get(i + 1), &mut i)? {
            if cfg!(feature = "sealed") {
                return Err("a sealed executable does not allow --agent attachment".to_owned());
            }
            if transport.is_some() {
                return Err(
                    "choose only one of --agent, --agent-stdio, or --agent-socket".to_owned(),
                );
            }
            transport = Some(next_transport);
            continue;
        }
        rest.push(arg.clone());
        if takes_following_value(arg)
            && let Some(val) = argv.get(i + 1)
        {
            rest.push(val.clone());
            i += 2;
        } else {
            i += 1;
        }
    }

    let config = transport.map(|transport| AgentConfig {
        transport,
        goal: read_env_goal(),
        #[cfg(unix)]
        review_socket: std::env::var_os("MOONFRAME_AGENT_REVIEW_SOCKET")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
    });
    Ok((rest, config))
}

fn parse_agent_flag(
    arg: &str,
    next: Option<&String>,
    i: &mut usize,
) -> Result<Option<AgentTransport>, String> {
    if arg == "--agent" || arg == "--agent-stdio" {
        *i += 1;
        return Ok(Some(AgentTransport::Stdio));
    }
    let path = if arg == "--agent-socket" {
        let val = next
            .filter(|p| !p.trim().is_empty())
            .ok_or_else(|| "--agent-socket needs a socket path".to_owned())?;
        *i += 2;
        Some(PathBuf::from(val))
    } else if let Some(val) = arg.strip_prefix("--agent-socket=") {
        if val.trim().is_empty() {
            return Err("--agent-socket needs a socket path".to_owned());
        }
        *i += 1;
        Some(PathBuf::from(val))
    } else {
        None
    };
    let Some(path) = path else {
        return Ok(None);
    };
    #[cfg(unix)]
    {
        Ok(Some(AgentTransport::Socket(path)))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err("--agent-socket is only supported on Unix".to_owned())
    }
}

fn is_subcommand(word: &str, next: Option<&str>, seen_dir: bool) -> bool {
    match word {
        "pane" | "panes" | "mod" | "mods" | "history" | "doctor" | "init" | "bundle" => !seen_dir,
        "app" | "apps" => {
            !seen_dir
                && matches!(
                    next,
                    Some("list" | "install" | "link" | "remove" | "update" | "info" | "help")
                )
        },
        "mockup" | "mockups" => {
            !seen_dir
                && matches!(
                    next,
                    Some("check" | "render" | "page" | "open" | "close" | "help")
                )
        },
        "variants" | "variant" => matches!(
            next,
            Some("new" | "check" | "draw" | "page" | "open" | "watch" | "try" | "apply" | "help")
        ),
        _ => false,
    }
}

fn takes_following_value(flag: &str) -> bool {
    matches!(
        flag,
        "--user"
            | "--profile"
            | "--component"
            | "--snap"
            | "--size"
            | "--scale"
            | "--at"
            | "--script"
    )
}

fn read_env_goal() -> Option<String> {
    let raw = std::env::var("MOONFRAME_AGENT_GOAL").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_GOAL_BYTES
        || trimmed.chars().any(|c| c.is_control() && c != '\n')
    {
        return None;
    }
    Some(trimmed.to_owned())
}

#[cfg(unix)]
fn bind_private_socket(path: &Path) -> Result<std::os::unix::net::UnixListener, String> {
    use std::os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    };
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
            return Err(format!(
                "refusing to overwrite non-socket path {}",
                path.display()
            ));
        }
        if UnixStream::connect(path).is_ok() {
            return Err(format!("agent socket {} is already in use", path.display()));
        }
        fs::remove_file(path)
            .map_err(|e| format!("cannot remove stale socket {}: {e}", path.display()))?;
    }
    let listener = UnixListener::bind(path)
        .map_err(|e| format!("cannot bind agent socket {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot secure agent socket {}: {e}", path.display()))?;
    Ok(listener)
}

#[cfg(unix)]
fn verify_review_socket(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let my_uid = tempfile::tempfile()
        .and_then(|f| f.metadata())
        .map(|m| m.uid())
        .map_err(|e| format!("cannot determine current user id: {e}"))?;
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot stat review socket {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
        return Err(format!(
            "refusing non-socket or symlink review socket {}",
            path.display()
        ));
    }
    if meta.uid() != my_uid {
        return Err(format!(
            "refusing review socket {} owned by another user",
            path.display()
        ));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(format!(
            "refusing review socket {} with group/world permissions",
            path.display()
        ));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| format!("review socket {} has no parent directory", path.display()))?;
    let pmeta = fs::symlink_metadata(parent)
        .map_err(|e| format!("cannot stat review socket parent {}: {e}", parent.display()))?;
    if pmeta.file_type().is_symlink() || !pmeta.is_dir() {
        return Err(format!(
            "refusing review socket under symlink or non-directory {}",
            parent.display()
        ));
    }
    let pmode = pmeta.mode();
    let sticky = pmode & 0o1000 != 0;
    if !sticky && ((pmode & 0o002 != 0) || (pmeta.uid() != my_uid && pmode & 0o020 != 0)) {
        return Err(format!(
            "refusing review socket in writable shared directory {}",
            parent.display()
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn start_review_socket(path: PathBuf, shared: Arc<SharedBridge>) -> Result<(), String> {
    use std::os::unix::net::UnixStream;
    verify_review_socket(&path)?;
    let stream = UnixStream::connect(&path)
        .map_err(|e| format!("cannot connect review socket {}: {e}", path.display()))?;
    let mut writer = stream
        .try_clone()
        .map_err(|e| format!("cannot clone review socket: {e}"))?;
    thread::Builder::new()
        .name("moonframe-agent-review".into())
        .spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
                let reply = match serde_json::from_str::<Value>(&line) {
                    Ok(cmd) => shared.handle_review_command(&cmd),
                    Err(_) => json!({"ok": false, "error": "invalid json"}),
                };
                if writeln!(writer, "{reply}").is_err() || writer.flush().is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Attach the opt-in `--agent` session to a window before launch.
/// Returns a [`WindowAgent`] wired through [`ReviewBridge`] with zero idle work.
pub fn attach(config: AgentConfig) -> Result<WindowAgent, String> {
    if cfg!(feature = "sealed") {
        return Err("a sealed executable does not allow --agent attachment".to_owned());
    }
    #[cfg(unix)]
    let reviewer_attached = config.review_socket.is_some();
    #[cfg(not(unix))]
    let reviewer_attached = false;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut state = HostState::new(config.goal, reviewer_attached);
    #[cfg(unix)]
    let listener = match &config.transport {
        AgentTransport::Stdio => None,
        AgentTransport::Socket(path) => {
            let listener = bind_private_socket(path)?;
            state.set_socket_cleanup(path.clone());
            Some(listener)
        },
    };
    let (agent, bridge) = ReviewBridge::connect_with(state);
    let shared = Arc::new(SharedBridge::new(bridge));
    ACTIVE.store(true, Ordering::Relaxed);

    #[cfg(unix)]
    if let Some(review_path) = config.review_socket {
        start_review_socket(review_path, Arc::clone(&shared))?;
    }

    match config.transport {
        AgentTransport::Stdio => {
            let worker = Arc::clone(&shared);
            thread::Builder::new()
                .name("moonframe-agent".into())
                .spawn(move || serve_ndjson(&worker, io::stdin().lock(), io::stdout().lock()))
                .map_err(|e| format!("cannot start agent thread: {e}"))?;
        },
        #[cfg(unix)]
        AgentTransport::Socket(_) => {
            let worker = Arc::clone(&shared);
            let Some(listener) = listener else {
                return Err("agent socket listener missing".to_owned());
            };
            thread::Builder::new()
                .name("moonframe-agent-socket".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        if let Ok(writer) = stream.try_clone() {
                            serve_ndjson(&worker, BufReader::new(stream), writer);
                        }
                    }
                })
                .map_err(|e| format!("cannot start agent socket thread: {e}"))?;
        },
    }
    Ok(agent)
}

/// Direct in-process harness for unit/integration tests without spawning stdio.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn connect_in_process(goal: Option<String>) -> (WindowAgent, Arc<SharedBridge>) {
    connect_in_process_with_reviewer(goal, true)
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn connect_in_process_for_test() -> (WindowAgent, Arc<SharedBridge>) {
    ACTIVE.store(true, Ordering::Relaxed);
    connect_in_process_with_reviewer(None, false)
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn clear_pick_for_test() {
    ACTIVE.store(false, Ordering::Relaxed);
    clear_pick();
}

#[cfg(test)]
#[allow(dead_code)]
fn connect_in_process_with_reviewer(
    goal: Option<String>,
    reviewer_attached: bool,
) -> (WindowAgent, Arc<SharedBridge>) {
    let (agent, bridge) = ReviewBridge::connect_with(HostState::new(goal, reviewer_attached));
    (agent, Arc::new(SharedBridge::new(bridge)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod inspector {
        include!("inspector_tests.rs");
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod publication {
        include!("publication_tests.rs");
    }

    use {
        super::*,
        moonframe_core::{Data, Workspace},
        std::{
            sync::mpsc,
            time::{Duration, Instant},
        },
    };
    #[cfg(not(unix))]
    use {
        serde_json::{Value, json},
        std::{fs, path::Path},
    };

    const RELAY_FORBIDDEN: &[&str] = &[
        ".luau",
        "TIME_BELOW_MINIMUM",
        "conversation-list",
        "sidebar#",
        "select_chat",
        "\"owner\"",
        "\"id\"",
        "\"action\"",
        "\"source\"",
        "\"path\"",
        "Ana Souza",
        "Kenji Mori",
        "4819#",
        "Train tickets",
        "Unsent secret draft",
        "9:41",
    ];

    fn assert_no_relay_leak(value: &Value) {
        let raw = value.to_string();
        for token in RELAY_FORBIDDEN {
            assert!(!raw.contains(token), "leaked {token:?} in {raw}");
        }
    }

    fn stage_relay(width: u32) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir_all(root.join("mods/sidebar")).unwrap();
        fs::create_dir_all(root.join("mods/thread")).unwrap();
        fs::create_dir_all(root.join("components")).unwrap();
        fs::copy(
            repo.join("examples/relay/mods/sidebar/main.luau"),
            root.join("mods/sidebar/main.luau"),
        )
        .unwrap();
        fs::copy(
            repo.join("examples/relay/style.luau"),
            root.join("style.luau"),
        )
        .unwrap();
        fs::write(
            root.join("mods/thread/main.luau"),
            r#"return mod {
                init = function() return { draft = "Unsent secret draft" } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.draft ~= nil then state.draft = msg.draft end
                end,
                view = function(state)
                    return ui.column { ui.input { id = "relay-draft", value = state.draft } }
                end,
            }"#,
        )
        .unwrap();
        for name in [
            "avatar",
            "confirm",
            "conversation-list",
            "count-bubble",
            "dialog",
            "kbd",
            "pill-tabs",
            "search-field",
        ] {
            fs::copy(
                repo.join(format!("app/components/{name}.luau")),
                root.join(format!("components/{name}.luau")),
            )
            .unwrap();
        }
        fs::write(
            root.join("main.luau"),
            format!(
                "return mod {{ view = function() return ui.row {{ grow = true, gap = 'none', \
                 ui.column {{ width = {width}, shrink = false, ui.mount 'sidebar' }}, \
                 ui.column {{ grow = true, ui.mount 'thread' }} }} end }}"
            ),
        )
        .unwrap();
        let orig = fs::read_to_string(root.join("components/conversation-list.luau")).unwrap();
        (dir, orig)
    }

    fn seed_relay(ws: &mut Workspace, width: u32) {
        assert!(
            ws.problems().is_empty(),
            "workspace problems: {:?}",
            ws.problems()
        );
        ws.send(
            "sidebar",
            "sidebar",
            Data::map([("pane", true.into()), ("width", i64::from(width).into())]),
        );
        ws.set_host(
            "relay",
            Data::map([
                (
                    "conversations",
                    Data::List(vec![
                        Data::map([
                            ("id", "ana".into()),
                            ("name", "Ana Souza".into()),
                            (
                                "preview",
                                "Train tickets & gate code: 4819# — platform 4 at 9:10 AM.".into(),
                            ),
                            ("time", "9:41".into()),
                            ("online", true.into()),
                            ("verified", true.into()),
                        ]),
                        Data::map([
                            ("id", "kenji".into()),
                            ("name", "Kenji Mori".into()),
                            ("preview", "Photos from Saturday".into()),
                            ("time", "Tue".into()),
                            ("unread", 3_i64.into()),
                        ]),
                    ]),
                ),
                ("selected", "ana".into()),
                ("filter", "all".into()),
                ("search", "".into()),
            ]),
        );
    }

    fn run_on_worker<T: Send + 'static>(
        ws: &mut Workspace,
        agent: &mut WindowAgent,
        wakes: &mpsc::Receiver<()>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let _ = tx.send(work());
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            while wakes.try_recv().is_ok() {
                let _ = agent.drain_live(ws);
            }
            if let Ok(result) = rx.try_recv() {
                let _ = handle.join();
                return result;
            }
            if handle.is_finished() {
                let _ = handle.join();
                panic!("worker panicked before sending result");
            }
            assert!(Instant::now() < deadline, "worker timed out");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn cli_parses_agent_flags_and_preserves_pane_subcommand() {
        let words = |s: &[&str]| s.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        let (rest, cfg) = parse_cli(words(&["--no-user", "examples/relay"])).unwrap();
        assert!(cfg.is_none());
        assert_eq!(rest, ["--no-user", "examples/relay"]);

        let (rest, cfg) = parse_cli(words(&["pane", "new", "--agent", "codex"])).unwrap();
        assert!(cfg.is_none());
        assert_eq!(rest, ["pane", "new", "--agent", "codex"]);

        if cfg!(feature = "sealed") {
            assert!(parse_cli(words(&["--agent"])).is_err());
            assert!(parse_cli(words(&["--agent-stdio"])).is_err());
            assert!(parse_cli(words(&["--agent-socket", "/tmp/a.sock"])).is_err());
            return;
        }

        let (rest, cfg) = parse_cli(words(&["--agent", "--no-user"])).unwrap();
        assert_eq!(cfg.unwrap().transport, AgentTransport::Stdio);
        assert_eq!(rest, ["--no-user"]);

        let (rest, cfg) = parse_cli(words(&["--agent-stdio", "--profile", "relay"])).unwrap();
        assert_eq!(cfg.unwrap().transport, AgentTransport::Stdio);
        assert_eq!(rest, ["--profile", "relay"]);

        #[cfg(unix)]
        {
            let (rest, cfg) =
                parse_cli(words(&["--agent-socket", "/tmp/mf-test.sock", "--no-user"])).unwrap();
            assert_eq!(
                cfg.unwrap().transport,
                AgentTransport::Socket(PathBuf::from("/tmp/mf-test.sock"))
            );
            assert_eq!(rest, ["--no-user"]);

            let (_, cfg) = parse_cli(words(&["--agent-socket=/tmp/mf-eq.sock"])).unwrap();
            assert_eq!(
                cfg.unwrap().transport,
                AgentTransport::Socket(PathBuf::from("/tmp/mf-eq.sock"))
            );
        }

        assert!(parse_cli(words(&["--agent", "--agent-socket", "/tmp/x.sock"])).is_err());
        assert!(parse_cli(words(&["--agent-socket"])).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_is_0600_refuses_symlinks_and_cleans_up_on_drop() {
        if cfg!(feature = "sealed") {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::Builder::new()
            .prefix("mf-uag-")
            // A folder others can write to is refused, whatever the umask.
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let regular = tmp.path().join("plain.txt");
        fs::write(&regular, "keep").unwrap();
        assert!(bind_private_socket(&regular).is_err());

        let sym = tmp.path().join("sym.sock");
        std::os::unix::fs::symlink(&regular, &sym).unwrap();
        assert!(bind_private_socket(&sym).is_err());
        assert!(verify_review_socket(&regular).is_err());
        assert!(verify_review_socket(&sym).is_err());

        let review_sock = tmp.path().join("review.sock");
        let _review_listener = std::os::unix::net::UnixListener::bind(&review_sock).unwrap();
        fs::set_permissions(&review_sock, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(verify_review_socket(&review_sock).is_err());
        fs::set_permissions(&review_sock, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(verify_review_socket(&review_sock).is_ok());
        let review_sym = tmp.path().join("review-sym.sock");
        std::os::unix::fs::symlink(&review_sock, &review_sym).unwrap();
        assert!(verify_review_socket(&review_sym).is_err());

        let sock = tmp.path().join("agent.sock");
        let agent = attach(AgentConfig {
            transport: AgentTransport::Socket(sock.clone()),
            goal: None,
            review_socket: None,
        })
        .unwrap();
        let mode = fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        drop(agent);
        assert!(!sock.exists());
    }

    #[test]
    fn relay_wide_control_and_full_review_lifecycle_preserve_privacy_and_draft() {
        // 1. Wide 320 pt negative control: zero edit_site offers, zero proposals, zero leaks.
        let caps = std::collections::BTreeMap::from([("messaging".to_owned(), true)]);
        let (wide_dir, wide_orig) = stage_relay(320);
        let mut wide_ws =
            Workspace::open_with_capabilities(wide_dir.path(), false, None, caps.clone());
        seed_relay(&mut wide_ws, 320);
        let (mut wide_agent, wide_bridge) =
            connect_in_process(Some("Keep the time visible in a narrow sidebar.".into()));
        let (wtx, wrx) = mpsc::channel();
        wide_agent.install(
            &mut wide_ws,
            Arc::new(move || {
                let _ = wtx.send(());
            }),
        );

        let b = Arc::clone(&wide_bridge);
        let (desc, status, picked, exp, refused) =
            run_on_worker(&mut wide_ws, &mut wide_agent, &wrx, move || {
                let desc = b.handle_wire(&json!({"method": "describe"}));
                let status = b.handle_wire(&json!({"method": "status"}));
                let picked = b.handle_wire(&json!({"method": "picked"}));
                let rev = status["revision"].as_str().unwrap().to_owned();
                let exp = b.handle_wire(&json!({"method": "explain", "revision": rev}));
                let refused = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
                (desc, status, picked, exp, refused)
            });
        for v in [&desc, &status, &picked, &exp, &refused] {
            assert_no_relay_leak(v);
        }
        assert_eq!(desc["scope"], "picked_layout");
        assert_eq!(desc["action_permission"], "none");
        assert!(desc.get("edit_site").is_none());
        assert_eq!(exp["version"], 2);
        assert_eq!(exp["declared"]["layout"]["width"], 320);
        assert_eq!(refused["error"]["code"], "denied");
        assert_eq!(
            fs::read_to_string(wide_dir.path().join("components/conversation-list.luau")).unwrap(),
            wide_orig
        );

        // 1b. Narrow 260 pt without an attached reviewer: omits edit_site and refuses propose_site.
        let (ro_dir, _) = stage_relay(260);
        let mut ro_ws = Workspace::open_with_capabilities(ro_dir.path(), false, None, caps.clone());
        seed_relay(&mut ro_ws, 260);
        let (mut ro_agent, ro_bridge) = connect_in_process_with_reviewer(None, false);
        let (rtx, rrx) = mpsc::channel();
        ro_agent.install(
            &mut ro_ws,
            Arc::new(move || {
                let _ = rtx.send(());
            }),
        );
        let b = Arc::clone(&ro_bridge);
        let (ro_desc, ro_refused) = run_on_worker(&mut ro_ws, &mut ro_agent, &rrx, move || {
            let desc = b.handle_wire(&json!({"method": "describe"}));
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let refused = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
            (desc, refused)
        });
        assert!(ro_desc.get("edit_site").is_none());
        assert!(
            !ro_desc["requests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["method"] == "propose_site")
        );
        assert_eq!(ro_refused["error"]["code"], "unsupported");

        // 2. Narrow 260 pt full journey: reject -> conflict -> stale -> approve -> reload -> selective undo.
        let (dir, orig) = stage_relay(260);
        let mut ws = Workspace::open_with_capabilities(dir.path(), false, None, caps);
        seed_relay(&mut ws, 260);
        let (mut agent, bridge) =
            connect_in_process(Some("Keep the time visible in a narrow sidebar.".into()));
        let (tx, rx) = mpsc::channel();
        agent.install(
            &mut ws,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );

        // Discover, explain (v2 causal), propose -> confirm.luau check -> reject.
        let b = Arc::clone(&bridge);
        let (desc, exp, ack1, summary, confirm, out1) =
            run_on_worker(&mut ws, &mut agent, &rx, move || {
                let desc = b.handle_wire(&json!({"method": "describe"}));
                let status = b.handle_wire(&json!({"method": "status"}));
                let rev = status["revision"].as_str().unwrap().to_owned();
                let exp = b.handle_wire(&json!({"method": "explain", "revision": rev}));
                let ack = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
                let summary = b.handle_review_command(&json!({"review": "summary"}));
                let confirm = b.handle_review_command(&json!({"review": "check_confirm_shell"}));
                let rej = b.handle_review_command(&json!({"review": "reject"}));
                assert_eq!(rej["ok"], true);
                let out = b.handle_wire(&json!({
                    "method": "outcome",
                    "proposal": ack["proposal"].as_str().unwrap(),
                    "revision": rev,
                }));
                (desc, exp, ack, summary, confirm, out)
            });
        for v in [&desc, &exp, &ack1, &summary["summary"], &out1] {
            assert_no_relay_leak(v);
        }
        assert_eq!(desc["edit_site"]["next"], 280);
        assert_eq!(exp["version"], 2);
        assert_eq!(exp["declared"]["layout"]["width"], 260);
        assert_eq!(confirm["rendered"], true);
        assert_eq!(out1["state"], "denied");
        assert_eq!(
            fs::read_to_string(dir.path().join("components/conversation-list.luau")).unwrap(),
            orig
        );

        // Conflict guard: disk changed before approval -> conflict receipt, 0 writes.
        let b = Arc::clone(&bridge);
        let (conflict_reply, conflict_out) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let ack = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
            let reply =
                b.handle_review_command(&json!({"review": "approve", "simulate_conflict": true}));
            let out = b.handle_wire(&json!({
                "method": "outcome",
                "proposal": ack["proposal"].as_str().unwrap(),
                "revision": rev,
            }));
            (reply, out)
        });
        assert_eq!(conflict_reply["error"], "conflict");
        assert_eq!(conflict_out["state"], "conflict");

        // Stale guard: live sidebar mutates while proposal is pending -> stale refusal, 0 writes.
        let b = Arc::clone(&bridge);
        let (stale_rev, stale_prop) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let ack = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
            (rev, ack["proposal"].as_str().unwrap().to_owned())
        });
        ws.send(
            "sidebar",
            "sidebar",
            Data::map([("pane", true.into()), ("width", 261_i64.into())]),
        );
        let b = Arc::clone(&bridge);
        let (stale_reply, stale_out) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let reply = b.handle_review_command(&json!({"review": "approve"}));
            let out = b.handle_wire(&json!({
                "method": "outcome",
                "proposal": stale_prop,
                "revision": stale_rev,
            }));
            (reply, out)
        });
        assert_eq!(stale_reply["error"], "stale");
        assert_eq!(stale_out["error"]["code"], "stale");
        assert_eq!(
            fs::read_to_string(dir.path().join("components/conversation-list.luau")).unwrap(),
            orig
        );

        // Approve -> commit_reviewed -> reload -> verify loaded + post-reload explain + draft intact.
        let b = Arc::clone(&bridge);
        let (apply_rev, apply_prop, approved) =
            run_on_worker(&mut ws, &mut agent, &rx, move || {
                let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let ack = b.handle_wire(&json!({"method": "propose_site", "revision": rev}));
                let ok = b.handle_review_command(&json!({"review": "approve"}));
                (rev, ack["proposal"].as_str().unwrap().to_owned(), ok)
            });
        assert_eq!(approved["ok"], true, "{approved}");
        ws.reload();
        let b = Arc::clone(&bridge);
        let (loaded, after_exp, undo_desc) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let out = b.handle_wire(&json!({
                "method": "outcome",
                "proposal": apply_prop,
                "revision": apply_rev,
            }));
            let new_rev = out["loaded_revision"].as_str().unwrap().to_owned();
            let exp = b.handle_wire(&json!({"method": "explain", "revision": new_rev}));
            let desc = b.handle_wire(&json!({"method": "describe"}));
            (out, exp, desc)
        });
        assert_eq!(loaded["state"], "loaded");
        assert_eq!(loaded["draw"], "unobserved");
        assert_eq!(loaded["presentation"], "unsupported");
        assert_eq!(after_exp["declared"]["layout"]["minimum"], 280);
        assert_eq!(after_exp["declared"]["layout"]["shown"], false);
        assert_eq!(undo_desc["edit_site"]["mode"], "undo");
        assert_eq!(
            ws.slot("thread").unwrap().state_field("draft"),
            Some(Data::from("Unsent secret draft"))
        );

        // Rejecting an undo proposal must preserve undo so a retry still succeeds.
        let b = Arc::clone(&bridge);
        let (rej_desc, rej_ok) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let ack = b.handle_wire(&json!({"method": "propose_site_undo", "revision": rev}));
            assert_eq!(ack["proposed"], true, "{ack}");
            let rej = b.handle_review_command(&json!({"review": "reject"}));
            let desc = b.handle_wire(&json!({"method": "describe"}));
            (desc, rej)
        });
        assert_eq!(rej_ok["ok"], true, "{rej_ok}");
        assert_eq!(rej_desc["edit_site"]["mode"], "undo");

        // Selective undo -> approve -> reload -> exact bytes restored + draft still intact.
        let b = Arc::clone(&bridge);
        let (undo_rev, undo_prop, undo_ok) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let rev = b.handle_wire(&json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let ack = b.handle_wire(&json!({"method": "propose_site_undo", "revision": rev}));
            let ok = b.handle_review_command(&json!({"review": "approve"}));
            (rev, ack["proposal"].as_str().unwrap().to_owned(), ok)
        });
        assert_eq!(undo_ok["ok"], true, "{undo_ok}");
        ws.reload();
        let b = Arc::clone(&bridge);
        let (undone, final_exp) = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let out = b.handle_wire(&json!({
                "method": "outcome",
                "proposal": undo_prop,
                "revision": undo_rev,
            }));
            let new_rev = out["loaded_revision"].as_str().unwrap().to_owned();
            let exp = b.handle_wire(&json!({"method": "explain", "revision": new_rev}));
            (out, exp)
        });
        assert_no_relay_leak(&undone);
        assert_no_relay_leak(&final_exp);
        assert_eq!(undone["state"], "loaded");
        assert_eq!(final_exp["declared"]["layout"]["minimum"], 0);
        assert_eq!(final_exp["declared"]["layout"]["shown"], true);
        assert_eq!(
            fs::read_to_string(dir.path().join("components/conversation-list.luau")).unwrap(),
            orig
        );
        assert_eq!(
            ws.slot("thread").unwrap().state_field("draft"),
            Some(Data::from("Unsent secret draft"))
        );
    }
}
