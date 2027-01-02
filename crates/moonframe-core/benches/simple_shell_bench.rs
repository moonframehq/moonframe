//! Times Simple's window drawing again as an answer streams into a chat,
//! with few and many chats, with accounts the chats use, and with an app of
//! the activity bar shown, with its chat panel open or not:
//!
//!   cargo bench --locked -p moonframe-core --bench simple_shell_bench
//!   cargo bench --locked -p moonframe-core --bench simple_shell_bench -- unread
//!
//! `MOONFRAME_SIMPLE_REPO=DIR` loads `app` and `examples` of another
//! checkout, so two versions can be measured back to back with one build.

use {
    moonframe_core::{AppLayer, Data, Roots, SHELL, WindowState, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 2_000;
const WARMUP: usize = 200;

/// Memories, for the brain in the bar to show with something new.
fn memories() -> Data {
    let list = (1..=20)
        .rev()
        .map(|number: i64| {
            Data::map([
                ("id", number.to_string().as_str().into()),
                ("text", "Takes the train.".into()),
                ("every", false.into()),
                ("pinned", (number == 1).into()),
                ("agent", "claude".into()),
            ])
        })
        .collect::<Vec<_>>();
    Data::map([
        ("available", true.into()),
        ("tools", true.into()),
        ("count", 20.into()),
        ("list", Data::List(list)),
    ])
}

fn chat(number: usize, words: usize) -> Data {
    let row = Data::map([
        ("type", "assistant".into()),
        ("key", "a1".into()),
        ("text", "word ".repeat(words).as_str().into()),
    ]);
    let agent = Data::map([("kind", "subagent".into()), ("label", "Explore".into())]);
    let view = Data::map([
        ("status", "working".into()),
        ("title", format!("Chat {number}").as_str().into()),
        ("accepts", true.into()),
        (
            "working_for",
            format!("{}m 05s", words % 60).as_str().into(),
        ),
        ("activities", Data::List(vec![agent.clone(), agent])),
        ("running_subagents", 2.0.into()),
        ("rows", Data::List(vec![row])),
        ("permissions", Data::List(vec![])),
    ]);
    Data::map([
        ("id", format!("c{number}").as_str().into()),
        ("owner", "shell".into()),
        ("cwd", format!("/mods/window-{number}").as_str().into()),
        ("agent", "claude".into()),
        ("status", "live".into()),
        ("view", view),
    ])
}

/// Puts the first twelve chats, the most it takes, in the Crew plugin's crew.
fn join_crew(workspace: &mut Workspace) {
    let face = r#""color":"teal","round":[[22,3,4,12,2],[11,1,13,8,4]],"pixel":["............","............","............","............","dddddddddddd","dddddddddddd",".dde....edd.",".dde....edd.","............","............","............","............"],"line":[[9,22,39,22,35,44,13,44,9,22],[24,22,24,10],[24,14,12,12,12,4,24,8]],"eyes":[18,30,28]"#;
    for number in 1..=12 {
        let draft = format!(
            r#"{number}:c{number} {{"name":"Crew {number}","about":"Looks after it.",{face}}}"#
        );
        let propose = Data::map([("msg", "propose".into()), ("value", draft.as_str().into())]);
        workspace.send("crew", "crew", propose);
        let join = Data::map([("join", format!("c{number}").as_str().into())]);
        workspace.send("crew", "crew", join);
    }
}

/// `app.chat`, the first chat's answer grown to `words`.
fn service(chats: usize, words: usize) -> Data {
    let chats = (1..=chats).map(|number| {
        chat(
            number,
            if number == 1 {
                words
            } else {
                20
            },
        )
    });
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List(chats.collect())),
    ])
}

/// What four agents of a computer offer, four modes each.
fn controls() -> Data {
    let modes = ["default", "acceptEdits", "plan", "bypassPermissions"];
    let choices = modes.map(|id| Data::map([("id", id.into()), ("name", id.into())]));
    let mode = Data::map([
        ("id", "mode".into()),
        ("name", "Mode".into()),
        ("send", "mode".into()),
        ("kind", "select".into()),
        ("current", "default".into()),
        ("current_name", "default".into()),
        ("choices", Data::List(choices.to_vec())),
    ]);
    let agents = ["claude", "codex", "gemini", "opencode"].map(|name| {
        let offered = Data::map([
            ("name", name.into()),
            ("mode", mode.clone()),
            ("settings", Data::List(vec![])),
        ]);
        (name, offered)
    });
    Data::map(agents)
}

