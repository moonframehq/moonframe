//! What the Statistics page and the Speed tab show, built on the worker
//! from the database and what it has not written yet, every string already
//! formatted. Only the period asked for is read.

use {
    super::{
        sample::Moved,
        store::{By, Cell, Pending, Store, bucket, first},
    },
    crate::format,
    chrono::{DateTime, FixedOffset},
    serde_json::{Value, json},
    std::collections::{BTreeMap, HashMap},
};

/// A period the graph can show: its length, the server's tier it reads,
/// the seconds a point covers (each torrent's tier too), and the tier the
/// period before is read from (the finest one that still holds it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Period {
    pub id: &'static str,
    pub span: i64,
    pub tier: i64,
    pub step: i64,
    pub before: i64,
}

pub(crate) const PERIODS: [Period; 4] = [
    Period {
        id: "30m",
        span: 1800,
        tier: 10,
        step: 10,
        before: 10,
    },
    Period {
        id: "day",
        span: 86_400,
        tier: 60,
        step: 600,
        // Minutes: the period before starts on any ten minutes.
        before: 60,
    },
    Period {
        id: "week",
        span: 7 * 86_400,
        tier: 3600,
        step: 3600,
        before: 3600,
    },
    Period {
        id: "month",
        span: 30 * 86_400,
        tier: 3600,
        step: 4 * 3600,
        before: 3600,
    },
];

impl Period {
    pub(crate) fn find(id: &str) -> Option<Self> {
        PERIODS.into_iter().find(|period| period.id == id)
    }

    fn points(self) -> usize {
        usize::try_from(self.span / self.step).unwrap_or(0)
    }
}

/// The span a graph shows: `from` (inclusive) to `to` (exclusive), the
/// last point the one running now.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub period: Period,
    pub from: i64,
    pub to: i64,
    pub offset: i64,
}

impl Window {
    pub(crate) fn new(period: Period, now: i64, offset: i64) -> Self {
        let to = bucket(period.step, now, offset) + period.step;
        Self {
            period,
            from: to - period.span,
            to,
            offset,
        }
    }

    fn index(&self, start: i64) -> Option<usize> {
        if start < self.from || start >= self.to {
            return None;
        }
        usize::try_from((start - self.from) / self.period.step).ok()
    }

    fn time(&self, at: i64, pattern: &str) -> String {
        let Some(zone) = FixedOffset::east_opt(i32::try_from(self.offset).unwrap_or(0))
            .or_else(|| FixedOffset::east_opt(0))
        else {
            return String::new();
        };
        DateTime::from_timestamp(at, 0)
            .map(|time| time.with_timezone(&zone).format(pattern).to_string())
            .unwrap_or_default()
    }
}

/// The server's buckets of `tier` in `[from, to)`, written or not.
pub(crate) fn totals(
    store: &Store,
    pending: &Pending,
    tier: i64,
    from: i64,
    to: i64,
) -> BTreeMap<i64, Cell> {
    let mut cells = store.totals(tier, from, to);
    for ((_, start), cell) in pending.totals.range((tier, from)..(tier, to)) {
        cells.entry(*start).or_default().add(cell);
    }
    cells
}

/// What each torrent moved in `[from, to)`, written or not.
pub(crate) fn moved(store: &Store, pending: &Pending, tier: i64, from: i64, to: i64) -> Vec<Moved> {
    let mut out = store.moved(tier, from, to);
    out.extend(
        pending
            .traffic
            .range(first(tier, from)..first(tier, to))
            .map(|(_, moved)| moved.clone()),
    );
    out
}

/// The points of a window, each the sum of the buckets in it.
pub(crate) fn points(window: &Window, cells: &BTreeMap<i64, Cell>) -> Vec<Cell> {
    let mut points = vec![Cell::default(); window.period.points()];
    for (start, cell) in cells {
        if let Some(point) = window.index(*start).and_then(|i| points.get_mut(i)) {
            point.add(cell);
        }
    }
    points
}

/// The graph for a window: speeds down and up in a unit that suits them,
/// the axis, the labels, and the gaps marked.
pub(crate) fn chart(window: &Window, points: &[Cell]) -> Value {
    let step = window.period.step;
    let fastest = points.iter().map(|p| p.down.max(p.up)).max().unwrap_or(0) / step;
    let (unit, name) = unit(fastest);
    #[allow(clippy::cast_precision_loss)]
    let scale = |bytes: i64| (bytes as f64 / step as f64 / unit as f64 * 100.0).round() / 100.0;
    #[allow(clippy::cast_precision_loss)]
    let top = nice(fastest as f64 / unit as f64);
    let ticks: Vec<String> = (0..5)
        .map(|i| {
            let value = top * f64::from(4 - i) / 4.0;
            if value.fract() == 0.0 {
                format!("{value:.0}")
            } else {
                format!("{value:.1}")
            }
        })
        .collect();
    let count = points.len();
    let labels: Vec<Value> = [0, count / 4, count / 2, count * 3 / 4, count.saturating_sub(1)]
        .into_iter()
        .filter(|&i| i < count)
        .map(|i| json!({ "index": i + 1, "text": window.time(at(window, i), label_pattern(window.period.id)) }))
        .collect();
    let titles: Vec<String> = (0..count)
        .map(|i| window.time(at(window, i), "%b %-d, %H:%M"))
        .collect();
    json!({
        "series": [
            { "name": "Down", "points": points.iter().map(|p| scale(p.down)).collect::<Vec<_>>() },
            { "name": "Up", "points": points.iter().map(|p| scale(p.up)).collect::<Vec<_>>() },
        ],
        "max": top,
        "ticks": ticks,
        "unit": format!(" {name}"),
        "labels": labels,
        "titles": titles,
        "bands": bands(points),
        "from": window.from,
        "step": step,
    })
}

