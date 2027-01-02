//! Makes the Mac app and disk image of a UI-only `.simple` file, as Simple's
//! Export Mac App does, without Simple:
//!
//! ```sh
//! just player-kit target/player-kit
//! cargo run -p moonframe-chat --example package_player -- \
//!     --kit target/player-kit window.simple Sales.dmg
//! ```
//!
//! A window's folder is first written as a `.simple` file, and read back.

use {
    herdr_chat_protocol::Transcript,
    moonframe_chat::{copy::Source, ui_copy},
    moonframe_export::{
        Cancel, Error, Grant, Kit, Preview, Request, Values, digest, publish, stage,
    },
    moonframe_player_kit::{Identity, Seed},
    serde_json::Value,
    std::{
        env, fs,
        path::{Path, PathBuf},
        process::ExitCode,
        sync::mpsc,
        time::Instant,
    },
};

const USAGE: &str = "\
Usage: package_player --kit DIR [options] WINDOW OUT.dmg

WINDOW is a UI-only .simple file, or the folder of a window.

  --title TITLE      the file's own if none
  --icon PNG         Moonframe's if none
  --version VERSION  1.0.0 if none
  --build NUMBER     1 if none
  --identity UUID    the app to update; a new one if none
  --state JSON       what a window's folder had saved
  --saved            start with the values the window had saved
  --replace          replace OUT.dmg
  --preview          also open the app, and wait until it is closed";

#[derive(Default)]
struct Options {
    words: Vec<PathBuf>,
    kit: Option<PathBuf>,
    title: Option<String>,
    icon: Option<PathBuf>,
    version: Option<String>,
    build: Option<u64>,
    identity: Option<Identity>,
    state: Option<PathBuf>,
    saved: bool,
    replace: bool,
    preview: bool,
}

fn main() -> ExitCode {
    let Some(options) = options() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match package(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("package_player: {problem}");
            ExitCode::FAILURE
        },
    }
}

fn options() -> Option<Options> {
    let mut options = Options::default();
    let mut words = env::args().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            // keep-sorted start
            "--build" => options.build = Some(words.next()?.parse().ok()?),
            "--icon" => options.icon = Some(words.next()?.into()),
            "--identity" => options.identity = Some(words.next()?.parse().ok()?),
            "--kit" => options.kit = Some(words.next()?.into()),
            "--preview" => options.preview = true,
            "--replace" => options.replace = true,
            "--saved" => options.saved = true,
            "--state" => options.state = Some(words.next()?.into()),
            "--title" => options.title = Some(words.next()?),
            "--version" => options.version = Some(words.next()?),
            // keep-sorted end
            _ if word.starts_with('-') => return None,
            _ => options.words.push(word.into()),
        }
    }
    (options.words.len() == 2 && options.kit.is_some()).then_some(options)
}

fn package(options: &Options) -> Result<(), String> {
    let text = |error: std::io::Error| error.to_string();
    let ([from, out], Some(kit)) = (options.words.as_slice(), &options.kit) else {
        return Err(USAGE.to_owned());
    };
    let out = std::path::absolute(out).map_err(text)?;
    // Decided now, as a save panel would.
    let grant = match digest(&out).map_err(said)? {
        None => Grant::New,
        Some(seen) if options.replace => Grant::Replace(seen),
        Some(_) => return Err(format!("{} is there: use --replace", out.display())),
    };
    let work = tempfile::tempdir().map_err(text)?;
    let file = if from.is_dir() {
        written(from, options, work.path())?
    } else {
        from.clone()
    };
    let copy = ui_copy(&file)?;
    let values = match copy.state().filter(|_| options.saved) {
        // The same limits and rules as the app reads it with.
        Some(state) => Values::Saved(
            Seed::parse(state.to_string().as_bytes()).map_err(|error| error.to_string())?,
        ),
        None if options.saved => return Err("the window had saved nothing".to_owned()),
        None => Values::BuiltIn,
    };
    let window = copy.unpack(&work.path().join("copy"))?;
    let icon = match &options.icon {
        Some(icon) => fs::read(icon).map_err(text)?,
        None => include_bytes!("../../../assets/icon.png").to_vec(),
    };
    let request = Request {
        identity: options.identity.unwrap_or_else(Identity::random),
        title: options.title.as_deref().unwrap_or(copy.title()),
        version: options.version.as_deref().unwrap_or("1.0.0"),
        build: options.build.unwrap_or(1),
        icon_png: &icon,
        window: &window,
        values,
    };
    let cancel = Cancel::default();
    let kit = timed("kit", || Kit::open(kit, &cancel))?;
    let staged = timed("stage", || stage(&kit, &request, work.path(), &cancel))?;
    let report = timed("check", || staged.check(&cancel))?;
    for problem in &report.problems {
        let at = problem.location.as_deref().unwrap_or("the window");
        let fix = problem.fix.as_deref().unwrap_or_default();
        eprintln!("{at}: {}\n    {fix}", problem.message);
    }
    if !report.ok {
        return Err("the app did not pass its check".to_owned());
    }
    println!("kept after a launch: {}", report.exercised.join(", "));
    if options.preview {
        let (ended, end) = mpsc::channel();
        let preview = Preview::start(&staged, move |exit| {
            let _ = ended.send(exit);
        });
        let _preview = preview.map_err(said)?;
        let exit = end.recv().map_err(|error| error.to_string())?;
        if !exit.ok {
            return Err(format!("the preview ended: {}", exit.said));
        }
    }
    let folder = out.parent().ok_or("no folder to write to")?;
    let image = timed("image", || staged.image(folder, &cancel))?;
    publish(&image, &out, &grant).map_err(said)?;
    println!("identity: {}", request.identity);
    println!("sha256: {}", image.digest());
    println!("{}", out.display());
    Ok(())
}

/// The window in the folder `from`, as Saved UIs would share it.
fn written(from: &Path, options: &Options, work: &Path) -> Result<PathBuf, String> {
    let state: Option<Value> = match &options.state {
        Some(path) => {
            let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
            Some(serde_json::from_slice(&bytes).map_err(|error| error.to_string())?)
        },
        None => None,
    };
    let to = work.join("window.simple");
    let home = env::home_dir();
    let source = Source {
        title: options.title.as_deref().unwrap_or("Window"),
        from: None,
        created: 0,
        transcript: &Transcript::new(""),
        window: Some(from),
        state: state.as_ref(),
        home: home.as_deref(),
    };
    let left_out = source.write(&to)?;
    if !left_out.is_empty() {
        eprintln!("not in the app: {}", left_out.join(", "));
    }
    Ok(to)
}

fn timed<T>(step: &str, work: impl FnOnce() -> Result<T, Error>) -> Result<T, String> {
    let start = Instant::now();
    let done = work().map_err(said)?;
    println!("{step}: {} ms", start.elapsed().as_millis());
    Ok(done)
}

/// Every problem with the window, where the error itself names the first.
fn said(error: Error) -> String {
    let Error::Window(problems) = &error else {
        return error.to_string();
    };
    let lines = problems.iter().map(|problem| {
        let line = problem.line.map(|line| format!(":{line}"));
        format!(
            "\n{}{}: {}\n    {}",
            problem.file,
            line.unwrap_or_default(),
            problem.message,
            problem.fix
        )
    });
    format!("{error}{}", lines.collect::<String>())
}
