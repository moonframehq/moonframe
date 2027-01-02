//! What is kept, and what follows from it: the lines of the log and what is
//! wrong now. Both are worked out from the events by when they happened, so
//! the order they are heard in does not matter, and a night's worth read in
//! the morning gives what hearing it live would have.

use {
    crate::event::{Event, Heard, State},
    serde_json::{Value, json},
    std::collections::{BTreeMap, BTreeSet},
};

/// The most events kept.
pub const MOST: usize = 3000;
/// The most lines published.
const LINES: usize = 300;
/// The most told of one problem's past, and of its members.
const PAST: usize = 20;
const MEMBERS: usize = 50;
/// How far apart a service's push and its own records may put one happening.
const CLOSE: u64 = 120;

#[derive(Default)]
pub struct Log {
    events: BTreeMap<String, Event>,
}

/// What changed on adding an event, for the store.
#[derive(Debug, Eq, PartialEq)]
pub enum Added {
    Nothing,
    /// The event with this id is new or said again.
    Kept(String),
}

/// Whose numbering an id is of: what comes before its first colon.
fn origin(id: &str) -> &str {
    id.split(':').next().unwrap_or(id)
}

/// What an event is about: its source, thing, and which of several.
type Whose<'a> = (&'a str, &'a str, Option<&'a str>);

fn whose(one: &Event) -> Whose<'_> {
    (&one.source, &one.thing, one.who())
}

fn close(a: u64, b: u64) -> bool {
    a.abs_diff(b) <= CLOSE
}