fn at(window: &Window, index: usize) -> i64 {
    window.from + i64::try_from(index).unwrap_or(0) * window.period.step
}

fn label_pattern(period: &str) -> &'static str {
    match period {
        "30m" | "day" => "%H:%M",
        "week" => "%a %-d",
        _ => "%b %-d",
    }
}

/// The unit a speed reads best in: at least ten of it, and KiB/s at the
/// least.
fn unit(fastest: i64) -> (i64, &'static str) {
    let mut unit = 1024;
    let mut names = ["KiB/s", "MiB/s", "GiB/s"].into_iter();
    let mut name = names.next().unwrap_or("KiB/s");
    for next in names {
        if fastest / (unit * 1024) < 10 {
            break;
        }
        unit *= 1024;
        name = next;
    }
    (unit, name)
}

/// The top of the axis: 1, 2 or 5 times a power of ten, above `value`.
fn nice(value: f64) -> f64 {
    if value <= 0.0 {
        return 1.0;
    }
    let power = 10f64.powf(value.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * power)
        .find(|top| *top >= value)
        .unwrap_or(10.0 * power)
}

/// Runs of points with nothing recorded (`offline`: Riptide or the engine
/// was not running) or with the VPN guard holding the torrents (`held`),
/// numbered from 1 as the chart numbers its samples.
fn bands(points: &[Cell]) -> Vec<Value> {
    let kind = |p: &Cell| {
        if p.held > p.covered {
            Some("held")
        } else if p.covered == 0 {
            Some("offline")
        } else {
            None
        }
    };
    let mut out = Vec::new();
    let mut run: Option<(usize, &str)> = None;
    for (index, point) in points.iter().enumerate() {
        let now = kind(point);
        if let Some((start, was)) = run
            && now != Some(was)
        {
            out.push(json!({ "from": start + 1, "to": index, "kind": was }));
            run = None;
        }
        if run.is_none()
            && let Some(kind) = now
        {
            run = Some((index, kind));
        }
    }
    if let Some((start, kind)) = run {
        out.push(json!({ "from": start + 1, "to": points.len(), "kind": kind }));
    }
    out
}

/// Totals for the period and the one before it, and the ratio.
pub(crate) fn summary(down: i64, up: i64, before: (i64, i64)) -> Value {
    json!({
        "down": format::size(down),
        "up": format::size(up),
        "down_before": format::size(before.0),
        "up_before": format::size(before.1),
        "down_delta": delta(down, before.0),
        "up_delta": delta(up, before.1),
        "ratio": ratio(down, up),
        "ratio_before": ratio(before.0, before.1),
    })
}

fn delta(now: i64, before: i64) -> Value {
    if before <= 0 {
        return Value::Null;
    }
    #[allow(clippy::cast_precision_loss)]
    let change = (now - before) as f64 / before as f64 * 100.0;
    json!(format!(
        "{}{change:.0}%",
        if change >= 0.0 {
            "+"
        } else {
            ""
        }
    ))
}

fn ratio(down: i64, up: i64) -> String {
    match (down, up) {
        (0, 0) => "–".to_owned(),
        (0, _) => "∞".to_owned(),
        #[allow(clippy::cast_precision_loss)]
        _ => format::ratio(up as f64 / down as f64),
    }
}

/// The torrents, trackers or categories that uploaded most of `moved`.
pub(crate) fn top(moved: &[Moved], by: By) -> Value {
    let mut groups: HashMap<&str, (&str, i64, i64)> = HashMap::new();
    for row in moved {
        let (key, label) = match by {
            By::Torrent => (&row.hash, &row.name),
            By::Tracker => (&row.tracker, &row.tracker),
            By::Category => (&row.category, &row.category),
        };
        let group = groups.entry(key).or_insert((label, 0, 0));
        if group.0.is_empty() {
            group.0 = label;
        }
        group.1 += row.down;
        group.2 += row.up;
    }
    let mut groups: Vec<(&str, (&str, i64, i64))> = groups
        .into_iter()
        .filter(|(_, (_, down, up))| *up > 0 || *down > 0)
        .collect();
    let total: i64 = groups.iter().map(|(_, g)| g.2).sum();
    groups.sort_by(|a, b| b.1.2.cmp(&a.1.2).then(b.1.1.cmp(&a.1.1)).then(a.0.cmp(b.0)));
    groups
        .into_iter()
        .take(8)
        .map(|(id, (label, down, up))| {
            let label = match (by, label.is_empty()) {
                (By::Category, true) => "Uncategorized",
                (By::Tracker, true) => "No tracker",
                (By::Torrent, true) => id,
                _ => label,
            };
            #[allow(clippy::cast_precision_loss)]
            let share = if total > 0 {
                up as f64 / total as f64
            } else {
                0.0
            };
            json!({
                "id": id,
                "label": label,
                "up": format::size(up),
                "down": format::size(down),
                "ratio": ratio(down, up),
                "share": (share * 1000.0).round() / 1000.0,
            })
        })
        .collect()
}