/// Adds agents with modes to `app.chat`, here and on three other computers.
fn add_computers(service: &mut Data) {
    let Data::Map(fields) = service else {
        return;
    };
    let agents = Data::List(vec![
        "claude".into(),
        "codex".into(),
        "gemini".into(),
        "opencode".into(),
    ]);
    let hosts = ["studio", "laptop", "server"].map(|id| {
        Data::map([
            ("id", id.into()),
            ("name", id.into()),
            ("state", "ready".into()),
            ("agents", agents.clone()),
            ("controls", controls()),
        ])
    });
    fields.insert("agents".to_owned(), agents);
    fields.insert("controls".to_owned(), controls());
    fields.insert("hosts".to_owned(), Data::List(hosts.to_vec()));
}

/// `app.accounts`, which `grants` of the chats may use.
fn accounts(grants: usize) -> Data {
    let service = Data::map([
        ("id", "fastmail".into()),
        ("name", "Fastmail".into()),
        ("icon", "mail".into()),
        ("about", "Read your mail".into()),
        ("access", "It can read your mail".into()),
        ("methods", Data::List(vec![])),
        ("auth", Data::map([("status", "signed_in".into())])),
    ]);
    let grants = (1..=grants).map(|number| {
        Data::map([
            ("party", format!("window-{number}").as_str().into()),
            ("account", "fastmail".into()),
        ])
    });
    Data::map([
        ("services", Data::List(vec![service])),
        ("asks", Data::List(vec![])),
        ("grants", Data::List(grants.collect())),
        ("denied", Data::List(vec![])),
    ])
}

/// The first `APPS` chats' windows kept in the activity bar, which a checkout
/// without one draws nothing for.
const APPS: usize = 12;

/// What shows while the answer streams. `AppShown` is the first app of the
/// bar over the chats; `AppPanel` the same with its chat panel beside it
/// (apps/simple's `app-chat`), which a checkout without one draws as
/// `AppShown`. `HomeCrew` is Home with the Crew plugin, and all it takes.
/// `Trail` has been in every chat, and is halfway back. `ComputersOpen` is
/// the chat that streams, and `ComputersNew` a new one, with agents and their
/// modes here and on three other computers.
enum Scene {
    // keep-sorted start
    AppPanel,
    AppPersonaPanel,
    Apps,
    AppShown,
    Chat,
    ComputersNew,
    ComputersOpen,
    Home,
    HomeCrew,
    Schedules,
    Trail,
    Unread,
    // keep-sorted end
}

#[path = "../tests/support/simple.rs"]
mod simple;
#[path = "../tests/support/simple_manifest.rs"]
mod simple_manifest;

