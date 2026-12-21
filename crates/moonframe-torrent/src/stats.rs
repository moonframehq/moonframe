//! Statistics and speed history. Every poll the provider already runs,
//! what each torrent moved goes to a worker thread with a SQLite file of
//! the server's own (`stats-<server>.sqlite3` beside `riptide-vpn.json`),
//! attributed to its category and tracker; the worker writes once a
//! minute. Recording runs whatever shows; reading only while it does.
//!
//! Publishes, in `app.torrent`:
//!
//! - `statistics`, while the Statistics page shows: `{ period, recorded,
//!   pin, problem, chart = { series, max, ticks, unit, labels, titles,
//!   bands = { { from, to, kind = "offline" | "held" } } }, totals = {
//!   down, up, down_before, up_before, down_delta, up_delta, ratio,
//!   ratio_before }, ratio (0 to 1 per point), top = { torrents, trackers,
//!   categories } (each `{ id, label, up, down, ratio, share }`), week =
//!   { columns, tooltips, labels }, year = { start, days }, span? }`
//! - `selected.speed`, while the Speed tab shows: `{ id, period, chart,
//!   down, up }`
//!
//! Messages: `stats_period = "30m" | "day" | "week" | "month"`;
//! `stats_pin = index` (a point of the graph: the first click starts a
//! span, the next ends it; `false` clears it); and, from a writer only,
//! `stats_export = { path }` (a `.csv` the user picked).

// keep-sorted start
mod report;
mod sample;
mod store;
mod worker;
// keep-sorted end

use {
    crate::{Provider, profiles, qbit::Client, vpn},
    moonframe_providers::Handle,
    report::Period,
    sample::Sampler,
    serde_json::{Value, json},
    std::time::{Duration, Instant},
    worker::{Answer, Ask, Job, Worker},
};

/// How often the page or tab that shows is asked again.
const REFRESH: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Stats {
    worker: Option<Worker>,
    /// Whether opening was tried, so a failure is not retried every poll.
    opened: bool,
    sampler: Sampler,
    /// The graph's period; a day until one is picked.
    period: Option<Period>,
    /// The first point of a span being picked, and the span picked, as the
    /// times their points start: they stay put as the graph moves on.
    pin: Option<i64>,
    span: Option<(i64, i64)>,
    next: u64,
    asked: Option<(Ask, Instant)>,
    /// The last answers for the page, and for one torrent's tab.
    page: Value,
    speed: Value,
    problem: Option<String>,
}

impl Stats {
    /// Let the worker wake the provider when an answer is ready.
    pub(crate) fn attach(&self, host: &Handle) {
        if let Some(worker) = &self.worker {
            worker.attach(host);
        }
    }

    /// When the point `index` (from 1) of the graph last published starts.
    fn time_of(&self, index: i64) -> Option<i64> {
        let chart = &self.page["chart"];
        let count = i64::try_from(chart["titles"].as_array()?.len()).ok()?;
        if !(1..=count).contains(&index) {
            return None;
        }
        chart["from"]
            .as_i64()?
            .checked_add((index - 1).checked_mul(chart["step"].as_i64()?)?)
    }

    /// The point of the graph last published that starts at `at`, if shown.
    fn point_of(&self, at: i64) -> Option<i64> {
        let chart = &self.page["chart"];
        let (from, step) = (chart["from"].as_i64()?, chart["step"].as_i64()?);
        let count = i64::try_from(chart["titles"].as_array()?.len()).ok()?;
        let index = (at - from).div_euclid(step) + 1;
        (1..=count).contains(&index).then_some(index)
    }

    fn period(&self) -> Period {
        self.period
            .or_else(|| Period::find("day"))
            .unwrap_or(report::PERIODS[0])
    }
}

impl Provider {
    /// Sample this poll, take the worker's answers, and ask for what shows
    /// when it is due. Runs for parked servers too: each records its own.
    pub(crate) fn record_stats(&mut self) {
        self.open_stats();
        let Some(worker) = &self.stats.worker else {
            return;
        };
        if self.connected {
            let held = self.guard.as_ref().is_some_and(vpn::Guard::holds);
            let sample = self.stats.sampler.sample(&self.data, crate::now(), held);
            worker.send(Job::Record(sample));
        } else {
            self.stats.sampler.pause();
        }
        let mut notices = Vec::new();
        while let Ok(answer) = worker.answers.try_recv() {
            match answer {
                Answer::Ready { id, value } => {
                    if let Some((ask, _)) = &self.stats.asked
                        && ask.id == id
                    {
                        if ask.torrent.is_some() {
                            self.stats.speed = value;
                        } else {
                            self.stats.page = value;
                        }
                    }
                },
                Answer::Exported(Ok(path)) => {
                    notices.push(("success", "Statistics exported".to_owned(), path))
                },
                Answer::Exported(Err(problem)) => {
                    notices.push(("error", "Statistics not exported".to_owned(), problem));
                },
                Answer::Problem(problem) => {
                    if self.stats.problem.as_ref() != Some(&problem) {
                        notices.push(("error", "Statistics".to_owned(), problem.clone()));
                    }
                    self.stats.problem = Some(problem);
                },
            }
        }
        for (level, title, body) in notices {
            self.notify(level, title, body);
        }
        self.ask_stats(false);
    }

