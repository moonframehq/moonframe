// keep-sorted start
#[path = "calendar_layout.rs"]
mod layout;
#[path = "provider_calendar_state.rs"]
mod state;
// keep-sorted end
use {
    super::{Action, Data, Mail},
    anyhow::{Context, Result, bail, ensure},
    chrono::{Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, Utc},
    layout::{Layout, Mode, TimedSpan},
    moonframe::{Handle, Native},
    moonmail_calendar::{
        CalDav, Calendar, CalendarApi, Event, Folder, FolderFingerprint, Google, Graph, Invitation,
        Window,
    },
    moonmail_network::{
        Account, Auth, CredentialStore, ExposeSecret, Keychain, Provider, SecretString, Service,
        WriteAccess, calendar_key,
    },
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, HashMap, HashSet},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, mpsc},
        time::{Duration, Instant},
    },
};

#[derive(Serialize)]
pub(super) struct View {
    account: String,
    calendars: Vec<Calendar>,
    selected: Option<Calendar>,
    invitation_id: String,
    revision: String,
    #[serde(flatten)]
    layout: Layout,
    folder: Option<PathBuf>,
    events: Vec<Event>,
}

#[derive(Clone)]
struct CachedEvent {
    event: Event,
    utc_start: NaiveDateTime,
    utc_end: NaiveDateTime,
    local_start: NaiveDateTime,
    local_end: NaiveDateTime,
    all_day: bool,
}

impl CachedEvent {
    fn from_event(event: Event) -> Option<Self> {
        let (utc_start, utc_end) = event.span_in(&Utc)?;
        let (local_start, local_end) = event.span_in(&Local)?;
        let all_day = event.start.len() == 10;
        Some(Self {
            event,
            utc_start,
            utc_end,
            local_start,
            local_end,
            all_day,
        })
    }

    fn intersects(&self, range: &Window) -> bool {
        self.utc_start.date() < range.end
            && (self.utc_end.date() > range.start
                || (self.utc_end.date() == range.start
                    && (self.utc_end.time() != NaiveTime::MIN || self.utc_start == self.utc_end)))
    }
}

fn cache_events(events: Vec<Event>) -> Vec<CachedEvent> {
    let mut cached: Vec<_> = events
        .into_iter()
        .filter_map(CachedEvent::from_event)
        .collect();
    cached.sort_by(|a, b| {
        a.event
            .start
            .cmp(&b.event.start)
            .then(a.event.title.cmp(&b.event.title))
    });
    cached
}

fn display_range(anchor: NaiveDate, mode: Mode) -> Result<Window> {
    let window = layout::window(anchor, mode)?;
    // Calendar backends take UTC dates, while the display window is local.
    Ok(Window {
        start: window.start - Days::new(1),
        end: window.end + Days::new(1),
    })
}

/// Remote fetch window: cover adjacent months for Day/Week/Month so navigation
/// and mode changes stay in memory, and the full year for Year view.
fn remote_fetch_range(anchor: NaiveDate, mode: Mode) -> Result<Window> {
    let required = display_range(anchor, mode)?;
    if mode == Mode::Year {
        return Ok(required);
    }
    let first = anchor.with_day(1).context("Invalid calendar month")?;
    let start = (first - Months::new(1)) - Days::new(7);
    let end = (first + Months::new(2)) + Days::new(7);
    Ok(Window {
        start: start.min(required.start),
        end: end.max(required.end),
    })
}

fn build_view(
    account: &str,
    calendars: Vec<Calendar>,
    selected: Option<Calendar>,
    folder: Option<PathBuf>,
    anchor: NaiveDate,
    mode: Mode,
    cached: &[CachedEvent],
) -> Result<View> {
    let range = display_range(anchor, mode)?;
    let matching: Vec<&CachedEvent> = cached.iter().filter(|e| e.intersects(&range)).collect();
    ensure!(
        matching.len() <= 10000,
        "Period exceeds the 10,000-event display limit"
    );
    let layout = Layout::from_spans(
        anchor,
        mode,
        matching.iter().map(|e| TimedSpan {
            start: e.local_start,
            end: e.local_end,
            all_day: e.all_day,
            title: &e.event.title,
        }),
    )?;
    let events = if mode == Mode::Year {
        Vec::new()
    } else {
        matching.into_iter().map(|e| e.event.clone()).collect()
    };
    Ok(View {
        account: account.into(),
        calendars,
        selected,
        invitation_id: uuid::Uuid::new_v4().to_string(),
        revision: uuid::Uuid::new_v4().to_string(),
        layout,
        folder,
        events,
    })
}

