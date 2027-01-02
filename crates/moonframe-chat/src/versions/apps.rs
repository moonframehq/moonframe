//! Mac apps made of saved UIs, where this app came with a player for them
//! (`app.chat.mac_apps`, unset without one). Only the shell may ask:
//! - `{ app_title = text, version }` says what is wrong with them, as
//!   `problem` and `version_problem`;
//! - `{ app_review = id, updated }` is answered with what it was last exported
//!   with (`title`, `version`, `icon?`, `color?`, `build`, `published?`) and
//!   what the window had saved, as `parts` (`{ name, text, more? }`), with
//!   `parts_more`, how many others there are, when that is too many to list;
//! - `{ app_preview = id, updated, title, version, icon, color?, picture,
//!   values }` takes that revision, checks it and opens it, in a store of its
//!   own. `picture` is the PNG `app:launcher` drew, `values` `"built-in"` or
//!   `"saved"`;
//! - `{ app_export = id, approval, to, as_new? }` saves what that preview
//!   showed as a disk image at `to`, picked by the user. `as_new` makes a saved
//!   UI of its own for it, whose updates are apart;
//! - `{ app_cancel = id }` stops what is done for it, and closes its preview;
//! - `{ app_settle = id, retire? }` looks again for an export nobody saw the
//!   end of, or lets it go. Neither touches the file there.
//!
//! `app.chat.mac_apps[id]`, for those something is known of: `{ phase?
//! ("trying" "problems" "ready" "exporting" "done"), step?, approval?, open?,
//! exercised?, left_out?, problems?, error?, path?, build?, unsure? }`.

mod ledger;
mod make;
mod record;

pub(crate) use ledger::settled;
pub(super) use record::Exported;
use {
    super::{Versions, one, saved::Saved},
    crate::{Shared, copies, lock},
    make::{Draft, Maker, Options, Packager, Problem, Stop, Trial},
    moonframe_export::{Cancel, Digest, Grant},
    moonframe_player_kit::Identity,
    moonframe_providers::Handle,
    record::{Look, Reservation},
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeMap, HashSet},
        path::{Path, PathBuf},
        sync::{Arc, Condvar},
        thread,
    },
};

/// The actions done here.
pub(super) const ACTIONS: &[&str] = &[
    // keep-sorted start
    "app_cancel",
    "app_export",
    "app_preview",
    "app_review",
    "app_settle",
    "app_title",
    // keep-sorted end
];

/// The most problems, or parts seen to be kept, that are listed.
const MAX_LISTED: usize = 50;
/// The most parts of a window's values to review, and characters of each.
const MAX_PARTS: usize = 200;
const MAX_PART: usize = 4000;

const EXTENSION: &str = "dmg";

#[derive(Default)]
pub(crate) struct Apps {
    maker: Option<Arc<dyn Maker>>,
    /// What is done now, by the saved UI whose sheet asked.
    live: BTreeMap<String, Live>,
    /// The saved UIs whose image is being put in place.
    publishing: HashSet<String>,
    /// Told as one of `publishing` is over.
    settled: Arc<Condvar>,
    /// What the run before left was looked at.
    recovered: bool,
}

/// What is done for one saved UI.
pub(crate) struct Live {
    /// Tells it from one started later for the same UI.
    run: Identity,
    cancel: Cancel,
    phase: Phase,
    /// The saved UI whose record the export is in: another for a new app.
    record: Option<String>,
    error: Option<String>,
    /// The preview ended, and why if by itself. It may before it is shown.
    ended: Option<Option<String>>,
}

enum Phase {
    Trying(&'static str),
    Refused(Vec<Problem>),
    Ready(Approved),
    Exporting(Exporting),
    Done { path: PathBuf, build: u64 },
    Failed,
}

/// What a preview showed: the only thing an export is made of.
struct Approved {
    draft: Arc<Draft>,
    digest: Digest,
    /// Unset once its window was closed.
    trial: Option<Box<dyn Trial>>,
    exercised: Vec<String>,
}

/// An export under way, and what to go back to if it is cancelled.
struct Exporting {
    step: &'static str,
    draft: Arc<Draft>,
    digest: Digest,
    exercised: Vec<String>,
}

impl Live {
    fn new(phase: Phase) -> Self {
        Self {
            run: Identity::random(),
            cancel: Cancel::default(),
            phase,
            record: None,
            error: None,
            ended: None,
        }
    }

