//! The thread that owns a server's statistics database: it takes each
//! poll's sample, writes at most once a minute, and answers what the page
//! or the Speed tab asks, then wakes the provider to publish it. Neither
//! the provider's poll nor the window waits on the disk.

use {
    super::{
        report::{self, Period, Window},
        sample::Sample,
        store::{By, Cell, Pending, Store, first},
    },
    chrono::{Local, Offset, TimeZone},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        sync::{
            Arc, OnceLock,
            mpsc::{self, Receiver, RecvTimeoutError, Sender},
        },
        thread,
        time::Duration,
    },
};

/// How often what was sampled is written.
const WRITE_EVERY: i64 = 60;

/// What the provider asks for. `page` asks for the whole page, `torrent`
/// for one torrent's graph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ask {
    pub id: u64,
    pub period: Period,
    pub torrent: Option<String>,
    /// The span picked, as the times its first and last points start.
    pub span: Option<(i64, i64)>,
}

pub(crate) enum Job {
    Record(Sample),
    Ask(Ask),
    Export { path: PathBuf, period: Period },
}

pub(crate) enum Answer {
    /// The answer to the ask numbered `id`.
    Ready { id: u64, value: Value },
    /// A CSV was written (`Ok`: where) or not.
    Exported(Result<String, String>),
    /// The database could not be opened or written.
    Problem(String),
}

pub(crate) struct Worker {
    jobs: Sender<Job>,
    pub answers: Receiver<Answer>,
    /// The provider's handle, once a tick has given it: a parked server's
    /// session steps without one, and needs no wake.
    wake: Arc<OnceLock<Handle>>,
}

impl Worker {
    pub(crate) fn spawn(path: PathBuf) -> Result<Self, String> {
        let (jobs, inbox) = mpsc::channel();
        let (outbox, answers) = mpsc::channel();
        let wake = Arc::new(OnceLock::new());
        let handle = Arc::clone(&wake);
        thread::Builder::new()
            .name("riptide-statistics".into())
            .spawn(move || run(&path, &inbox, &outbox, &handle))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            jobs,
            answers,
            wake,
        })
    }

    pub(crate) fn attach(&self, host: &Handle) {
        if self.wake.get().is_none() {
            let _ = self.wake.set(host.clone());
        }
    }

    pub(crate) fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }
}

/// Seconds east of UTC on the local clock at `at`.
pub(crate) fn offset(at: i64) -> i64 {
    chrono::DateTime::from_timestamp(at, 0).map_or(0, |time| {
        i64::from(
            Local
                .offset_from_utc_datetime(&time.naive_utc())
                .fix()
                .local_minus_utc(),
        )
    })
}

fn run(path: &Path, inbox: &Receiver<Job>, outbox: &Sender<Answer>, wake: &OnceLock<Handle>) {
    let mut store = match Store::open(path) {
        Ok(store) => store,
        Err(problem) => {
            let _ = outbox.send(Answer::Problem(format!(
                "Cannot open {}: {problem}",
                path.display()
            )));
            return;
        },
    };
    let mut pending = Pending::default();
    let mut written = crate::now();
    let tell = |answer: Answer| {
        let _ = outbox.send(answer);
        if let Some(handle) = wake.get() {
            handle.wake();
        }
    };
    loop {
        let job = inbox.recv_timeout(Duration::from_secs(5));
        let now = crate::now();
        match job {
            Ok(Job::Record(sample)) => pending.add(&sample, offset(sample.at)),
            Ok(Job::Ask(ask)) => {
                let value = answer(&store, &pending, &ask, now, offset(now));
                tell(Answer::Ready { id: ask.id, value });
            },
            Ok(Job::Export { path, period }) => {
                tell(Answer::Exported(export(
                    &store, &pending, &path, period, now,
                )));
            },
            Err(RecvTimeoutError::Timeout) => {},
            Err(RecvTimeoutError::Disconnected) => {
                write(&mut store, &mut pending, now, outbox);
                return;
            },
        }
        if now - written >= WRITE_EVERY {
            written = now;
            write(&mut store, &mut pending, now, outbox);
        }
    }
}

fn write(store: &mut Store, pending: &mut Pending, now: i64, outbox: &Sender<Answer>) {
    if pending.is_empty() {
        return;
    }
    match store.write(pending, now) {
        Ok(()) => *pending = Pending::default(),
        Err(error) => {
            // Kept for the next try; a full disk should not lose the minute.
            let _ = outbox.send(Answer::Problem(format!("Cannot save statistics: {error}")));
        },
    }
}