enum Operation {
    Load,
    Connect(String),
    /// Changes carry the account's permission to change its server.
    Invite(WriteAccess, Invitation),
    Accept(WriteAccess, Event),
}

struct RemoteCacheUpdate {
    account: String,
    calendars: Vec<Calendar>,
    calendar_id: Option<String>,
    range: Window,
    events: Vec<CachedEvent>,
}

fn load_remote(
    api: &impl CalendarApi,
    account: &str,
    id: &str,
    anchor: NaiveDate,
    mode: Mode,
    op: Operation,
    known: Option<(Vec<Calendar>, Calendar)>,
) -> Result<(View, RemoteCacheUpdate)> {
    let fetch_range = match op {
        Operation::Load | Operation::Connect(_) => remote_fetch_range(anchor, mode)?,
        Operation::Invite(..) | Operation::Accept(..) => display_range(anchor, mode)?,
    };
    let (calendars, selected) = if let Some((calendars, selected)) = known {
        (calendars, Some(selected))
    } else {
        let calendars = api.calendars()?;
        ensure!(calendars.len() <= 256, "More than 256 calendars");
        let selected = if id.is_empty() {
            calendars.first()
        } else {
            Some(
                calendars
                    .iter()
                    .find(|c| c.id == id)
                    .context("Calendar is no longer available")?,
            )
        }
        .cloned();
        (calendars, selected)
    };
    let mut cached = Vec::new();
    if let Some(c) = &selected {
        let changed = matches!(op, Operation::Invite(..) | Operation::Accept(..));
        match op {
            Operation::Load | Operation::Connect(_) => {},
            Operation::Invite(access, i) => api.invite(&access, c, &i)?,
            Operation::Accept(access, e) => api.accept(&access, c, &e)?,
        }
        let fetched = api.events(c, &fetch_range).with_context(|| {
            if changed {
                "Calendar updated. Refresh to reload events."
            } else {
                "Could not load calendar events"
            }
        })?;
        ensure!(
            fetched.len() <= 10000,
            "Period exceeds the 10,000-event display limit"
        );
        cached = cache_events(fetched);
    }
    let view = build_view(
        account,
        calendars.clone(),
        selected.clone(),
        None,
        anchor,
        mode,
        &cached,
    )?;
    let update = RemoteCacheUpdate {
        account: account.into(),
        calendars,
        calendar_id: selected.map(|c| c.id),
        range: fetch_range,
        events: cached,
    };
    Ok((view, update))
}

#[derive(Default)]
struct CachedRange {
    updated: Option<chrono::DateTime<Local>>,
    covered: Vec<Window>,
    events: Vec<CachedEvent>,
}

impl CachedRange {
    fn covers(&self, range: &Window) -> bool {
        self.covered
            .iter()
            .any(|w| w.start <= range.start && w.end >= range.end)
    }

    fn merge(&mut self, fetched_range: Window, fetched: Vec<CachedEvent>) {
        self.updated = Some(Local::now());
        let replaced: HashSet<_> = fetched
            .iter()
            .map(|e| (&e.event.id, &e.event.recurrence_id))
            .collect();
        self.events.retain(|e| {
            !e.intersects(&fetched_range)
                && !replaced.contains(&(&e.event.id, &e.event.recurrence_id))
        });
        self.events.extend(fetched);
        self.events.sort_by(|a, b| {
            a.event
                .start
                .cmp(&b.event.start)
                .then(a.event.title.cmp(&b.event.title))
                .then(a.event.id.cmp(&b.event.id))
        });
        self.events.dedup_by(|a, b| {
            a.event.id == b.event.id
                && a.event.recurrence_id == b.event.recurrence_id
                && a.event.start == b.event.start
                && a.event.end == b.event.end
        });
        self.covered.push(fetched_range);
        self.covered.sort_by_key(|w| (w.start, w.end));
        let mut merged: Vec<Window> = Vec::with_capacity(self.covered.len());
        for w in self.covered.drain(..) {
            if let Some(last) = merged.last_mut()
                && w.start <= last.end
            {
                if w.end > last.end {
                    last.end = w.end;
                }
            } else {
                merged.push(w);
            }
        }
        self.covered = merged;
    }
}

