//! The applications installed here, kept in memory to be searched while the
//! user types, and in SQLite ([`store`]) to be there at once at the next
//! start, along with how often each is opened and for which words.

// keep-sorted start
mod store;
mod watch;
// keep-sorted end

pub(crate) use watch::Watch;
use {
    crate::{rank, system},
    serde_json::Value,
    std::{
        collections::{HashMap, HashSet},
        hash::{DefaultHasher, Hash as _, Hasher as _},
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    },
    store::Store,
};

/// Rows a search answers.
const FOUND: usize = 7;
/// Apps the resting bar offers.
const TOP: usize = 4;
/// Offered before anything was opened from here, as far as they are there.
const FIRST: [&str; 11] = [
    "Safari",
    "Mail",
    "Calendar",
    "Notes",
    "Firefox",
    "Google Chrome",
    "Microsoft Edge",
    "Files",
    "File Explorer",
    "Terminal",
    "Settings",
];
/// How long until an open counts half: two weeks.
const HALF: f64 = 14.0 * 86_400.0;
/// What opening an app for the same words before is worth: more than any
/// other match.
const PICKED: u32 = 1000;

/// An app as the system describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// What opens it: the app's or desktop entry's path, or its id on Windows.
    pub(crate) id: String,
    pub(crate) name: String,
    /// What else finds it: its name in English, what it is, keywords.
    pub(crate) words: Vec<String>,
    /// The program it runs, to tell whether it does.
    pub(crate) program: String,
    /// Where its icon comes from, for the system's own use.
    pub(crate) picture: String,
    /// When it last changed.
    pub(crate) changed: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct Application {
    pub(crate) found: Found,
    /// Its name and then its words, as typed text is compared with them.
    names: Vec<String>,
    /// `None` until made; empty when it has none.
    pub(crate) icon: Option<PathBuf>,
}

/// How much an app is opened from here: each time counts one, half after
/// [`HALF`], so what is opened now comes before what once was.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Uses {
    score: f64,
    last: i64,
}

impl Uses {
    fn at(self, now: i64) -> f64 {
        self.score * 0.5f64.powf((now - self.last).max(0) as f64 / HALF)
    }
}

pub(crate) struct Apps {
    pub(crate) all: Vec<Application>,
    uses: HashMap<String, Uses>,
    /// The app last opened for what was typed.
    picks: HashMap<String, String>,
    store: Store,
}

impl Default for Apps {
    fn default() -> Self {
        Self::with(Store::nowhere())
    }
}

impl Apps {
    /// The apps as the last run knew them.
    pub(crate) fn new() -> Self {
        Self::with(crate::state().map_or_else(Store::nowhere, |folder| Store::open(&folder)))
    }

    fn with(store: Store) -> Self {
        let kept = store.load();
        Self {
            all: kept.apps.into_iter().map(application).collect(),
            uses: kept.uses,
            picks: kept.picks,
            store,
        }
    }

    /// What the system describes, by id: what has not changed need not be
    /// read again.
    pub(crate) fn known(&self) -> HashMap<String, Found> {
        self.all
            .iter()
            .map(|app| (app.found.id.clone(), app.found.clone()))
            .collect()
    }

    /// Takes the apps found now, and keeps what differs.
    pub(crate) fn update(&mut self, found: Vec<Found>) {
        let mut before: HashMap<String, Application> = self
            .all
            .drain(..)
            .map(|app| (app.found.id.clone(), app))
            .collect();
        let mut changed = Vec::new();
        let mut seen = HashSet::new();
        for found in found {
            // Reached from two folders, by a link in one: still one app.
            if !seen.insert(found.id.clone()) {
                continue;
            }
            match before.remove(&found.id) {
                Some(app) if app.found == found => self.all.push(app),
                _ => {
                    changed.push(found.clone());
                    self.all.push(application(found));
                },
            }
        }
        let gone: Vec<String> = before.into_keys().collect();
        self.store.update(&changed, &gone);
    }

    /// Those that answer `typed`, best first.
    pub(crate) fn find(&self, typed: &str) -> Vec<&Application> {
        let typed = rank::fold(typed);
        if typed.is_empty() {
            return Vec::new();
        }
        let now = now();
        let picked = self.picks.get(&typed);
        let mut found: Vec<(u32, &Application)> = self
            .all
            .iter()
            .filter_map(|app| {
                let score = rank::best(&app.names, &typed)?;
                let again = picked.is_some_and(|picked| *picked == app.found.id);
                let habit = self.habit(app, now)
                    + if again {
                        PICKED
                    } else {
                        0
                    };
                Some((score + habit, app))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.names.cmp(&b.1.names)));
        found.into_iter().take(FOUND).map(|(_, app)| app).collect()
    }

