//! One picture of a file at a moment, as large as asked: a clip's poster, or
//! what the user draws on once they pause. Made on a thread of its own, so
//! playing never waits for it, and kept in the file's cache folder.

use {
    crate::{cache, input, probe, thumbs, video::VideoSource},
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::mpsc::{self, Sender},
        thread,
    },
};

/// The widest a still is, and what it is unless asked.
const WIDEST: u32 = 3840;
const WIDTH: u32 = 1280;
/// The most kept for one file: past it, the oldest goes.
const MOST: usize = 48;

/// What to do with each still made: its reply.
type Answer = Box<dyn FnOnce(Value) + Send>;

pub struct Stills(Sender<(Value, Answer)>);

impl Stills {
    pub fn new() -> Self {
        let (work, asked) = mpsc::channel::<(Value, Answer)>();
        let spawned = thread::Builder::new().name("stills".into()).spawn(move || {
            for (asked, answer) in asked {
                let path = asked["path"].as_str().unwrap_or_default();
                let at = asked["at"].as_f64().unwrap_or(0.).max(0.);
                let mut reply = still(path, at, asked["width"].as_f64())
                    .unwrap_or_else(|error| json!({ "error": error }));
                reply["path"] = json!(input::path(path));
                reply["at"] = json!(at);
                answer(reply);
            }
        });
        if let Err(error) = spawned {
            eprintln!("stills: {error}");
        }
        Self(work)
    }

    /// `{ path, at, width? }`: `answer` hears `{ path, at, file, width,
    /// height, duration }`, the file's seconds the last, or `error`.
    pub fn want(&self, asked: Value, answer: impl FnOnce(Value) + Send + 'static) {
        let _ = self.0.send((asked, Box::new(answer)));
    }
}

fn still(path: &str, at: f64, width: Option<f64>) -> Result<Value, String> {
    let mut source = VideoSource::open(path)?;
    let (full_width, full_height) = source.size();
    let most = full_width.clamp(2, WIDEST);
    let width = (width.map_or(WIDTH, |width| width as u32)).clamp(2, most) & !1;
    let height =
        ((f64::from(width) * f64::from(full_height) / f64::from(full_width.max(1))).round() as u32
            & !1)
            .max(2);
    let dir = cache::folder(path)?;
    let file = dir.join(format!("still-{}-{width}.png", (at * 1000.).round() as u64));
    if !file.is_file() {
        // Past the last picture, the last there is.
        let frame = source
            .rgba_at(at, width, height)?
            .ok_or("no picture there")?;
        let mut encoder = thumbs::png_encoder(width, height)?;
        let png = thumbs::encode(&mut encoder, &thumbs::drop_alpha(frame))?;
        cache::write(&file, &png)?;
        prune(&dir);
    }
    Ok(
        json!({ "file": file.to_string_lossy(), "width": width, "height": height, "duration": probe::probe(path)?["duration"] }),
    )
}

/// Drops the oldest stills in `dir` past [`MOST`].
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut stills: Vec<_> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("still-") && name.ends_with(".png")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    if stills.len() <= MOST {
        return;
    }
    stills.sort();
    for (_, path) in &stills[..stills.len() - MOST] {
        let _ = std::fs::remove_file(path);
    }
}