#[derive(Default)]
struct AccountCache {
    calendars: Vec<Calendar>,
    events: HashMap<String, CachedRange>,
}

struct RemoteJob {
    account: String,
    writing: bool,
    receiver: mpsc::Receiver<RemoteJobResult>,
}

struct RemoteJobResult {
    generation: u64,
    result: Result<(View, RemoteCacheUpdate)>,
}

const REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const CALENDAR_LIST: &str = "calendar-list.json";
const REMOTE_PREF: &str = "calendar-source.json";

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct RemoteSelection {
    account: String,
    calendar: String,
}

#[derive(Default)]
pub(super) struct RemoteSource {
    accounts: HashMap<String, AccountCache>,
    catalog: BTreeMap<String, Vec<Calendar>>,
    saved: Option<RemoteSelection>,
    checked: Option<Instant>,
    last_error: Option<String>,
    #[cfg(test)]
    fixture: Option<url::Url>,
    job: Option<RemoteJob>,
    generation: u64,
}

impl RemoteSource {
    pub(super) fn writing(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.writing)
    }

    pub(super) fn status(&self, view: Option<&View>) -> Option<String> {
        if self.job.is_some() {
            return Some("Syncing calendar…".into());
        }
        let view = view?;
        let calendar = view.selected.as_ref()?;
        let updated = self.cached_events(&view.account, &calendar.id)?.updated?;
        Some(format!("Last synced {}", updated.format("%H:%M")))
    }

    pub(super) fn evict(&mut self, account: &str) {
        self.accounts.remove(account);
        if self.job.as_ref().is_some_and(|job| job.account == account) {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    // Store collection names and IDs so the source picker can switch accounts
    // after a restart. Events and credentials are never written to this file.
    fn update_catalog(
        &mut self,
        root: &Path,
        account: &str,
        calendars: Option<&[Calendar]>,
    ) -> Result<()> {
        if self.catalog.get(account).map(Vec::as_slice) == calendars {
            return Ok(());
        }
        let mut next = self.catalog.clone();
        if let Some(calendars) = calendars {
            next.insert(account.to_owned(), calendars.to_vec());
        } else {
            next.remove(account);
        }
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut tmp, &next)?;
        tmp.persist(root.join(CALENDAR_LIST))?;
        self.catalog = next;
        Ok(())
    }

    fn remember(&mut self, root: &Path, selection: Option<RemoteSelection>) -> Result<()> {
        if self.saved == selection {
            return Ok(());
        }
        let pref = root.join(REMOTE_PREF);
        if let Some(source) = &selection {
            let mut tmp = tempfile::NamedTempFile::new_in(root)?;
            serde_json::to_writer(&mut tmp, source)?;
            tmp.persist(pref)?;
        } else if let Err(error) = std::fs::remove_file(pref)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        self.saved = selection;
        Ok(())
    }

    fn record(&mut self, update: RemoteCacheUpdate) {
        let entry = self.accounts.entry(update.account).or_default();
        entry.calendars = update.calendars;
        if let Some(id) = update.calendar_id {
            entry
                .events
                .entry(id)
                .or_default()
                .merge(update.range, update.events);
        }
    }

    fn resolve(&self, account: &str, id: &str) -> Option<(Vec<Calendar>, Calendar)> {
        let cache = self.accounts.get(account)?;
        let selected = if id.is_empty() {
            cache.calendars.first()
        } else {
            cache.calendars.iter().find(|c| c.id == id)
        }?;
        Some((cache.calendars.clone(), selected.clone()))
    }

    fn cached_events(&self, account: &str, calendar_id: &str) -> Option<&CachedRange> {
        self.accounts.get(account)?.events.get(calendar_id)
    }
}

/// Standalone calendar state shared between the dedicated `provider:calendar`
/// thread (which serves every UI interaction without mail sync/SQLite blocking)
/// and `provider:mail` (for MCP `app_state`/`app_action`, disconnect eviction,
/// and unit tests).
pub(super) struct CalendarState {
    root: PathBuf,
    demo: bool,
    pub(super) view: Option<View>,
    pub(super) local: LocalSource,
    pub(super) remote: RemoteSource,
    pub(super) active: bool,
    pub(super) error: String,
    host: Option<Handle>,
    disconnecting: HashSet<String>,
}

