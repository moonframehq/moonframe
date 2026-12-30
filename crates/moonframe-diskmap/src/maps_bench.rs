//! `just diskbench`: what a map costs while its folder is measured again, on
//! the provider's thread and then in the window that shows it.
//! `DISKBENCH_ROOT` measures a folder of yours, only reading it, in place of a
//! made-up one.
#![allow(clippy::print_stdout, clippy::unwrap_used)]

use {
    super::*,
    moonframe_core::{Roots, Workspace},
    std::{
        fs,
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    },
};

const MAP: &str = "disk-map#a";
/// As `interval` in Simple's `provider.toml`.
const TICK: Duration = Duration::from_millis(150);
const LONGEST: Duration = Duration::from_secs(120);

type Told = Arc<Mutex<Vec<Data>>>;

/// 120,000 files, in 1,200 folders.
fn made_up() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for folder in 0..1_200 {
        let path = dir
            .path()
            .join(format!("top-{}/in-{}/f-{folder}", folder % 30, folder % 7));
        fs::create_dir_all(&path).unwrap();
        for file in 0..100 {
            fs::write(path.join(format!("{file}.bin")), [1; 64]).unwrap();
        }
    }
    dir
}

fn worst_and_mean(mut times: Vec<Duration>) -> String {
    times.sort();
    let Some(worst) = times.last() else {
        return "none".to_owned();
    };
    let total: Duration = times.iter().sum();
    let mean = total / u32::try_from(times.len()).unwrap();
    format!("mean {mean:.2?}, worst {worst:.2?}")
}

/// The most memory this process has held, where the system says (Linux).
fn peak() -> String {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    line.map_or_else(|| "unknown".to_owned(), |peak| peak.trim().to_owned())
}

/// Ticks until the scan is over: how long it took, and each tick that told.
fn run(maps: &mut Maps, host: &Handle, told: &Told) -> (Duration, Vec<Duration>) {
    let started = Instant::now();
    let mut costs = Vec::new();
    while maps.needs_tick() && started.elapsed() < LONGEST {
        thread::sleep(TICK);
        let before = told.lock().unwrap().len();
        let at = Instant::now();
        maps.tick(host);
        if told.lock().unwrap().len() > before {
            costs.push(at.elapsed());
        }
    }
    assert!(!maps.needs_tick(), "not measured in {LONGEST:?}");
    (started.elapsed(), costs)
}

/// Each message told to Simple's map, and the view it then draws.
fn window(messages: &[Data]) -> Vec<Duration> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir().unwrap();
    fs::write(
        user.path().join("main.luau"),
        r#"local disk_window = use "disk-window"
        return mod { view = function() return disk_window { id = "disk" } end }"#,
    )
    .unwrap();
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/disk-map"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let mut ws = Workspace::open(Roots::new(roots), false);
    let outbox = ws.take_outbox();
    let (_, disk, _) = outbox.iter().find(|(to, ..)| to == "diskmap").unwrap();
    let size = Data::map([
        ("measured", true.into()),
        ("width", 900.into()),
        ("height", 520.into()),
    ]);
    ws.send(disk, disk, size);
    let mut costs = Vec::new();
    for message in messages {
        let at = Instant::now();
        ws.send("provider:diskmap", disk, message.clone());
        assert!(ws.slot(disk).unwrap().view().is_some());
        costs.push(at.elapsed());
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    costs
}

#[test]
#[ignore = "a benchmark: just diskbench"]
fn diskbench() {
    let folder = std::env::var_os("DISKBENCH_ROOT").is_none().then(made_up);
    let root = folder.as_ref().map_or_else(
        || PathBuf::from(std::env::var_os("DISKBENCH_ROOT").unwrap()),
        |dir| dir.path().to_owned(),
    );
    let told = Told::default();
    let log = Arc::clone(&told);
    let events: moonframe_providers::Events = Arc::new(move |event| {
        if let Event::Sent { msg, .. } = event {
            log.lock().unwrap().push(msg);
        }
    });
    let settings = Data::map([
        ("in_memory", true.into()),
        ("readers", Data::List(vec!["disk-map".into()])),
    ]);
    let host = Handle::new("diskmap", Path::new("."), settings, events);
    let mut maps = Maps::new(None);
    maps.start(&host).unwrap();

    let viewport = || Data::map([("width", 900.into()), ("height", 520.into())]);
    let look = Data::map([
        ("look", root.to_str().unwrap().into()),
        ("groups", true.into()),
        ("viewport", viewport()),
    ]);
    maps.receive(&host, MAP, look);
    let (took, costs) = run(&mut maps, &host, &told);
    let messages = std::mem::take(&mut *told.lock().unwrap());
    let last = to_json(messages.last().unwrap());
    println!("{} files", last["map"]["total"]["files"]);
    println!(
        "first:  {took:.2?}, told {} times, {}",
        costs.len(),
        worst_and_mean(costs)
    );

    println!("memory: {} at most", peak());

    let again = Data::map([("rescan", root.to_str().unwrap().into())]);
    maps.receive(&host, MAP, again);
    let (took, costs) = run(&mut maps, &host, &told);
    let messages = std::mem::take(&mut *told.lock().unwrap());
    println!(
        "again:  {took:.2?}, told {} times, {}",
        costs.len(),
        worst_and_mean(costs)
    );
    println!("memory: {} at most, with the map from before", peak());
    let bytes = to_json(messages.last().unwrap()).to_string().len();
    println!("a message: {} KB", bytes / 1_000);
    println!("window: {}, for each", worst_and_mean(window(&messages)));
}
