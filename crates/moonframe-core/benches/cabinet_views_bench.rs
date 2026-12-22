//! Times Cabinet's Python-backed tool views (Search Folder, Developer)
//! drawing again when their provider publishes, with the real app loaded
//! over the starter:
//!
//!   cargo bench --locked -p moonframe-core --bench cabinet_views_bench
//!
//! `MOONFRAME_CABINET=DIR` loads another copy of examples/cabinet, so two
//! versions of its mods can be measured back to back with one build.

use {
    moonframe_core::{Data, Roots, Workspace},
    std::{
        collections::BTreeMap,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 2_000;
const WARMUP: usize = 100;
const FOLDER: &str = "/tmp/cabinet-bench";

fn map<const N: usize>(fields: [(&str, Data); N]) -> Data {
    Data::Map(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn from_json(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(b) => Data::Bool(*b),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map_or_else(|| Data::Number(n.as_f64().unwrap_or(0.0)), Data::Integer),
        serde_json::Value::String(s) => Data::from(s.as_str()),
        serde_json::Value::Array(items) => Data::List(items.iter().map(from_json).collect()),
        serde_json::Value::Object(fields) => Data::Map(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), from_json(value)))
                .collect::<BTreeMap<_, _>>(),
        ),
    }
}

fn running() -> Data {
    let run = || map([("state", Data::from("running"))]);
    map([("catalog", run()), ("developer", run()), ("media", run())])
}

fn open() -> BenchResult<Workspace> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cabinet = std::env::var_os("MOONFRAME_CABINET")
        .map_or_else(|| repo.join("examples/cabinet"), PathBuf::from);
    let mut workspace = Workspace::open(Roots::new([repo.join("app"), cabinet]), false);
    workspace.set_host("providers", running());
    Ok(workspace)
}

fn report(label: &str, samples: &mut [Duration], views: usize) {
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label} (n={}, {:.1} views each): p50={:.1?}  p95={:.1?}  p99={:.1?}  max={:.1?}",
        samples.len(),
        views as f64 / samples.len() as f64,
        at(0.50),
        at(0.95),
        at(0.99),
        samples[samples.len() - 1],
    );
}

/// Opens `tool` in the shell, then publishes `key` again and again,
/// timing each publication with the views it draws again.
fn bench(label: &str, tool: &str, key: &str, publish: impl Fn(usize) -> Data) -> BenchResult {
    let mut workspace = open()?;
    workspace.send(
        "bench",
        "shell",
        map([("tool", Data::from(tool)), ("path", Data::from(FOLDER))]),
    );
    for i in 0..WARMUP {
        workspace.set_host(key, publish(i));
    }
    let mut samples = Vec::with_capacity(ITERATIONS);
    let mut views = 0;
    for i in 0..ITERATIONS {
        let value = publish(WARMUP + i);
        let started = Instant::now();
        views += workspace.set_host(key, value);
        samples.push(started.elapsed());
    }
    if views == 0 {
        return Err(format!("{label}: no view drew again; is the tool mounted?").into());
    }
    report(label, &mut samples, views);
    Ok(())
}

fn main() -> BenchResult {
    let sample: serde_json::Value = serde_json::from_str(include_str!(
        "../../../examples/cabinet/providers/catalog/published.json"
    ))?;
    println!("=== Cabinet tool views ===");
    bench(
        "[1] Search Folder, catalog publishes",
        "search",
        "catalog",
        |i| {
            let mut catalog = from_json(&sample);
            if let Data::Map(fields) = &mut catalog {
                fields.insert(
                    "busy".to_owned(),
                    map([
                        ("root", Data::from(FOLDER)),
                        ("entries", Data::Integer(i as i64)),
                    ]),
                );
            }
            catalog
        },
    )?;
    bench(
        "[2] Developer, developer publishes",
        "developer",
        "developer",
        |i| {
            map([
                ("path", Data::from(FOLDER)),
                ("repo", Data::Bool(false)),
                ("seq", Data::Integer(i as i64)),
            ])
        },
    )?;
    Ok(())
}