/// Upload by hour of the week over the last four weeks: a column per hour,
/// Monday at the top, each a level from 0 (nothing) to 4.
pub(crate) fn week(store: &Store, pending: &Pending, now: i64, offset: i64) -> Value {
    let to = bucket(3600, now, offset) + 3600;
    let cells = totals(store, pending, 3600, to - 28 * 86_400, to);
    let mut grid = [[0i64; 7]; 24];
    for (start, cell) in &cells {
        let local = start + offset;
        // 1970-01-01 was a Thursday: day 0 is weekday 3 counted from Monday.
        let weekday = usize::try_from((local.div_euclid(86_400) + 3).rem_euclid(7)).unwrap_or(0);
        let hour = usize::try_from(local.rem_euclid(86_400) / 3600).unwrap_or(0);
        grid[hour][weekday] += cell.up;
    }
    let busiest = grid.iter().flatten().copied().max().unwrap_or(0);
    let level = |up: i64| {
        if up <= 0 || busiest <= 0 {
            0
        } else {
            ((up * 4 + busiest - 1) / busiest).clamp(1, 4)
        }
    };
    let columns: Vec<Vec<i64>> = grid
        .iter()
        .map(|days| days.iter().map(|&up| level(up)).collect())
        .collect();
    let tooltips: Vec<String> = grid
        .iter()
        .enumerate()
        .map(|(hour, days)| {
            format!(
                "{hour:02}:00 · {} up over four weeks",
                format::size(days.iter().sum())
            )
        })
        .collect();
    json!({ "columns": columns, "tooltips": tooltips, "labels": ["00:00", "23:00"] })
}

/// Upload a day for the last year, in MiB, oldest first.
pub(crate) fn year(store: &Store, pending: &Pending, now: i64, offset: i64) -> Value {
    let today = bucket(86_400, now, offset);
    let from = today - 364 * 86_400;
    let cells = totals(store, pending, 86_400, from, today + 86_400);
    let mut days = vec![0i64; 365];
    for (start, cell) in &cells {
        // A day across a clock change is 23 or 25 hours: round.
        let index = (start - from + 43_200).div_euclid(86_400);
        if let Some(day) = usize::try_from(index).ok().and_then(|i| days.get_mut(i))
            && cell.up > 0
        {
            *day += (cell.up + 1024 * 1024 - 1) / (1024 * 1024);
        }
    }
    let window = Window {
        period: PERIODS[0],
        from,
        to: today,
        offset,
    };
    json!({ "start": window.time(from, "%Y-%m-%d"), "days": days })
}

/// What moved between two points of the graph, picked as the times they
/// start (both included), and which torrents moved it. The span stays where
/// it was picked as the graph moves on: `from` and `to` are its points in
/// this window, from 1, and nil once it has left it.
pub(crate) fn span(store: &Store, pending: &Pending, window: &Window, pick: (i64, i64)) -> Value {
    let step = window.period.step;
    let from = pick.0.min(pick.1);
    let to = pick.0.max(pick.1) + step;
    let shown = to > window.from && from < window.to;
    let point = |at: i64| (at.clamp(window.from, window.to - step) - window.from) / step + 1;
    let (first, last) = (point(from), point(to - step));
    let cells = totals(store, pending, window.period.tier, from, to);
    let (down, up) = cells
        .values()
        .fold((0, 0), |(d, u), c| (d + c.down, u + c.up));
    json!({
        "from": shown.then_some(first),
        "to": shown.then_some(last),
        "title": format!(
            "{} – {}",
            window.time(from, "%b %-d, %H:%M"),
            window.time(to, "%b %-d, %H:%M")
        ),
        "down": format::size(down),
        "up": format::size(up),
        "torrents": top(&moved(store, pending, window.period.step, from, to), By::Torrent),
    })
}

/// The period's buckets as CSV: when each starts, the bytes moved, and
/// whether it was recorded.
pub(crate) fn csv(window: &Window, points: &[Cell]) -> String {
    let mut out = String::from("start,seconds,downloaded_bytes,uploaded_bytes,state\n");
    for (index, point) in points.iter().enumerate() {
        let state = if point.held > point.covered {
            "held"
        } else if point.covered == 0 {
            "offline"
        } else {
            "recorded"
        };
        out.push_str(&format!(
            "{},{},{},{},{state}\n",
            window.time(at(window, index), "%Y-%m-%dT%H:%M:%S%:z"),
            window.period.step,
            point.down,
            point.up,
        ));
    }
    out
}
