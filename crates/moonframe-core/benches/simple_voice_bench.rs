//! Times what the Voice plugin adds to Simple: a long chat drawing again as
//! its answer streams in, without the plugin, with it and its mic off, and
//! read aloud; and the mic alone as whoever talks gets louder.
//!
//!   cargo bench --locked -p moonframe-core --bench simple_voice_bench
//!
//! `MOONFRAME_SIMPLE_BASE=DIR` has another checkout's `app`, `apps` and
//! `examples` timed beside these. All scenes take turns, step by step, so a
//! busy machine slows each alike.

use {
    moonframe_core::{AppLayer, Data, Roots, SHELL, WindowState, Workspace},
    std::{
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 500;
const WARMUP: usize = 100;
/// The turns there already, and the most words the last answer grows to.
const TURNS: usize = 40;
const WORDS: usize = 200;

#[derive(Clone, Copy, PartialEq)]
enum Mic {
    /// The plugin is not on.
    None,
    Off,
    /// The answer is handed over to be read as it grows.
    Reading,
    /// The answer stays, and what is heard gets louder.
    Louder,
    /// So does what an engine with every language TinyASR has hears.
    Languages,
}

fn row(kind: &str, key: String, text: &str, streaming: bool) -> Data {
    Data::map([
        ("type", kind.into()),
        ("key", key.as_str().into()),
        ("text", text.into()),
        ("streaming", streaming.into()),
    ])
}

/// `app.chat`, the last answer of its one chat `words` long, or not begun.
fn chat(words: usize) -> Data {
    let mut rows = Vec::new();
    for turn in 0..TURNS {
        rows.push(row("user", format!("u{turn}"), "And then?", false));
        let last = turn + 1 == TURNS;
        if last && words == 0 {
            break;
        }
        let text = "word ".repeat(if last {
            words
        } else {
            60
        });
        rows.push(row("answer", format!("a{turn}"), &text, last));
    }
    let view = Data::map([
        ("status", "working".into()),
        ("title", "A chat".into()),
        ("accepts", true.into()),
        ("rows", Data::List(rows)),
        ("permissions", Data::List(vec![])),
    ]);
    let chat = Data::map([
        ("id", "c1".into()),
        ("owner", "shell".into()),
        ("cwd", "/mods/window-1".into()),
        ("agent", "claude".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List(vec![chat])),
    ])
}

/// An engine with as many languages to pick from as TinyASR.
fn many_languages() -> Data {
    let languages = (0..78).map(|index| {
        Data::map([
            ("id", format!("l{index}").as_str().into()),
            ("name", "A language".into()),
            ("pack", "a-few-of-them".into()),
            ("ready", false.into()),
            ("size", 34_000_000.into()),
        ])
    });
    Data::map([
        ("name", "tinyasr".into()),
        ("languages", Data::List(languages.collect())),
    ])
}

/// `app.voice`, held by `owner` when one talks.
fn voice(owner: Option<&str>, state: &str, level: f64) -> Data {
    let language = Data::map([("id", "en".into()), ("name", "English".into())]);
    let mut fields = vec![
        ("looked", true.into()),
        ("chosen", true.into()),
        ("state", state.into()),
        ("muted", false.into()),
        ("level", Data::Number(level)),
        ("language", "en".into()),
        ("languages", Data::List(vec![language])),
        ("engines", Data::List(vec![])),
        ("voices", Data::List(vec![])),
        ("speed", 1.into()),
        ("pause", 1.into()),
    ];
    if let Some(owner) = owner {
        fields.push(("owner", owner.into()));
    }
    Data::map(fields)
}

struct Scene {
    label: &'static str,
    mic: Mic,
    owner: String,
    workspace: Workspace,
    samples: Vec<Duration>,
    drawn: usize,
    /// Times the answer was handed to the provider.
    read: usize,
    _user: tempfile::TempDir,
}

impl Scene {
    fn new(label: &'static str, repo: &Path, mic: Mic) -> BenchResult<Self> {
        let user = tempfile::tempdir()?;
        let app = AppLayer {
            path: repo.join("apps/simple"),
            keep: Vec::new(),
        };
        let mut packages = vec![repo.join("examples/projects")];
        let controls = repo.join("examples/plugins/voice/voice-chat");
        if controls.is_dir() {
            packages.push(controls.clone());
        }
        if mic != Mic::None {
            packages.push(repo.join("examples/plugins/voice"));
        }
        let folder = user.path().join("user");
        let roots = Roots::profile(repo.join("app"), packages, Some(app), None, folder);
        let mut workspace = Workspace::open(roots.trusting(&controls), false);
        workspace.set_window(WindowState {
            size: Some((1180, 760)),
            ..WindowState::default()
        });
        workspace.set_host("chat", chat(1));
        let shown = Data::map([("chat", "c1".into()), ("cwd", "/mods/window-1".into())]);
        workspace.send(SHELL, SHELL, Data::map([("open", shown)]));
        let seat = (1..10)
            .find(|seat| {
                workspace
                    .slot(&format!("shell/agent-chat#talk-{seat}"))
                    .is_some()
            })
            .ok_or("no chat shows")?;
        let owner = format!("shell/agent-chat#talk-{seat}/voice-mode#voice-{seat}");
        let mut scene = Self {
            label,
            mic,
            owner,
            workspace,
            samples: Vec::with_capacity(ITERATIONS),
            drawn: 0,
            read: 0,
            _user: user,
        };
        let state = match mic {
            Mic::None => return Ok(scene),
            Mic::Off => voice(None, "off", 0.0),
            Mic::Reading => voice(Some(&scene.owner), "speaking", 0.5),
            Mic::Louder | Mic::Languages => voice(Some(&scene.owner), "listening", 0.0),
        };
        scene.workspace.set_host("voice", state);
        if scene.workspace.slot(&scene.owner).is_none() {
            return Err(format!("{label}: no mic shows").into());
        }
        // Only an answer that begins with the mic on is read.
        scene.workspace.set_host("chat", chat(0));
        Ok(scene)
    }

    fn step(&mut self, step: usize) {
        let (key, value) = if matches!(self.mic, Mic::Louder | Mic::Languages) {
            let level = (step % 8 + 1) as f64 / 8.0;
            let mut voice = voice(Some(&self.owner), "listening", level);
            if let (Mic::Languages, Data::Map(fields)) = (self.mic, &mut voice) {
                fields.insert("engines".into(), Data::List(vec![many_languages()]));
            }
            ("voice", voice)
        } else {
            ("chat", chat(step % WORDS + 1))
        };
        let started = Instant::now();
        let drawn = self.workspace.set_host(key, value);
        let took = started.elapsed();
        let sent = self.workspace.take_outbox();
        self.workspace.take_requests();
        if step < WARMUP {
            return;
        }
        self.samples.push(took);
        self.drawn += drawn;
        let said = |msg: &Data| matches!(msg, Data::Map(fields) if fields.contains_key("say"));
        self.read += sent.iter().filter(|(_, _, msg)| said(msg)).count();
    }

    fn report(mut self) -> BenchResult {
        if let Some((owner, problem)) = self.workspace.problems().into_iter().next() {
            return Err(format!("{}: {owner}: {problem}", self.label).into());
        }
        if self.drawn == 0 {
            return Err(format!("{}: nothing drew again", self.label).into());
        }
        if (self.read > 0) != (self.mic == Mic::Reading) {
            return Err(format!("{}: read {} times", self.label, self.read).into());
        }
        self.samples.sort_unstable();
        let last = self.samples.len() - 1;
        let at = |share: f64| self.samples[(last as f64 * share) as usize];
        println!(
            "{:<36} p50={:>8.1?}  p95={:>8.1?}  p99={:>8.1?}",
            self.label,
            at(0.50),
            at(0.95),
            at(0.99),
        );
        Ok(())
    }
}

fn main() -> BenchResult {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scenes = Vec::new();
    if let Some(base) = std::env::var_os("MOONFRAME_SIMPLE_BASE") {
        let base = PathBuf::from(base);
        scenes.push(Scene::new("base: an answer streams", &base, Mic::None)?);
        if base
            .join("apps/simple/components/voice-mode.luau")
            .is_file()
            || base
                .join("examples/plugins/voice/voice-chat/components/voice-mode.luau")
                .is_file()
        {
            scenes.push(Scene::new("base: mic off", &base, Mic::Off)?);
            scenes.push(Scene::new("base: read aloud", &base, Mic::Reading)?);
            scenes.push(Scene::new("base: level changes", &base, Mic::Louder)?);
        }
    }
    for (label, mic) in [
        ("an answer streams, no plugin", Mic::None),
        ("an answer streams, mic off", Mic::Off),
        ("an answer streams, read aloud", Mic::Reading),
        ("listening, the level changes", Mic::Louder),
        ("the same, with 78 languages", Mic::Languages),
    ] {
        scenes.push(Scene::new(label, &here, mic)?);
    }
    for step in 0..WARMUP + ITERATIONS {
        for scene in &mut scenes {
            scene.step(step);
        }
    }
    println!("=== Voice in Simple, {TURNS} turns there (n={ITERATIONS}) ===");
    scenes.into_iter().try_for_each(Scene::report)
}
