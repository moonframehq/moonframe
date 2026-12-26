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
    moonframe_core::{Data, Roots, SHELL, WindowState, Workspace},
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
    let view = Data::map([
        ("status", "working".into()),
        ("title", format!("Chat {number}").as_str().into()),
        ("accepts", true.into()),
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
/// `AppShown`.
enum Scene {
    // keep-sorted start
    AppPanel,
    Apps,
    AppShown,
    Chat,
    Home,
    Unread,
    // keep-sorted end
}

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
    let apps = matches!(scene, Scene::Apps | Scene::AppShown | Scene::AppPanel);
    let user = tempfile::tempdir()?;
    for number in 1..=if apps {
        APPS
    } else {
        0
    } {
        let folder = user.path().join(format!("mods/window-{number}"));
        std::fs::create_dir_all(&folder)?;
        std::fs::write(
            folder.join("main.luau"),
            "return mod { tab = { title = 'App', props = { app = true } }, view = function() return ui.text 'app' end }",
        )?;
    }
    // The plugin Simple has on, unless the checkout still had it built in.
    let memories_plugin = repo.join("examples/plugins/memories");
    let mut layers = vec![repo.join("app")];
    if memories_plugin.is_dir() {
        layers.push(memories_plugin);
    }
    layers.extend([
        repo.join("examples/projects"),
        repo.join("apps/simple"),
        user.path().to_owned(),
    ]);
    let roots = Roots::new(layers);
    let mut workspace = Workspace::open(roots, false);
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    workspace.set_host("memories", memories());
    if let Some(grants) = signed_in {
        workspace.set_host("accounts", accounts(grants));
    }
    if matches!(scene, Scene::Home) {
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
    if matches!(scene, Scene::AppShown | Scene::AppPanel) {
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
    // A checkout without the panel has no one hearing its topic.
    if matches!(scene, Scene::AppPanel) && workspace.hears("simple/app-chat") {
        workspace.send(SHELL, "app-chat#app-chat", "side".into());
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
    bench("50 chats, 12 apps in the bar", 50, None, Scene::Apps)?;
    bench("50 chats, an app shown", 50, None, Scene::AppShown)?;
    bench(
        "50 chats, an app with its chat panel",
        50,
        None,
        Scene::AppPanel,
    )?;
    bench("Home, 50 chats", 50, None, Scene::Home)?;
    Ok(())
}