/// Thread-safe handle to the shared calendar state. Locks are held only for
/// sub-millisecond in-memory operations; disk/network I/O runs on background threads.
#[derive(Clone)]
pub struct CalendarSlot(Arc<Mutex<CalendarState>>);

pub(super) struct CalendarDisconnect {
    slot: CalendarSlot,
    email: String,
}

impl Drop for CalendarDisconnect {
    fn drop(&mut self) {
        self.slot.with(|cal| cal.disconnecting.remove(&self.email));
    }
}

impl CalendarSlot {
    pub fn new(root: PathBuf, demo: bool) -> Self {
        Self(Arc::new(Mutex::new(CalendarState {
            root,
            demo,
            view: None,
            local: LocalSource::default(),
            remote: RemoteSource::default(),
            active: false,
            error: String::new(),
            host: None,
            disconnecting: HashSet::new(),
        })))
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut CalendarState) -> R) -> R {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }

    /// Look up a visible calendar event by its UI selection key (`<revision>/<1-based-index>`).
    pub(super) fn event_for_key(&self, key: &str) -> Option<(String, String, Event)> {
        let (revision, index_str) = key.split_once('/')?;
        let index = index_str.parse::<usize>().ok()?.checked_sub(1)?;
        self.with(|cal| {
            let view = cal.view.as_ref()?;
            if view.revision != revision {
                return None;
            }
            let event = view.events.get(index)?.clone();
            let calendar_id = view
                .selected
                .as_ref()
                .map(|c| c.id.clone())
                .unwrap_or_default();
            Some((view.account.clone(), calendar_id, event))
        })
    }

    pub(super) fn begin_disconnect(&self, email: &str) -> Result<CalendarDisconnect> {
        self.with(|cal| -> Result<()> {
            ensure!(
                !cal.remote
                    .job
                    .as_ref()
                    .is_some_and(|job| job.writing && job.account == email),
                "Wait for this account's calendar operation to finish before disconnecting"
            );
            ensure!(
                cal.disconnecting.insert(email.to_owned()),
                "Account is disconnecting"
            );
            Ok(())
        })?;
        Ok(CalendarDisconnect {
            slot: self.clone(),
            email: email.to_owned(),
        })
    }

    pub(super) fn has_provider(&self) -> bool {
        self.with(|cal| cal.host.is_some())
    }

    pub(super) fn is_active(&self) -> bool {
        self.with(|cal| cal.active)
    }
}

/// Dedicated native provider (`provider:calendar`, published as `app.calendar`)
/// so calendar view switches never wait behind mail syncing, indexing, or SQLite.
pub struct CalendarProvider {
    slot: CalendarSlot,
}

impl CalendarProvider {
    pub fn new(slot: CalendarSlot) -> Self {
        Self { slot }
    }
}

impl Native for CalendarProvider {
    fn start(&mut self, host: &Handle) -> std::result::Result<(), String> {
        let snapshot = self.slot.with(|cal| {
            cal.host = Some(host.clone());
            if let Err(error) = cal.prewarm() {
                cal.error = format!("Could not restore calendar source: {error:#}");
            }
            cal.snapshot()
        });
        host.publish_json(&snapshot);
        Ok(())
    }

    fn receive(&mut self, host: &Handle, _from: &str, message: Data) {
        let action = message
            .get("action")
            .and_then(Data::as_str)
            .and_then(Action::parse);
        let publish = self.slot.with(|cal| {
            let had_error = !cal.error.is_empty();
            cal.error.clear();
            let result = match action {
                Some(Action::CalendarLeave) => {
                    cal.active = false;
                    Ok(false)
                },
                Some(Action::CalendarJump) => cal.jump(&message),
                Some(action) => cal.handle(action, &message),
                None => Err(anyhow::anyhow!("Unknown calendar action")),
            };
            let changed = result.unwrap_or_else(|error| {
                cal.error = format!("{error:#}");
                true
            });
            (changed || had_error).then(|| cal.snapshot())
        });
        if let Some(snapshot) = publish {
            host.publish_json(&snapshot);
        }
    }

