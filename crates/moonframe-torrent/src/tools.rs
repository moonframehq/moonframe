//! The seeder's tools around the engine: looking inside .torrent files
//! before adding them (and finding the same files already seeded, to
//! cross-seed), and creating torrents.

use {
    crate::{
        creator::{Job, Request},
        format, metainfo,
        sync::Maindata,
    },
    serde_json::{Value, json},
    std::{
        fs,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

/// How long a cross-seed may sit stopped short of every piece before its
/// check counts as done: a check can wait in a queue for a moment.
const CHECK_GRACE: Duration = Duration::from_secs(10);
/// How long a cross-seed is watched at most.
const CHECK_LIMIT: Duration = Duration::from_secs(60 * 60);

/// What became of a cross-seed added to be checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Checked {
    // keep-sorted start
    /// Checked and stopped short: its files are not these. Its name.
    Differs(String),
    /// Gone, or watched too long.
    Gone,
    /// Checked and stopped with every piece there: start it. Its name.
    Matched(String),
    /// Not added yet, or still checking.
    Waiting,
    // keep-sorted end
}

/// Where the cross-seed `hash`, added at `since`, stands.
pub(crate) fn checked(data: &Maindata, hash: &str, since: Instant) -> Checked {
    let Some(fields) = data.torrents.get(hash) else {
        return if since.elapsed() > Duration::from_secs(60) {
            Checked::Gone
        } else {
            Checked::Waiting
        };
    };
    if since.elapsed() > CHECK_LIMIT {
        return Checked::Gone;
    }
    let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("");
    let state = text("state");
    let name = text("name").to_owned();
    if !(state.starts_with("stopped") || state.starts_with("paused")) {
        return Checked::Waiting;
    }
    let progress = fields
        .get("progress")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if progress >= 1.0 {
        Checked::Matched(name)
    } else if since.elapsed() >= CHECK_GRACE {
        Checked::Differs(name)
    } else {
        Checked::Waiting
    }
}

/// The largest .torrent read: as `actions` adds.
const TORRENT_FILE: u64 = 16 * 1024 * 1024;

/// A file's bytes, when it is no larger than a .torrent gets.
fn read_small(path: &str) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > TORRENT_FILE {
        return Err("too large for a .torrent".to_owned());
    }
    fs::read(path).map_err(|e| e.to_string())
}

/// A cross-seed asked of `from`, a torrent already seeded: the folder its
/// files are in, when the one .torrent at `files` names the same content
/// (the same name and size), else why not.
pub(crate) fn cross_folder(
    files: &[String],
    from: &str,
    data: &Maindata,
) -> Result<String, String> {
    let [file] = files else {
        return Err("a cross-seed is one .torrent at a time".to_owned());
    };
    let info = read_small(file).and_then(|bytes| metainfo::read(&bytes))?;
    let fields = data
        .torrents
        .get(from)
        .ok_or_else(|| "the torrent to cross-seed from is gone".to_owned())?;
    let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("");
    let size = fields
        .get("total_size")
        .or_else(|| fields.get("size"))
        .and_then(Value::as_i64);
    if text("name") != info.name || size != Some(info.size) {
        return Err(format!(
            "{} is not the same content as {}",
            info.name,
            text("name")
        ));
    }
    let folder = text("save_path");
    if folder.is_empty() {
        return Err("its folder is not known".to_owned());
    }
    Ok(folder.to_owned())
}

/// The info hashes of the .torrent files at `paths`, those that read.
pub(crate) fn hashes(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|path| fs::read(path).ok())
        .filter_map(|bytes| metainfo::read(&bytes).ok())
        .map(|info| info.hash)
        .filter(|hash| !hash.is_empty())
        .collect()
}

/// What each .torrent file holds, and which seeded torrents have the same
/// content: same name and size, from another tracker. Adding it at that
/// torrent's save path with the check skipped seeds it at once.
pub(crate) fn inspect(paths: &[String], data: &Maindata) -> Value {
    // Only .torrent files are looked into, nothing else on the disk, and
    // none larger than a .torrent gets.
    let rows: Vec<Value> = paths
        .iter()
        .filter(|path| path.to_ascii_lowercase().ends_with(".torrent"))
        .map(|path| match read_small(path).and_then(|bytes| metainfo::read(&bytes)) {
            Ok(info) => {
                let already = !info.hash.is_empty() && data.torrents.contains_key(&info.hash);
                let matches: Vec<Value> = data
                    .torrents
                    .iter()
                    .filter(|(hash, fields)| {
                        **hash != info.hash
                            && fields.get("name").and_then(Value::as_str) == Some(info.name.as_str())
                            && fields.get("total_size").or_else(|| fields.get("size")).and_then(Value::as_i64) == Some(info.size)
                            && fields.get("progress").and_then(Value::as_f64).unwrap_or(0.0) >= 1.0
                    })
                    .map(|(hash, fields)| {
                        let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
                        json!({
                            "hash": hash,
                            "name": text("name"),
                            "tracker": format::tracker_name(&text("tracker")),
                            "save_path": text("save_path"),
                        })
                    })
                    .collect();
                json!({
                    "path": path,
                    "name": info.name,
                    "size": format::size(info.size),
                    "files": info.files.len(),
                    "private": info.private,
                    "source": info.source,
                    "trackers": info.trackers.iter().map(|t| format::tracker_name(t)).collect::<Vec<_>>(),
                    "hash": info.hash,
                    "already": already,
                    "matches": matches,
                })
            },
            Err(problem) => json!({ "path": path, "error": problem }),
        })
        .collect();
    Value::Array(rows)
}

/// A creation asked for by a mod: `create = { source, output?, trackers,
/// private, tag, comment, piece_length, skip_hidden }`. The .torrent goes
/// beside the source unless `output` says where.
pub(crate) fn request(message: &Value) -> Result<Request, String> {
    let text = |key: &str| {
        message
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let source = PathBuf::from(text("source"));
    if source.as_os_str().is_empty() {
        return Err("choose a file or folder to share".to_owned());
    }
    let output = match text("output") {
        out if !out.is_empty() => PathBuf::from(out),
        _ => {
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "torrent".to_owned());
            source.with_file_name(format!("{name}.torrent"))
        },
    };
    Ok(Request {
        source,
        output,
        trackers: text("trackers"),
        private: message
            .get("private")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        tag: text("tag"),
        comment: text("comment"),
        piece_length: message
            .get("piece_length")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        skip_hidden: message
            .get("skip_hidden")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    })
}

/// A running or finished creation, for `app.torrent.creating`.
pub(crate) fn job_json(job: &Job) -> Value {
    let progress = job.progress();
    let fraction = if progress.total > 0 {
        #[allow(clippy::cast_precision_loss)]
        let f = progress.done as f64 / progress.total as f64;
        f
    } else {
        0.0
    };
    let name = job
        .request
        .source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "name": name,
        "output": job.request.output.display().to_string(),
        "source": job.request.source.display().to_string(),
        "progress": fraction,
        "detail": format!(
            "{} of {}",
            format::size(i64::try_from(progress.done).unwrap_or(0)),
            format::size(i64::try_from(progress.total).unwrap_or(0))
        ),
        "finished": progress.finished,
        "hash": progress.hash,
        "error": progress.error,
        "private": job.request.private,
    })
}

/// Start creating; the piece length is chosen when not given.
pub(crate) fn start(request: Request) -> Job {
    Job::start(request)
}

/// The folder the content sits in: where an engine seeds it from.
pub(crate) fn seed_folder(request: &Request) -> String {
    request
        .source
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}