/// The page for a period, or one torrent's graph.
pub(crate) fn answer(store: &Store, pending: &Pending, ask: &Ask, now: i64, offset: i64) -> Value {
    let period = ask.period;
    let window = Window::new(period, now, offset);
    let totals = report::totals(store, pending, period.tier, window.from, window.to);
    if let Some(hash) = &ask.torrent {
        let cells = torrent(store, pending, &window, hash, &totals);
        let points = report::points(&window, &cells);
        let (down, up) = sums(&cells);
        return json!({
            "id": hash,
            "period": period.id,
            "chart": report::chart(&window, &points),
            "down": crate::format::size(down),
            "up": crate::format::size(up),
        });
    }
    let points = report::points(&window, &totals);
    let (down, up) = sums(&totals);
    let earlier = report::totals(
        store,
        pending,
        period.before,
        window.from - period.span,
        window.from,
    );
    let moved = report::moved(store, pending, period.step, window.from, window.to);
    let top = |by| report::top(&moved, by);
    json!({
        "period": period.id,
        "recorded": totals.values().any(|c| c.covered > 0 || c.held > 0),
        "chart": report::chart(&window, &points),
        "totals": report::summary(down, up, sums(&earlier)),
        "ratio": ratio_trend(&points),
        "top": {
            "torrents": top(By::Torrent),
            "trackers": top(By::Tracker),
            "categories": top(By::Category),
        },
        "week": report::week(store, pending, now, offset),
        "year": report::year(store, pending, now, offset),
        "span": ask.span.map(|pick| report::span(store, pending, &window, pick)),
    })
}

/// One torrent's buckets, with the server's record of what was covered,
/// so its graph marks the same gaps.
fn torrent(
    store: &Store,
    pending: &Pending,
    window: &Window,
    hash: &str,
    totals: &BTreeMap<i64, Cell>,
) -> BTreeMap<i64, Cell> {
    let tier = window.period.step;
    let mut cells = store.torrent(tier, window.from, window.to, hash);
    for ((_, start, ..), moved) in pending
        .traffic
        .range(first(tier, window.from)..first(tier, window.to))
        .filter(|((_, _, key, ..), _)| key == hash)
    {
        let cell = cells.entry(*start).or_default();
        cell.down += moved.down;
        cell.up += moved.up;
    }
    for (start, total) in totals {
        let cell = cells.entry(*start).or_default();
        cell.covered = total.covered;
        cell.held = total.held;
    }
    cells
}

fn sums(cells: &BTreeMap<i64, Cell>) -> (i64, i64) {
    cells
        .values()
        .fold((0, 0), |(d, u), c| (d + c.down, u + c.up))
}

/// The ratio across the period as it went, from 0 to 1 of its highest,
/// for a sparkline.
fn ratio_trend(points: &[Cell]) -> Vec<f64> {
    let mut down = 0;
    let mut up = 0;
    #[allow(clippy::cast_precision_loss)]
    let ratios: Vec<f64> = points
        .iter()
        .map(|p| {
            down += p.down;
            up += p.up;
            if down > 0 {
                (up as f64 / down as f64).min(100.0)
            } else {
                0.0
            }
        })
        .collect();
    let highest = ratios.iter().copied().fold(0.0, f64::max);
    ratios
        .into_iter()
        .map(|r| {
            if highest > 0.0 {
                (r / highest * 1000.0).round() / 1000.0
            } else {
                0.0
            }
        })
        .collect()
}

/// Write the period's graph as CSV to `path`, which the user picked: only
/// a `.csv` file, never anything else the provider can reach.
fn export(
    store: &Store,
    pending: &Pending,
    path: &Path,
    period: Period,
    now: i64,
) -> Result<String, String> {
    let is_csv = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    if !path.is_absolute() || !is_csv {
        return Err("Pick a .csv file to save to".to_owned());
    }
    let offset = offset(now);
    let window = Window::new(period, now, offset);
    let totals = report::totals(store, pending, period.tier, window.from, window.to);
    let points = report::points(&window, &totals);
    write_csv(path, &report::csv(&window, &points))?;
    Ok(path.display().to_string())
}

/// Write beside the target and rename over it: never through a symlink at
/// the path, never into a folder that is not one, and never half a file.
pub(crate) fn write_csv(path: &Path, text: &str) -> Result<String, String> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err("Pick a regular .csv file to save to".to_owned());
    }
    let folder = path
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .filter(|p| p.is_dir())
        .ok_or_else(|| "Pick a folder that exists".to_owned())?;
    let name = path
        .file_name()
        .ok_or_else(|| "Pick a file name".to_owned())?;
    let temporary = folder.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    // Written privately, then given the mode of the file it replaces, so a
    // private export stays private.
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    let kept = std::fs::metadata(folder.join(name)).map(|m| m.permissions());
    let written = std::io::Write::write_all(&mut file, text.as_bytes())
        .and_then(|()| kept.map_or(Ok(()), |mode| file.set_permissions(mode)))
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&temporary, folder.join(name)));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    Ok(String::new())
}