    fn tick(&mut self, host: &Handle) {
        let publish = self.slot.with(|cal| {
            let mut changed = cal.poll_folder().unwrap_or_else(|e| {
                cal.error = format!("{e:#}");
                true
            });
            changed |= cal.poll_remote().unwrap_or_else(|e| {
                cal.error = format!("{e:#}");
                true
            });
            changed.then(|| cal.snapshot())
        });
        if let Some(snapshot) = publish {
            host.publish_json(&snapshot);
        }
    }
}

impl Mail {
    pub(super) fn prewarm_calendar(&mut self) -> Result<()> {
        if self.calendar_slot.has_provider() {
            return Ok(());
        }
        self.calendar_slot.with(CalendarState::prewarm)
    }

    pub(super) fn calendar_agent_state(&self) -> serde_json::Value {
        self.calendar_slot.with(|cal| cal.agent_state())
    }

    pub(super) fn evict_calendar_account(&mut self, email: &str, clear_view: bool) -> Result<()> {
        self.calendar_slot.with(|cal| {
            cal.evict_account(email, clear_view)?;
            cal.publish_if_connected();
            Ok(())
        })
    }

    pub(super) fn calendar_jump(&mut self, msg: &Data) -> Result<bool> {
        self.calendar_slot.with(|cal| {
            let changed = cal.jump(msg)?;
            if changed {
                cal.publish_if_connected();
            }
            Ok(changed)
        })
    }

    pub(super) fn handle_calendar(&mut self, action: Action, msg: &Data) -> Result<bool> {
        self.calendar_slot.with(|cal| {
            let changed = cal.handle(action, msg)?;
            if changed {
                cal.publish_if_connected();
            }
            Ok(changed)
        })
    }

    pub(super) fn poll_calendar_remote(&mut self) -> Result<bool> {
        if self.calendar_slot.has_provider() {
            return Ok(false);
        }
        self.calendar_slot.with(|cal| {
            cal.error.clone_from(&self.error);
            let res = cal.poll_remote();
            if cal.error.is_empty() && !self.error.is_empty() {
                self.error.clear();
            }
            res
        })
    }

    pub(super) fn poll_calendar_folder(&mut self) -> Result<bool> {
        if self.calendar_slot.has_provider() {
            return Ok(false);
        }
        self.calendar_slot.with(|cal| {
            cal.error.clone_from(&self.error);
            let res = cal.poll_folder();
            if cal.error.is_empty() && !self.error.is_empty() {
                self.error.clear();
            }
            res
        })
    }
}