    /// The resting bar's: the most opened of late, then the usual ones.
    pub(crate) fn top(&self) -> Vec<&Application> {
        let now = now();
        let mut used: Vec<(f64, &Application)> = self
            .all
            .iter()
            .filter_map(|app| Some((self.uses.get(&app.found.id)?.at(now), app)))
            .collect();
        used.sort_by(|a, b| b.0.total_cmp(&a.0));
        let usual = FIRST
            .iter()
            .filter_map(|name| self.all.iter().find(|app| app.found.name == *name));
        let mut seen = HashSet::new();
        used.into_iter()
            .map(|(_, app)| app)
            .chain(usual)
            .filter(|app| seen.insert(&app.found.id))
            .take(TOP)
            .collect()
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Application> {
        self.all.iter().find(|app| app.found.id == id)
    }

    /// The app `id` was opened from here, for the words `typed`.
    pub(crate) fn used(&mut self, id: &str, typed: &str) {
        let now = now();
        let uses = self.uses.entry(id.to_owned()).or_default();
        *uses = Uses {
            score: uses.at(now) + 1.0,
            last: now,
        };
        let typed = rank::fold(typed);
        self.store.used(id, *uses, &typed);
        if !typed.is_empty() {
            self.picks.insert(typed, id.to_owned());
        }
    }

    /// A nudge for what is opened often, never more than a better match.
    fn habit(&self, app: &Application, now: i64) -> u32 {
        self.uses.get(&app.found.id).map_or(0, |uses| {
            // At most 130, less than what tells a name's start from a word's.
            10 + (uses.at(now).min(40.0) * 3.0) as u32
        })
    }

    /// Makes a few of the icons still missing, those `shown` first: whether
    /// any was.
    pub(crate) fn icons(&mut self, shown: &HashSet<String>, most: usize) {
        let mut missing: Vec<&mut Application> = self
            .all
            .iter_mut()
            .filter(|app| app.icon.is_none())
            .collect();
        missing.sort_by_key(|app| !shown.contains(&app.found.id));
        for app in missing.into_iter().take(most) {
            app.icon = Some(make_icon(&app.found).unwrap_or_default());
        }
    }

    /// `apps` as rows for the views. Two of one name also say where they are.
    pub(crate) fn rows(apps: &[&Application], running: &HashSet<String>) -> Vec<Value> {
        let twins = |name: &str| apps.iter().filter(|app| app.found.name == name).count() > 1;
        apps.iter()
            .map(|app| {
                let found = &app.found;
                let folder = Path::new(&found.id).parent().filter(|_| twins(&found.name));
                serde_json::json!({
                    "id": found.id,
                    "title": found.name,
                    "detail": folder,
                    "icon": app.icon,
                    "running": running.contains(&found.id),
                })
            })
            .collect()
    }
}

fn application(found: Found) -> Application {
    let mut names = vec![rank::fold(&found.name)];
    for word in &found.words {
        let word = rank::fold(word);
        if !word.is_empty() && !names.contains(&word) {
            names.push(word);
        }
    }
    Application {
        icon: icon_file(&found).filter(|file| file.is_file()),
        names,
        found,
    }
}

/// Where the icon of `found` is kept: a new one when it changes.
fn icon_file(found: &Found) -> Option<PathBuf> {
    let mut hasher = DefaultHasher::new();
    (&found.id, &found.picture, found.changed).hash(&mut hasher);
    let name = format!("{:016x}.png", hasher.finish());
    Some(crate::cache()?.join("images/apps").join(name))
}

fn make_icon(found: &Found) -> Option<PathBuf> {
    let file = icon_file(found)?;
    let png = system::icon(found)?;
    let written = std::fs::create_dir_all(file.parent()?).and_then(|()| std::fs::write(&file, png));
    written
        .inspect_err(|error| tracing::warn!("cannot keep an icon: {error}"))
        .ok()?;
    Some(file)
}

/// Seconds since the epoch.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn found(name: &str, words: &[&str]) -> Found {
        Found {
            id: format!("/A/{name}.app"),
            name: name.to_owned(),
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            ..Found::default()
        }
    }

    fn apps(names: &[&str]) -> Apps {
        let mut apps = Apps::default();
        apps.update(names.iter().map(|name| found(name, &[])).collect());
        apps
    }

    fn names<'a>(found: &[&'a Application]) -> Vec<&'a str> {
        found.iter().map(|app| app.found.name.as_str()).collect()
    }

    #[test]
    fn habit_breaks_a_tie_but_not_a_better_match() {
        let mut apps = apps(&["Notion", "Notes", "Keynote"]);
        for name in ["Notion", "Keynote"] {
            for _ in 0..500 {
                apps.used(&format!("/A/{name}.app"), "");
            }
        }
        assert_eq!(names(&apps.find("not")), ["Notion", "Notes", "Keynote"]);
        assert_eq!(apps.top().len(), 3);
    }

    #[test]
    fn an_app_found_in_two_folders_is_one() {
        assert_eq!(apps(&["Notes", "Notes"]).all.len(), 1);
    }

    #[test]
    fn what_was_opened_for_the_same_words_comes_first() {
        let mut apps = apps(&["Calendar", "Calculator", "Local"]);
        assert_eq!(names(&apps.find("cal"))[0], "Calendar");
        apps.used("/A/Local.app", " Cal");
        assert_eq!(names(&apps.find("cal"))[0], "Local");
        // For these words alone.
        assert_eq!(names(&apps.find("calc"))[0], "Calculator");
    }

    #[test]
    fn what_was_opened_long_ago_counts_less() {
        let month = Uses {
            score: 8.0,
            last: 0,
        };
        assert!((month.at(HALF as i64 * 2) - 2.0).abs() < 1e-9);
        // A clock set back is no use from the future.
        assert!((month.at(-50) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn other_names_find_an_app_after_its_own() {
        let mut apps = Apps::default();
        apps.update(vec![
            found("Firefox", &["Web Browser", "Internet"]),
            found("Réglages Système", &["System Settings"]),
            found("Browser Tools", &[]),
        ]);
        assert_eq!(names(&apps.find("brows")), ["Browser Tools", "Firefox"]);
        assert_eq!(names(&apps.find("reglages")), ["Réglages Système"]);
        assert_eq!(names(&apps.find("system set")), ["Réglages Système"]);
    }

    #[test]
    fn an_app_gone_is_found_no_more() {
        let mut apps = apps(&["Notes", "Mail"]);
        apps.used("/A/Mail.app", "mail");
        apps.update(vec![found("Notes", &[])]);
        assert!(apps.find("mail").is_empty());
        assert_eq!(names(&apps.top()), ["Notes"]);
    }

    #[test]
    fn two_apps_of_one_name_say_where_they_are() {
        let mut twin = found("Notes", &[]);
        twin.id = "/B/Notes.app".to_owned();
        let mut apps = apps(&["Mail"]);
        apps.update(vec![found("Notes", &[]), twin, found("Mail", &[])]);
        let rows = Apps::rows(&apps.find("notes"), &HashSet::new());
        assert_eq!([&rows[0]["detail"], &rows[1]["detail"]], ["/A", "/B"]);
        assert!(Apps::rows(&apps.find("mail"), &HashSet::new())[0]["detail"].is_null());
    }

    #[test]
    fn nothing_typed_finds_nothing() {
        assert!(apps(&["Notes"]).find("  ").is_empty());
    }

    /// `cargo test --release -p mooncast -- --ignored --nocapture`
    #[test]
    #[ignore = "a benchmark"]
    fn a_thousand_apps() {
        let folder = tempfile::tempdir().unwrap();
        let all: Vec<Found> = (0..1000)
            .map(|at| {
                let name = format!("Application {at} Studio");
                found(&name, &["Développement", "Editor for code", "IDE"])
            })
            .collect();
        let mut apps = Apps::with(Store::open(folder.path()));
        apps.update(all);
        for at in 0..200 {
            apps.used(&format!("/A/Application {at} Studio.app"), "app");
        }
        drop(apps);

        let began = std::time::Instant::now();
        let apps = Apps::with(Store::open(folder.path()));
        println!("read from SQLite: {:?}", began.elapsed());
        assert_eq!(apps.all.len(), 1000);

        let mut slowest = std::time::Duration::ZERO;
        for typed in ["a", "app", "stu", "9", "apst", "edit code", "zzz"].repeat(50) {
            let began = std::time::Instant::now();
            std::hint::black_box(apps.find(typed));
            slowest = slowest.max(began.elapsed());
        }
        println!("slowest search: {slowest:?}");
    }
}