fn bench(label: &str, chats: usize, signed_in: Option<usize>, scene: Scene) -> BenchResult {
    if let Some(filter) = std::env::args().skip(1).find(|arg| !arg.starts_with('-'))
        && !label.contains(&filter)
    {
        return Ok(());
    }
    let repo = std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    let apps = matches!(
        scene,
        Scene::Apps | Scene::AppShown | Scene::AppPanel | Scene::AppPersonaPanel
    );
    let user = tempfile::tempdir()?;
    for number in 1..=if apps {
        APPS
    } else {
        0
    } {
        let folder = user.path().join(format!("mods/window-{number}"));
        std::fs::create_dir_all(&folder)?;
        let source = if matches!(scene, Scene::AppPersonaPanel) && number == 1 {
            "return mod { tab = { title = 'Studio', props = { app = true, topbar = 'own', agents = { { id = 'director', name = 'Director', about = 'Story and pacing' }, { id = 'writer', name = 'Writer', about = 'Dialogue' } } } }, view = function(_, _, props) return ui.text(if props and props.topbar then 'Film | Music' else 'studio') end }"
        } else {
            "return mod { tab = { title = 'App', props = { app = true } }, view = function() return ui.text 'app' end }"
        };
        std::fs::write(folder.join("main.luau"), source)?;
    }
    let crew = matches!(scene, Scene::HomeCrew);
    if crew && !repo.join("examples/plugins/crew").is_dir() {
        return Ok(());
    }
    let mut plugins = simple::defaults(&repo)?;
    if crew {
        plugins.push("crew".to_owned());
    }
    let mut workspace = simple::open(&repo, user.path(), plugins.iter().map(String::as_str))?;
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    workspace.set_host("memories", memories());
    if let Some(grants) = signed_in {
        workspace.set_host("accounts", accounts(grants));
    }
    if crew {
        join_crew(&mut workspace);
    }
    if matches!(scene, Scene::Home | Scene::HomeCrew) {
        // A checkout from before Home has no such view to time.
        if !repo
            .join("apps/simple/components/simple-home.luau")
            .is_file()
        {
            return Ok(());
        }
        workspace.send("shell", "shell", "home".into());
        if workspace.slot("shell/simple-home#home").is_none() {
            return Err("Home did not open".into());
        }
    }
    if matches!(
        scene,
        Scene::AppShown | Scene::AppPanel | Scene::AppPersonaPanel
    ) {
        // The bar holds the apps once the chat service says so.
        let mut value = service(chats, 1);
        if let Data::Map(fields) = &mut value {
            let kept = (1..=APPS).map(|number| Data::from(format!("window-{number}").as_str()));
            fields.insert(
                "bar".to_owned(),
                Data::map([("kept", Data::List(kept.collect()))]),
            );
        }
        workspace.set_host("chat", value);
        workspace.send(SHELL, SHELL, Data::map([("activity", "window-1".into())]));
    }
    if matches!(scene, Scene::Trail) {
        workspace.set_host("chat", service(chats, 1));
        for number in 1..=chats {
            let open = Data::map([
                ("chat", format!("c{number}").as_str().into()),
                ("window", i64::try_from(number)?.into()),
            ]);
            workspace.send(SHELL, SHELL, Data::map([("open", open)]));
        }
        for _ in 0..chats / 2 {
            workspace.send(SHELL, SHELL, Data::map([("trail", Data::Integer(-1))]));
        }
    }
    let computers = matches!(scene, Scene::ComputersNew | Scene::ComputersOpen);
    if computers {
        let mut value = service(chats, 1);
        add_computers(&mut value);
        workspace.set_host("chat", value);
        let shown = if matches!(scene, Scene::ComputersNew) {
            "new".into()
        } else {
            let open = Data::map([("chat", "c1".into()), ("window", Data::Integer(1))]);
            Data::map([("open", open)])
        };
        workspace.send(SHELL, SHELL, shown);
    }
    // A checkout without the panel has no one hearing its topic.
    if matches!(scene, Scene::AppPanel | Scene::AppPersonaPanel)
        && workspace.hears("simple/app-chat")
    {
        workspace.send(SHELL, "app-chat#app-chat", "side".into());
        let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-1-director-1";
        if matches!(scene, Scene::AppPersonaPanel) && workspace.slot(talk).is_some() {
            workspace.send(
                talk,
                talk,
                Data::map([("msg", "send".into()), ("value", "Review cut 5".into())]),
            );
            workspace.send(
                "provider:chat",
                talk,
                Data::map([
                    ("reply", "agent-chat-start".into()),
                    ("ok", true.into()),
                    ("chat", "c1".into()),
                    ("cwd", "/mods/window-1".into()),
                ]),
            );
            workspace.take_outbox();
        }
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    let mut views = 0;
    for step in 0..WARMUP + ITERATIONS {
        let mut value = service(chats, step % 200 + 1);
        if matches!(scene, Scene::Unread)
            && let Data::Map(fields) = &mut value
        {
            fields.insert(
                "history".to_owned(),
                Data::map([("unread", Data::Integer(2))]),
            );
        }
        if matches!(scene, Scene::Schedules)
            && let Data::Map(fields) = &mut value
        {
            fields.insert(
                "scheduler".to_owned(),
                Data::map([
                    ("count", Data::Integer(3)),
                    ("pending", Data::Integer(1)),
                    ("unread", true.into()),
                ]),
            );
        }
        if computers {
            add_computers(&mut value);
        }
        if apps && let Data::Map(fields) = &mut value {
            let kept = (1..=APPS).map(|number| Data::from(format!("window-{number}").as_str()));
            let bar = Data::map([("kept", Data::List(kept.collect()))]);
            fields.insert("bar".to_owned(), bar);
        }
        let started = Instant::now();
        let drawn = workspace.set_host("chat", value);
        if step >= WARMUP {
            samples.push(started.elapsed());
            views += drawn;
        }
        workspace.take_outbox();
        workspace.take_requests();
    }
    if matches!(scene, Scene::Schedules)
        && !format!("{:?}", workspace.slot(SHELL).and_then(|slot| slot.view()))
            .contains("Review schedules")
    {
        return Err("the schedules button does not show".into());
    }
    if crew
        && !format!("{:?}", workspace.slot("crew").and_then(|slot| slot.view())).contains("Crew 12")
    {
        return Err("the crew does not show".into());
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{label}: {owner}: {problem}").into());
    }
    if views == 0 {
        return Err(format!("{label}: the window never drew again").into());
    }
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label}: p50={:.1?}  p95={:.1?}  p99={:.1?}",
        at(0.50),
        at(0.95),
        at(0.99),
    );
    Ok(())
}