    /// Takes the preview away once it ended. One the user closed stays
    /// approved; one that ended by itself is nothing to approve.
    fn close(&mut self) -> Option<Box<dyn Trial>> {
        let Phase::Ready(ready) = &mut self.phase else {
            return None;
        };
        let why = self.ended.take()?;
        let trial = ready.trial.take();
        if let Some(why) = why {
            self.phase = Phase::Failed;
            self.error = Some(format!("The preview stopped: {why}"));
        }
        trial
    }

    fn shared(&self) -> Map<String, Value> {
        let mut shared = Map::new();
        let mut set = |key: &str, value: Value| shared.insert(key.to_owned(), value);
        let few = |parts: &[String]| json!(parts.iter().take(MAX_LISTED).collect::<Vec<_>>());
        let phase = match &self.phase {
            Phase::Trying(step) => {
                set("step", json!(step));
                "trying"
            },
            Phase::Refused(problems) => {
                let listed: Vec<&Problem> = problems.iter().take(MAX_LISTED).collect();
                set("problems", json!(listed));
                "problems"
            },
            Phase::Ready(approved) => {
                set("approval", json!(self.run.to_string()));
                set("open", json!(approved.trial.is_some()));
                set("exercised", few(&approved.exercised));
                set("left_out", few(&approved.draft.left_out));
                "ready"
            },
            Phase::Exporting(exporting) => {
                set("step", json!(exporting.step));
                set("stopping", json!(self.cancel.is_cancelled()));
                "exporting"
            },
            Phase::Done { path, build } => {
                set("path", json!(path));
                set("build", json!(build));
                "done"
            },
            Phase::Failed => "failed",
        };
        set("phase", json!(phase));
        if let Some(error) = &self.error {
            set("error", json!(error));
        }
        shared
    }
}

/// `app.chat.mac_apps`: nothing where no app can be made.
pub(crate) fn shared(versions: &Versions) -> Value {
    if versions.apps.maker.is_none() {
        return Value::Null;
    }
    let mut all = Map::new();
    for (id, live) in &versions.apps.live {
        all.insert(id.clone(), Value::Object(live.shared()));
    }
    for saved in &versions.saved {
        if let Some(verified) = ledger::unsure(versions, saved) {
            let of = &verified.reservation;
            let one = all.entry(saved.id.clone()).or_insert_with(|| json!({}));
            one["unsure"] = json!({ "path": of.destination, "build": of.build });
        }
    }
    Value::Object(all)
}

/// Looks for the player, and at what the run before left, once.
pub(super) fn watch(shared: &Shared, host: &Handle) {
    let mut state = lock(shared);
    if state.versions.places.is_none()
        || std::mem::replace(&mut state.versions.apps.recovered, true)
    {
        return;
    }
    drop(state);
    let (again, host) = (Arc::clone(shared), host.clone());
    let spawned = spawn(move || {
        let maker = Packager::find().map(|maker| Arc::new(maker) as Arc<dyn Maker>);
        {
            let mut state = lock(&again);
            state.versions.apps.maker = maker;
            state.dirty = true;
        }
        host.wake();
        ledger::recover(&again);
        host.wake();
    });
    if let Err(error) = spawned {
        tracing::warn!("chat: no Mac apps: {error}");
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    thread::Builder::new()
        .name("chat-mac-app".to_owned())
        .spawn(work)
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Stops everything, for the provider going away: what it returns closes the
/// previews as it is dropped, which takes a moment.
pub(crate) fn stop(versions: &mut Versions) -> Vec<Live> {
    let live = std::mem::take(&mut versions.apps.live);
    for one in live.values() {
        one.cancel.cancel();
    }
    live.into_values().collect()
}

/// The saved UI `id` is gone.
pub(super) fn forget(shared: &Shared, id: &str) {
    let live = lock(shared).versions.apps.live.remove(id);
    if let Some(live) = live {
        live.cancel.cancel();
    }
}

type Work = Box<dyn FnOnce(&Shared) -> Result<Value, String> + Send>;

/// What `action` does on a thread of its own. What it takes from what there is
/// now is taken here, in the order it was asked.
pub(super) fn work(
    shared: &Shared,
    host: &Handle,
    (from, owner): (&str, &str),
    action: &str,
    message: &Value,
) -> Result<Work, String> {
    if owner != "shell" {
        return Err("only the shell makes apps".to_owned());
    }
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    let named = text(action).unwrap_or_default().to_owned();
    if action == "app_title" {
        let (title, version) = (named, text("version").unwrap_or_default().to_owned());
        return Ok(Box::new(move |_| {
            Ok(json!({
                "title": title, "version": version,
                "problem": moonframe_export::check_title(&title).err(),
                "version_problem": check_version(&version).err(),
            }))
        }));
    }
    let maker = lock(shared).versions.apps.maker.clone();
    let maker = maker.ok_or("this app cannot make Mac apps")?;
    let revision = || text("updated")?.parse::<u64>().ok();
    let changed = "This UI changed. Reopen Saved UIs and try again.";
    let host = host.clone();
    match action {
        "app_review" => {
            let revision = revision();
            Ok(Box::new(move |shared| review(shared, &named, revision)))
        },
        "app_preview" => {
            let look = Look {
                title: text("title").unwrap_or_default().trim().to_owned(),
                version: text("version").unwrap_or_default().trim().to_owned(),
                icon: text("icon").map(str::to_owned),
                color: text("color").map(str::to_owned),
            };
            moonframe_export::check_title(&look.title)?;
            check_version(&look.version)?;
            let options = Options {
                revision: revision().ok_or(changed)?,
                look,
                icon: text("picture").map(PathBuf::from).ok_or("choose an icon")?,
                saved_values: match text("values") {
                    Some("built-in") => false,
                    Some("saved") => true,
                    _ => return Err("`values` is \"built-in\" or \"saved\"".to_owned()),
                },
            };
            one(shared, &named)?;
            let (job, before) = Job::start(shared, &host, maker, &named, |live| match live {
                Some(live) if matches!(live.phase, Phase::Exporting(_)) => {
                    Err("This app is being exported.".to_owned())
                },
                _ => Ok(Phase::Trying("Copying this version of the UI")),
            })?;
            Ok(Box::new(move |_| {
                // The preview before it closes first.
                if let Some(before) = before {
                    before.cancel.cancel();
                    drop(before);
                }
                job.preview(options);
                Ok(json!({}))
            }))
        },
        "app_export" => {
            let to = text("to").ok_or("pick where to save it")?;
            let (to, replace) = copies::picked_as(from, to.into(), EXTENSION)?;
            let approval = text("approval").unwrap_or_default().to_owned();
            let fork = message.get("as_new") == Some(&Value::Bool(true));
            let mut approved = None;
            let (job, before) = Job::start(shared, &host, maker, &named, |live| {
                let again = "This changed since its preview. Preview it again.";
                let live = live.ok_or(again)?;
                let Phase::Ready(ready) = &live.phase else {
                    return Err(again.to_owned());
                };
                if live.run.to_string() != approval {
                    return Err(again.to_owned());
                }
                let exporting = || Exporting {
                    step: "Reserving the next build",
                    draft: Arc::clone(&ready.draft),
                    digest: ready.digest,
                    exercised: ready.exercised.clone(),
                };
                approved = Some(exporting());
                Ok(Phase::Exporting(exporting()))
            })?;
            let approved = approved.ok_or("nothing was previewed")?;
            Ok(Box::new(move |_| {
                // What is tried in a preview is not in the app.
                drop(before);
                job.export(&approved, &to, replace, fork);
                Ok(json!({}))
            }))
        },
        "app_cancel" => {
            let mut state = lock(shared);
            let live = &mut state.versions.apps.live;
            let exporting = live
                .get(&named)
                .is_some_and(|live| matches!(live.phase, Phase::Exporting(_)));
            let gone = if exporting {
                None
            } else {
                live.remove(&named)
            };
            // One that exports says itself when it has stopped.
            let stopped = live.get(&named).or(gone.as_ref());
            let cancel = stopped.map(|live| live.cancel.clone());
            state.dirty = true;
            Ok(Box::new(move |_| {
                if let Some(cancel) = cancel {
                    cancel.cancel();
                }
                drop(gone);
                Ok(json!({}))
            }))
        },
        _ => {
            let retire = message.get("retire") == Some(&Value::Bool(true));
            Ok(Box::new(move |shared| {
                let verified = {
                    let versions = &lock(shared).versions;
                    ledger::unsure(versions, versions.saved(&named)?)
                };
                let verified = verified.ok_or("that export is over already")?;
                // Done is done, also when the user would let it go.
                let found = ledger::settle(shared, &named, &verified)?;
                if found != ledger::Found::Image && retire {
                    ledger::retire(shared, &named, verified.reservation.export)?;
                }
                let found = match found {
                    ledger::Found::Image => "image",
                    ledger::Found::Other => "other",
                    ledger::Found::Unknown => "unknown",
                };
                Ok(json!({ "found": found }))
            }))
        },
    }
}

/// `CFBundleShortVersionString`: one to three numbers.
fn check_version(version: &str) -> Result<(), String> {
    let parts: Vec<&str> = version.trim().split('.').collect();
    let number = |part: &&str| {
        (1..=6).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
    };
    (parts.len() <= 3 && parts.iter().all(number))
        .then_some(())
        .ok_or_else(|| "A version is one to three numbers, such as 1.0 or 1.2.3.".to_owned())
}

/// What the sheet starts from, and what the saved values hold.
fn review(shared: &Shared, id: &str, revision: Option<u64>) -> Result<Value, String> {
    let (saved, _) = one(shared, id)?;
    if Some(saved.updated) != revision {
        return Err("This UI changed. Reopen Saved UIs and try again.".to_owned());
    }
    let (parts, more) = parts(&saved);
    let mut answer = json!({
        "title": saved.name, "version": "1.0", "build": 1, "parts": parts,
        "parts_more": (more > 0).then_some(more),
    });
    if let Some(app) = &saved.app {
        answer["title"] = json!(app.look.title);
        answer["version"] = json!(app.look.version);
        answer["icon"] = json!(app.look.icon);
        answer["color"] = json!(app.look.color);
        answer["build"] = json!(app.next_build());
        answer["published"] = json!(app.published.as_ref().map(|published| {
            let of = &published.verified.reservation;
            json!({
                "path": of.destination, "build": of.build, "version": published.version,
                "ago": super::ago(published.at),
            })
        }));
    }
    Ok(answer)
}

/// Each part of the window with its values, as they would be sent, and how
/// many more would be that are not listed.
fn parts(saved: &Saved) -> (Vec<Value>, usize) {
    let Some(parts) = saved.state.as_ref().and_then(Value::as_object) else {
        return (Vec::new(), 0);
    };
    let listed = parts
        .iter()
        .take(MAX_PARTS)
        .map(|(key, value)| {
            let text = serde_json::to_string_pretty(value).unwrap_or_default();
            let mut shown: String = text.chars().take(MAX_PART).collect();
            let more = text.chars().count() - shown.chars().count();
            if more > 0 {
                shown.push('…');
            }
            let name = key.strip_prefix("#shown").unwrap_or(key);
            let name = name.trim_start_matches('/');
            json!({
                "name": if name.is_empty() { "The window" } else { name },
                "text": shown, "more": (more > 0).then_some(more),
            })
        })
        .collect();
    (listed, parts.len().saturating_sub(MAX_PARTS))
}

/// One preview or export of a saved UI, on a thread.
struct Job {
    shared: Shared,
    host: Handle,
    maker: Arc<dyn Maker>,
    id: String,
    run: Identity,
    cancel: Cancel,
}

impl Job {
    /// Puts a new one in place of what was done for `id`, which is returned.
    fn start(
        shared: &Shared,
        host: &Handle,
        maker: Arc<dyn Maker>,
        id: &str,
        phase: impl FnOnce(Option<&Live>) -> Result<Phase, String>,
    ) -> Result<(Self, Option<Live>), String> {
        let mut state = lock(shared);
        let live = &mut state.versions.apps.live;
        let now = Live::new(phase(live.get(id))?);
        let job = Self {
            shared: Arc::clone(shared),
            host: host.clone(),
            maker,
            id: id.to_owned(),
            run: now.run,
            cancel: now.cancel.clone(),
        };
        let before = live.insert(id.to_owned(), now);
        state.dirty = true;
        Ok((job, before))
    }

    /// Changes what the sheet shows, unless another took this one's place. What `then` returns is dropped with nothing locked.
    fn show<T>(&self, then: impl FnOnce(&mut Live) -> T) -> Option<T> {
        let done = {
            let mut state = lock(&self.shared);
            let live = state.versions.apps.live.get_mut(&self.id);
            let done = then(live.filter(|live| live.run == self.run)?);
            state.dirty = true;
            done
        };
        self.host.wake();
        Some(done)
    }

    fn step(&self, step: &'static str) {
        self.show(|live| match &mut live.phase {
            Phase::Trying(now) => *now = step,
            Phase::Exporting(exporting) => exporting.step = step,
            _ => {},
        });
    }

    fn preview(&self, options: Options) {
        let tried = Draft::take(&self.shared, &*self.maker, &self.id, options).and_then(|draft| {
            self.step("Checking that what people change is kept");
            let trial = self.maker.try_out(&draft, &self.cancel, self.ended())?;
            Ok((draft, trial))
        });
        match tried {
            Ok((draft, trial)) => {
                let ready = Phase::Ready(Approved {
                    digest: trial.digest(),
                    exercised: trial.exercised(),
                    draft: Arc::new(draft),
                    trial: Some(trial),
                });
                // Not shown, it is dropped here, which closes the preview.
                let mut ready = Some(ready);
                let ended = self.show(|live| {
                    live.phase = ready.take()?;
                    live.close()
                });
                drop((ready, ended));
            },
            Err(stop) => self.stopped(stop),
        }
    }

    /// What a preview does as its window closes: what it showed stays approved.
    fn ended(&self) -> make::Ended {
        let (shared, host) = (Arc::clone(&self.shared), self.host.clone());
        let (id, run) = (self.id.clone(), self.run);
        Box::new(move |error| {
            let trial = {
                let mut state = lock(&shared);
                let live = state.versions.apps.live.get_mut(&id);
                let Some(live) = live.filter(|live| live.run == run) else {
                    return;
                };
                live.ended = Some(error);
                let trial = live.close();
                state.dirty = true;
                trial
            };
            host.wake();
            // Its thread may be this one, which cannot wait for itself.
            if let Err(error) = spawn(move || drop(trial)) {
                tracing::warn!("chat: a preview is not cleaned up: {error}");
            }
        })
    }

    fn stopped(&self, stop: Stop) {
        self.show(|live| {
            live.phase = match stop {
                Stop::Problems(problems) => Phase::Refused(problems),
                Stop::Cancelled => Phase::Failed,
                Stop::Changed => {
                    live.error = Some(CHANGED.to_owned());
                    Phase::Failed
                },
                Stop::Failed(error) => {
                    live.error = Some(error);
                    Phase::Failed
                },
            };
        });
    }

    fn export(&self, approved: &Exporting, to: &Path, replace: bool, fork: bool) {
        match self.publish(approved, to, replace, fork) {
            Ok(build) => {
                self.show(|live| {
                    live.phase = Phase::Done {
                        path: to.to_owned(),
                        build,
                    };
                });
            },
            Err(Stop::Problems(problems)) => self.stopped(Stop::Problems(problems)),
            // What was previewed can still be saved, somewhere else or again.
            Err(stop) => {
                self.show(|live| {
                    live.error = match stop {
                        Stop::Failed(error) => Some(error),
                        Stop::Changed => Some(CHANGED.to_owned()),
                        _ => None,
                    };
                    live.cancel = Cancel::default();
                    live.record = None;
                    live.phase = Phase::Ready(Approved {
                        draft: Arc::clone(&approved.draft),
                        digest: approved.digest,
                        trial: None,
                        exercised: approved.exercised.clone(),
                    });
                });
            },
        }
    }

    fn publish(
        &self,
        approved: &Exporting,
        to: &Path,
        replace: bool,
        fork: bool,
    ) -> Result<u64, Stop> {
        // What the user agreed to replace is what is there now.
        let grant = match moonframe_export::digest(to)? {
            None => Grant::New,
            Some(there) if replace => Grant::Replace(there),
            Some(_) => {
                return Err(Stop::Failed(format!(
                    "{}: already exists; pick that file directly to replace it",
                    to.display()
                )));
            },
        };
        let options = &approved.draft.options;
        let reserved = ledger::reserve(&self.shared, ledger::Order {
            id: &self.id,
            revision: options.revision,
            destination: to,
            player: &self.maker.player(),
            look: options.look.clone(),
            fork,
        })?;
        self.show(|live| live.record = Some(reserved.id.clone()));
        let result = self.place(approved, &reserved, &grant);
        ledger::clean(&reserved.reservation);
        if result.is_err() {
            self.let_go(&reserved);
        }
        result.map(|()| reserved.reservation.build)
    }

    /// Builds the image of what is `reserved` and puts it in place.
    fn place(
        &self,
        approved: &Exporting,
        reserved: &ledger::Reserved,
        grant: &Grant,
    ) -> Result<(), Stop> {
        let Reservation {
            export,
            build,
            destination,
            ..
        } = &reserved.reservation;
        let out = reserved.reservation.staging();
        let out = out.ok_or_else(|| "pick a file in a folder".to_owned())?;
        crate::copy::private_folder()
            .create(&out)
            .map_err(|error| format!("{}: {error}", out.display()))?;
        self.step("Making the disk image");
        let app = (reserved.identity, *build);
        let image =
            (self.maker).image(&approved.draft, app, approved.digest, &out, &self.cancel)?;
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        self.step("Saving it");
        let (verified, _waiting) =
            ledger::verify(&self.shared, &reserved.id, *export, image.digest())?;
        match image.publish(destination, grant) {
            Ok(()) => {
                if let Err(error) = ledger::published(&self.shared, &reserved.id, *export) {
                    // It is there: the next start sees that, and notes it.
                    tracing::warn!("chat: an export is not noted as done: {error}");
                }
                Ok(())
            },
            Err(stop) => match ledger::settle(&self.shared, &reserved.id, &verified)? {
                // It said no after it did it.
                ledger::Found::Image => Ok(()),
                ledger::Found::Other | ledger::Found::Unknown => Err(stop),
            },
        }
    }

    /// Ends the reservation of an export that came to nothing, unless its
    /// image may be in place.
    fn let_go(&self, reserved: &ledger::Reserved) {
        let export = reserved.reservation.export;
        let verified = {
            let versions = &lock(&self.shared).versions;
            let saved = versions.saved(&reserved.id).ok();
            saved.and_then(|saved| match saved.app.as_ref()?.pending()? {
                record::Pending::Verified(verified) => Some(verified.clone()),
                record::Pending::Reserved(_) => None,
            })
        };
        let settled =
            verified.map(|verified| ledger::settle(&self.shared, &reserved.id, &verified));
        if settled.is_some_and(|found| !matches!(found, Ok(ledger::Found::Other))) {
            return;
        }
        if let Err(error) = ledger::retire(&self.shared, &reserved.id, export) {
            tracing::info!("chat: an export is not let go: {error}");
        }
    }
}

const CHANGED: &str =
    "The file there changed since you picked it, and was left as it is. Save the app again.";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