fn fetch_remote(
    account: &Account,
    id: &str,
    anchor: NaiveDate,
    mode: Mode,
    op: Operation,
    known: Option<(Vec<Calendar>, Calendar)>,
    #[cfg(test)] fixture: Option<url::Url>,
) -> Result<(View, RemoteCacheUpdate)> {
    #[cfg(test)]
    if let Some(url) = fixture {
        let api = CalDav::new(url, &account.email, "fixture".into())?;
        return load_remote(&api, &account.email, id, anchor, mode, op, known);
    }
    let key = calendar_key(account.provider, &account.email);
    match account.provider {
        Provider::Google => {
            let auth = Auth::new(Keychain);
            if matches!(op, Operation::Connect(_)) {
                auth.authorize_google_calendar(&account.email)?
            }
            let token = auth
                .google_calendar_token(&account.email)
                .context("Connect Google Calendar in Settings → Internet Accounts")?;
            let google = Google::new(token)?;
            if known.is_none() {
                google.verify_account(&account.email)?;
            }
            load_remote(&google, &account.email, id, anchor, mode, op, known)
        },
        Provider::Microsoft => {
            let auth = Auth::new(Keychain);
            if matches!(op, Operation::Connect(_))
                && auth
                    .microsoft_graph_token(&account.email, Service::Calendar)
                    .is_err()
            {
                auth.authorize_microsoft_calendar(&account.email)?;
            }
            let token = auth
                .microsoft_graph_token(&account.email, Service::Calendar)
                .context("Sign in to Microsoft in Settings → Internet Accounts")?;
            let graph = Graph::new(&account.email, token)?;
            load_remote(&graph, &account.email, id, anchor, mode, op, known)
        },
        Provider::Fastmail | Provider::Icloud | Provider::Other => {
            // Bind the password to the exact endpoint in the same Keychain
            // item. Editing the custom URL requires a new secure prompt.
            let connect = matches!(op, Operation::Connect(_));
            let (root, password) = if let Operation::Connect(endpoint) = &op {
                let root = url::Url::parse(match account.provider {
                    Provider::Fastmail => "https://caldav.fastmail.com/",
                    Provider::Icloud => "https://caldav.icloud.com/",
                    _ => endpoint,
                })
                .context("Enter the CalDAV discovery URL")?;
                let label = format!(
                    "{} on {}",
                    account.email,
                    root.host_str().context("Missing calendar host")?
                );
                (root, crate::account_setup::prompt_password(&label)?)
            } else {
                let _lock = Keychain.lock(&key)?;
                let record = Keychain
                    .load(&key)?
                    .context("Connect this calendar in Settings → Internet Accounts with a calendar-enabled app password")?;
                let (root, password) = record
                    .expose_secret()
                    .split_once('\n')
                    .context("Reconnect this calendar")?;
                (root.parse()?, SecretString::from(password))
            };
            let api = CalDav::new(root.clone(), &account.email, password.clone())?;
            let loaded = load_remote(&api, &account.email, id, anchor, mode, op, known)?;
            if connect {
                let _lock = Keychain.lock(&key)?;
                let record =
                    SecretString::from(format!("{}\n{}", root.as_str(), password.expose_secret()));
                Keychain.save(&key, &record)?;
            }
            Ok(loaded)
        },
        _ => bail!("This account has no calendar provider"),
    }
}

const FOLDER_PREF: &str = "calendar-folder.json";

fn folder_calendar(path: &Path) -> Calendar {
    Calendar {
        id: "ics".into(),
        name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Calendar folder")
            .into(),
    }
}

fn resolve_saved_folder(root: &Path) -> Result<PathBuf> {
    let pref = root.join(FOLDER_PREF);
    match std::fs::read(&pref) {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let path = root.join("Calendars");
            std::fs::create_dir_all(&path)?;
            Ok(path)
        },
        Err(e) => Err(e.into()),
    }
}

struct CachedFolder {
    path: PathBuf,
    fingerprint: FolderFingerprint,
    calendar: Calendar,
    events: Vec<CachedEvent>,
}

struct FolderJobResult {
    picked: bool,
    generation: u64,
    anchor: NaiveDate,
    mode: Mode,
    result: Result<CachedFolder>,
}

#[derive(Default)]
pub(super) struct LocalSource {
    job: Option<mpsc::Receiver<FolderJobResult>>,
    generation: u64,
    cache: Option<CachedFolder>,
    checked: Option<Instant>,
    last_error: Option<String>,
}

impl LocalSource {
    fn start(
        &mut self,
        root: PathBuf,
        pick: Option<PathBuf>,
        anchor: NaiveDate,
        mode: Mode,
    ) -> Result<()> {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("calendar-folder".into())
            .spawn(move || {
                let result = (|| {
                    let path = if let Some(path) = &pick {
                        path.clone()
                    } else {
                        resolve_saved_folder(&root)?
                    };
                    let (fingerprint, calendar, events) = Folder(path.clone()).load_all()?;
                    Ok(CachedFolder {
                        path,
                        fingerprint,
                        calendar,
                        events: cache_events(events),
                    })
                })();
                let _ = tx.send(FolderJobResult {
                    picked: pick.is_some(),
                    generation,
                    anchor,
                    mode,
                    result,
                });
            })?;
        self.job = Some(rx);
        self.checked = Some(Instant::now());
        Ok(())
    }
}

#[cfg(feature = "capture")]
pub(super) fn capture(root: &Path, mode: &str) -> Result<View> {
    let path = root.join("Calendars");
    let (_, calendar, events) = Folder(path.clone()).load_all()?;
    let cached = cache_events(events);
    build_view(
        "",
        vec![calendar.clone()],
        Some(calendar),
        Some(path),
        "2026-11-25".parse()?,
        Mode::parse(mode)?,
        &cached,
    )
}

#[cfg(test)]
#[path = "provider_calendar_tests.rs"]
mod tests;