impl Log {
    pub fn load(events: impl IntoIterator<Item = Event>) -> Self {
        let events = events.into_iter().map(|one| (one.id.clone(), one));
        Self {
            events: events.collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// How much room a source's events take, in bytes.
    pub fn size(&self, source: &str) -> u64 {
        let of_it = self.events.values().filter(|one| one.source == source);
        of_it
            .filter_map(|one| serde_json::to_vec(one).ok())
            .map(|text| text.len() as u64)
            .sum()
    }

    pub fn get(&self, id: &str) -> Option<&Event> {
        self.events.get(id)
    }

    /// Says more of an event, such as which jobs of a run failed.
    pub fn tell(&mut self, id: &str, text: String) -> bool {
        let Some(one) = self.events.get_mut(id) else {
            return false;
        };
        one.text = text;
        true
    }

    /// Those of a source in `state`, the newest first.
    pub fn of(&self, source: &str, state: State) -> Vec<&Event> {
        let all = self.sorted().into_iter();
        all.filter(|one| one.source == source && one.state == state)
            .collect()
    }

    pub fn remove(&mut self, id: &str) -> bool {
        self.events.remove(id).is_some()
    }

    /// Forgets a source, and says which events went.
    pub fn forget(&mut self, source: &str) -> Vec<String> {
        let of_it = self.events.values().filter(|one| one.source == source);
        let gone: Vec<String> = of_it.map(|one| one.id.clone()).collect();
        gone.iter().for_each(|id| drop(self.events.remove(id)));
        gone
    }

    pub fn add(&mut self, event: Event) -> Added {
        if let Some(kept) = self.events.get_mut(&event.id) {
            return again(kept, event);
        }
        // The service's records number it in a way of their own: the same
        // happening was heard the other way if one like it is as good as then.
        let twin = self.events.values_mut().find(|one| {
            origin(&one.id) != origin(&event.id)
                && one.source == event.source
                && close(one.at, event.at)
                && (one.state == event.state
                    && one.thing == event.thing
                    && (one.who() == event.who() || event.who().is_none())
                    // Records may not say which alert it was of, or how it stood.
                    || event.heard == Heard::Pull && event.state == State::Info && one.title == event.title)
        });
        if let Some(twin) = twin {
            twin.seen = twin.seen.max(event.seen);
            return Added::Nothing;
        }
        let id = event.id.clone();
        self.events.insert(id.clone(), event);
        Added::Kept(id)
    }

    /// Takes out what is over the limit: passes first, never what still
    /// stands as wrong. The pass that ended a failure goes after it, as the
    /// failure would stand again without it.
    pub fn trim(&mut self, now: u64) -> Vec<String> {
        let over = self.events.len().saturating_sub(MOST);
        if over == 0 {
            return Vec::new();
        }
        let open: BTreeSet<String> = self
            .standing(now)
            .into_iter()
            .map(|one| one.id.clone())
            .collect();
        let mut ends: BTreeSet<&str> = BTreeSet::new();
        let mut failed: BTreeSet<Whose<'_>> = BTreeSet::new();
        let mut old: Vec<&Event> = self.events.values().collect();
        old.sort_by_key(|one| (one.at, !one.state.is_bad()));
        for one in &old {
            if one.state.is_bad() {
                failed.insert(whose(one));
            } else if one.state == State::Ok && failed.remove(&whose(one)) {
                ends.insert(&one.id);
            }
        }
        old.retain(|one| !open.contains(&one.id));
        // Stable: of one time, a failure still comes before its end.
        old.sort_by_key(|one| one.state.is_bad() || ends.contains(one.id.as_str()));
        let gone: Vec<String> = old.iter().take(over).map(|one| one.id.clone()).collect();
        gone.iter().for_each(|id| drop(self.events.remove(id)));
        gone
    }

    /// The events that stand as wrong: of each thing's members, the newest
    /// that says how it stands, where that is bad.
    pub fn standing(&self, now: u64) -> Vec<&Event> {
        let mut newest: BTreeMap<Whose<'_>, &Event> = BTreeMap::new();
        for one in self.events.values() {
            // What runs again is as it was until it ends.
            if matches!(one.state, State::Run | State::Info) {
                continue;
            }
            let held = newest.entry(whose(one)).or_insert(one);
            // Of two at once, that it is fine: a problem that lasts is said again.
            if (one.at, !one.state.is_bad()) > (held.at, !held.state.is_bad()) {
                *held = one;
            }
        }
        newest
            .into_values()
            .filter(|one| one.state.is_bad() && one.until.is_none_or(|until| until > now))
            .collect()
    }

    /// Clears what a source's own list of problems, read at `read`, no longer
    /// has: how an end nobody was told of is noticed.
    pub fn settle(
        &mut self,
        source: &str,
        active: &BTreeSet<(String, Option<String>)>,
        read: u64,
    ) -> Vec<String> {
        let mut ended = Vec::new();
        for one in self.standing(read) {
            if one.source != source
                || one.seen + CLOSE > read
                || active.contains(&(one.thing.clone(), one.who().map(str::to_owned)))
            {
                continue;
            }
            let mut end = one.clone();
            end.id = format!("{}:gone", one.id);
            (end.at, end.seen, end.times) = (read, read, 1);
            (end.state, end.heard, end.value) = (State::Ok, Heard::Pull, None);
            end.text = "cleared while nobody was listening".to_owned();
            ended.push(end);
        }
        let ids = ended.iter().map(|one| one.id.clone()).collect();
        self.events
            .extend(ended.into_iter().map(|one| (one.id.clone(), one)));
        ids
    }

    fn sorted(&self) -> Vec<&Event> {
        let mut all: Vec<&Event> = self.events.values().collect();
        all.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
        all
    }

    /// The log's lines, newest first, with `words` in them, of the sources a
    /// reader `sees`: what one rule said
    /// of several at once is one line, as are passes in a row.
    pub fn lines(&self, words: &str, sees: &dyn Fn(&str) -> bool) -> Vec<Value> {
        let words = words.to_lowercase();
        let wanted = |one: &&Event| {
            if !sees(&one.source) {
                return false;
            }
            if words.is_empty() {
                return true;
            }
            let said = format!(
                "{} {} {}",
                one.title,
                one.member.as_deref().unwrap_or(""),
                one.text
            );
            words
                .split_whitespace()
                .all(|word| said.to_lowercase().contains(word))
        };
        let mut groups: Vec<Vec<&Event>> = Vec::new();
        for one in self.sorted().into_iter().filter(wanted) {
            if let Some(group) = groups.last_mut().filter(|group| joins(group, one)) {
                group.push(one);
            } else if groups.len() == LINES {
                break;
            } else {
                groups.push(vec![one]);
            }
        }
        groups.iter().map(|group| line(group)).collect()
    }

    /// What is wrong now, the newest first, each with its members and past.
    pub fn problems(&self, now: u64, sees: &dyn Fn(&str) -> bool) -> Vec<Value> {
        let mut things: BTreeMap<(&str, &str), Vec<&Event>> = BTreeMap::new();
        let standing = self.standing(now).into_iter();
        for one in standing.filter(|one| sees(&one.source)) {
            things
                .entry((&one.source, &one.thing))
                .or_default()
                .push(one);
        }
        let all = self.sorted();
        let mut out: Vec<(u64, Value)> = things
            .into_iter()
            .map(|((source, thing), mut members)| {
                let past: Vec<&&Event> = all
                    .iter()
                    .filter(|one| one.source == source && one.thing == thing)
                    .collect();
                members.sort_by(|a, b| {
                    let (a, b) = (a.value.unwrap_or(f64::MIN), b.value.unwrap_or(f64::MIN));
                    b.total_cmp(&a)
                });
                let since = members
                    .iter()
                    .map(|one| began(&past, one))
                    .min()
                    .unwrap_or(now);
                (since, problem(&members, &past, since))
            })
            .collect();
        out.sort_by_key(|one| std::cmp::Reverse(one.0));
        out.into_iter().map(|(_, one)| one).collect()
    }
}

/// An event heard before: how it goes on, unless what came is the older.
fn again(kept: &mut Event, event: Event) -> Added {
    // A run that ended does not start again under the same id.
    if event.seen < kept.seen || event.state == State::Run && kept.state != State::Run {
        return Added::Nothing;
    }
    if event.seen == kept.seen && event.state == kept.state {
        return Added::Nothing;
    }
    let same = event.state == kept.state;
    // Asking how it stands is not hearing of it once more.
    let times = if same {
        kept.times + u32::from(event.heard == Heard::Push)
    } else {
        1
    };
    let old = std::mem::replace(kept, event);
    (kept.times, kept.heard) = (times, old.heard);
    if same {
        kept.value = kept.value.or(old.value);
        kept.percent |= old.percent;
        if kept.text.is_empty() {
            kept.text = old.text;
        }
    }
    Added::Kept(kept.id.clone())
}

/// When the trouble `one` stands for began: failures in a row are one.
fn began(past: &[&&Event], one: &Event) -> u64 {
    past.iter()
        .filter(|other| other.who() == one.who() && other.at <= one.at)
        .filter(|other| !matches!(other.state, State::Run | State::Info))
        .take_while(|other| other.state.is_bad())
        .map(|other| other.at)
        .last()
        .unwrap_or(one.at)
}

fn joins(group: &[&Event], one: &Event) -> bool {
    let Some(last) = group.last() else {
        return false;
    };
    let alike = last.source == one.source && last.thing == one.thing && last.state == one.state;
    let again = one.member.is_none() && (one.state == State::Ok || last.text == one.text);
    alike && (again || one.member.is_some() && close(last.at, one.at))
}

fn number(value: f64) -> String {
    if value.abs() >= 10.0 || value.fract().abs() < 0.05 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

/// `build-2 95%`, as a list of several says it.
fn named(one: &Event) -> Option<String> {
    let member = one.member.as_ref()?;
    Some(match one.value.filter(|_| one.state.is_bad()) {
        Some(value) => format!(
            "{member} {}{}",
            number(value),
            if one.percent {
                "%"
            } else {
                ""
            }
        ),
        None => member.clone(),
    })
}

fn said(group: &[&Event]) -> String {
    let mut names: Vec<String> = group.iter().filter_map(|one| named(one)).collect();
    names.dedup();
    if let ([one], true) = (group, names.len() <= 1) {
        return match (names.pop(), one.text.is_empty()) {
            (Some(name), true) => name,
            (Some(name), false) if !one.text.contains(one.member.as_deref().unwrap_or("")) => {
                format!("{name} · {}", one.text)
            },
            _ => one.text.clone(),
        };
    }
    if names.is_empty() {
        return group
            .first()
            .map(|one| one.text.clone())
            .unwrap_or_default();
    }
    let more = names.len().saturating_sub(4);
    names.truncate(4);
    let list = names.join(" · ");
    if more == 0 {
        list
    } else {
        format!("{list} · and {more} more")
    }
}

fn line(group: &[&Event]) -> Value {
    let first = group[0];
    let folded = first.member.is_none() && group.len() > 1;
    let times = if folded {
        u32::try_from(group.len()).unwrap_or(u32::MAX)
    } else {
        group.iter().map(|one| one.times).max().unwrap_or(1)
    };
    json!({
        "id": first.id, "at": first.at, "source": first.source, "state": first.state,
        "title": first.title, "thing": first.thing, "text": said(group), "times": times,
        "url": first.url,
    })
}

fn problem(members: &[&Event], past: &[&&Event], since: u64) -> Value {
    let first = members[0];
    let mut told: Vec<Vec<&Event>> = Vec::new();
    for one in past {
        if let Some(group) = told.last_mut().filter(|group| joins(group, one)) {
            group.push(one);
        } else if told.len() < PAST {
            told.push(vec![one]);
        }
    }
    let named: Vec<Value> = members
        .iter()
        .filter(|one| one.member.is_some())
        .take(MEMBERS)
        .map(|one| json!({ "name": one.member, "value": one.value, "percent": one.percent, "since": one.at, "seen": one.seen }))
        .collect();
    let past: Vec<Value> = told
        .iter()
        .map(|group| json!({ "at": group[0].at, "state": group[0].state, "text": said(group) }))
        .collect();
    json!({
        "id": format!("{}/{}", first.source, first.thing),
        "source": first.source, "state": first.state, "title": first.title, "thing": first.thing,
        "text": said(members), "since": since, "url": first.url, "members": named, "past": past,
        "count": members.len(),
        "seen": members.iter().map(|one| one.seen).max(),
    })
}
