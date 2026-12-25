//! Times Simple's window drawing again as an answer streams into a chat,
//! with few and many chats, and with accounts the chats use:
//!
//!   cargo bench --locked -p moonframe-core --bench simple_shell_bench
//!
//! `MOONFRAME_SIMPLE_REPO=DIR` loads `app` and `examples` of another
//! checkout, so two versions can be measured back to back with one build.

use {
    moonframe_core::{Data, Roots, WindowState, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 2_000;
const WARMUP: usize = 200;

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

enum Scene {
    // keep-sorted start
    Apps,
    Chat,
    Home,
    // keep-sorted end
}

fn bench(label: &str, chats: usize, signed_in: Option<usize>, scene: Scene) -> BenchResult {
    let repo = std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    let apps = matches!(scene, Scene::Apps);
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
    let roots = Roots::new([
        repo.join("app"),
        repo.join("examples/projects"),
        repo.join("examples/simple"),
        user.path().to_owned(),
    ]);
    let mut workspace = Workspace::open(roots, false);
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    if let Some(grants) = signed_in {
        workspace.set_host("accounts", accounts(grants));
    }
    if matches!(scene, Scene::Home) {
        // A checkout from before Home has no such view to time.
        if !repo
            .join("examples/simple/components/simple-home.luau")
            .is_file()
        {
            return Ok(());
        }
        workspace.send("shell", "shell", "home".into());
        if workspace.slot("shell/simple-home#home").is_none() {
            return Err("Home did not open".into());
        }
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    let mut views = 0;
    for step in 0..WARMUP + ITERATIONS {
        let mut value = service(chats, step % 200 + 1);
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
    bench("50 chats, 12 apps in the bar", 50, None, Scene::Apps)?;
    bench("Home, 50 chats", 50, None, Scene::Home)?;
    Ok(())
}