/// The command palette: opened, the last chats arriving, then a word typed a
/// letter at a time, each with the window's drawing.
fn palette(chats: usize) -> BenchResult {
    const PALETTE: &str = "shell/simple-palette#palette";
    const ROUNDS: usize = 100;
    let label = format!("the palette, {chats} chats");
    let repo = std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    // A checkout from before it has none to time.
    if std::env::args()
        .skip(1)
        .find(|arg| !arg.starts_with('-'))
        .is_some_and(|filter| !label.contains(&filter))
        || !repo
            .join("apps/simple/components/simple-palette.luau")
            .is_file()
    {
        return Ok(());
    }
    let user = tempfile::tempdir()?;
    let plugins = simple::defaults(&repo)?;
    let mut workspace = simple::open(&repo, user.path(), plugins.iter().map(String::as_str))?;
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    workspace.set_host("chat", service(chats, 20));
    let rows = (1..=chats).map(|number| {
        Data::map([
            ("chat", format!("c{number}").as_str().into()),
            ("cwd", format!("/mods/window-{number}").as_str().into()),
            ("title", format!("Chat {number}").as_str().into()),
            ("reply", "I moved the kitchen to Friday.".into()),
            ("time", "Yesterday".into()),
        ])
    });
    let reply = Data::map([
        ("reply", "palette:chats".into()),
        ("ok", true.into()),
        ("rows", Data::List(rows.collect())),
    ]);
    let (mut opened, mut arrived, mut typed) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        let started = Instant::now();
        workspace.send(SHELL, SHELL, "palette".into());
        opened.push(started.elapsed());
        let reply = reply.clone();
        let started = Instant::now();
        workspace.send(SHELL, SHELL, reply);
        arrived.push(started.elapsed());
        if workspace.slot(PALETTE).is_none() {
            return Err("the palette did not open".into());
        }
        for letters in ["c", "ch", "cha", "chat", "chat 1", "chat 12"] {
            let query = Data::map([("msg", "query".into()), ("value", letters.into())]);
            let started = Instant::now();
            workspace.send(SHELL, PALETTE, query);
            typed.push(started.elapsed());
        }
        workspace.send(SHELL, SHELL, "palette".into());
        workspace.take_outbox();
        workspace.take_requests();
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{label}: {owner}: {problem}").into());
    }
    for (what, mut samples) in [
        ("opened", opened),
        ("its chats arrived", arrived),
        ("a letter", typed),
    ] {
        samples.sort_unstable();
        println!(
            "{label}, {what}: best={:.1?}  p50={:.1?}  p95={:.1?}",
            samples[0],
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        );
    }
    Ok(())
}

fn main() -> BenchResult {
    println!("=== Simple's window, a word more each time (n={ITERATIONS}) ===");
    for chats in [3, 50] {
        bench(
            &format!("{chats} chats, no accounts provider"),
            chats,
            None,
            Scene::Chat,
        )?;
        bench(
            &format!("{chats} chats, signed in"),
            chats,
            Some(0),
            Scene::Chat,
        )?;
        bench(
            &format!("{chats} chats, all allowed"),
            chats,
            Some(chats),
            Scene::Chat,
        )?;
    }
    bench("50 chats, two unread", 50, None, Scene::Unread)?;
    bench("50 chats, unread schedules", 50, None, Scene::Schedules)?;
    bench("50 chats, a full trail", 50, None, Scene::Trail)?;
    for (label, scene) in [
        ("50 chats, 4 computers, one open", Scene::ComputersOpen),
        ("50 chats, 4 computers, a new one", Scene::ComputersNew),
    ] {
        bench(label, 50, None, scene)?;
    }
    bench("50 chats, 12 apps in the bar", 50, None, Scene::Apps)?;
    bench("50 chats, an app shown", 50, None, Scene::AppShown)?;
    bench(
        "50 chats, an app with its chat panel",
        50,
        None,
        Scene::AppPanel,
    )?;
    bench(
        "50 chats, a persona app with its chat panel",
        50,
        None,
        Scene::AppPersonaPanel,
    )?;
    bench("Home, 50 chats", 50, None, Scene::Home)?;
    bench("Home, 50 chats, a full crew", 50, None, Scene::HomeCrew)?;
    palette(20)?;
    palette(200)?;
    Ok(())
}