    fn open_stats(&mut self) {
        if self.stats.opened || cfg!(test) {
            return;
        }
        let Some(url) = self.client.as_ref().map(Client::url) else {
            return;
        };
        self.stats.opened = true;
        let path = vpn::file().with_file_name(format!("stats-{}.sqlite3", profiles::id(url)));
        match Worker::spawn(path) {
            Ok(worker) => self.stats.worker = Some(worker),
            Err(problem) => self.stats.problem = Some(problem),
        }
    }

    /// Ask for the page or the open Speed tab when it is due (`now`: at
    /// once, the choice changed), and forget what no longer shows.
    fn ask_stats(&mut self, now: bool) {
        let torrent = match (self.choice.page.as_str(), &self.choice.selected) {
            ("statistics", _) => None,
            ("torrents", Some(hash)) if self.choice.tab == "speed" => Some(hash.clone()),
            _ => {
                self.stats.asked = None;
                self.stats.page = Value::Null;
                self.stats.speed = Value::Null;
                return;
            },
        };
        let Some(worker) = &self.stats.worker else {
            return;
        };
        let mut ask = Ask {
            id: 0,
            period: self.stats.period(),
            torrent,
            span: self.stats.span,
        };
        let due = match &self.stats.asked {
            Some((last, at)) => {
                now || at.elapsed() >= REFRESH
                    || Ask {
                        id: 0,
                        ..last.clone()
                    } != ask
            },
            None => true,
        };
        if due {
            self.stats.next += 1;
            ask.id = self.stats.next;
            worker.send(Job::Ask(ask.clone()));
            self.stats.asked = Some((ask, Instant::now()));
        }
    }

    /// The statistics messages. Returns whether it was one.
    pub(crate) fn receive_stats(&mut self, message: &Value) -> bool {
        if let Some(period) = message.get("stats_period").and_then(Value::as_str) {
            if let Some(period) = Period::find(period) {
                self.stats.period = Some(period);
                self.stats.pin = None;
                self.stats.span = None;
                self.stats.speed = Value::Null;
                self.ask_stats(true);
            }
            return true;
        }
        if let Some(pin) = message.get("stats_pin") {
            match pin
                .as_i64()
                .filter(|i| *i > 0)
                .and_then(|i| self.stats.time_of(i))
            {
                Some(at) => {
                    if let Some(first) = self.stats.pin.take() {
                        self.stats.span = Some((first, at));
                    } else {
                        self.stats.pin = Some(at);
                        self.stats.span = Some((at, at));
                    }
                },
                _ => {
                    self.stats.pin = None;
                    self.stats.span = None;
                },
            }
            self.ask_stats(true);
            return true;
        }
        if let Some(export) = message.get("stats_export") {
            match (&self.stats.worker, export["path"].as_str()) {
                (Some(worker), Some(path)) => {
                    worker.send(Job::Export {
                        path: path.into(),
                        period: self.stats.period(),
                    });
                    self.acknowledge(message);
                },
                _ => self.notify(
                    "error",
                    "Statistics not exported".to_owned(),
                    "Nothing is recorded yet".to_owned(),
                ),
            }
            return true;
        }
        false
    }

    /// `statistics` for the topic: the page while it shows.
    pub(crate) fn stats_page(&self) -> Value {
        if self.choice.page != "statistics" {
            return Value::Null;
        }
        let mut page = if self.stats.page.is_object() {
            self.stats.page.clone()
        } else {
            json!({ "period": self.stats.period().id, "loading": true })
        };
        page["pin"] = json!(self.stats.pin.and_then(|at| self.stats.point_of(at)));
        page["problem"] = json!(self.stats.problem);
        page
    }

    /// `selected.speed`: the torrent's graph while its Speed tab shows.
    pub(crate) fn stats_speed(&self, hash: &str) -> Value {
        if self.choice.tab != "speed" || self.stats.speed["id"] != hash {
            return Value::Null;
        }
        self.stats.speed.clone()
    }
}

#[cfg(test)]
mod bench;
#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;
