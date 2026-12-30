use {
    crate::action::Action,
    anyhow::{Context, Result, bail},
    moonframe::{Data, Handle, Native},
    moonmail_core::{
        BlobStore, MailDetail, MailPage, MailQuery, MailRepository, MailboxRole, MessageId,
        PageCursor, RelatedQuery, Relationship, SortField, ViewFilter,
    },
    moonmail_network::{Account, Auth, Keychain},
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, ArchiveWriter, ArchiveWriterHandle, Draft, DraftCursor, FileBlobs},
    serde_json::json,
    std::{
        collections::{HashMap, HashSet},
        path::PathBuf,
        sync::{
            Arc,
            mpsc::{self, Receiver},
        },
    },
};

// keep-sorted start
#[path = "provider_account_actions.rs"]
mod account_actions;
#[path = "provider_account_settings.rs"]
mod account_settings;
#[path = "provider_accounts.rs"]
mod accounts;
#[path = "provider_actions.rs"]
mod actions;
#[path = "provider_agent_settings.rs"]
mod agent_settings;
#[path = "provider_archives.rs"]
mod archives;
#[path = "provider_attachments.rs"]
mod attachments;
#[path = "provider_background.rs"]
mod background;
#[path = "provider_bulk.rs"]
mod bulk;
#[path = "provider_calendar.rs"]
mod calendar;
#[cfg(feature = "capture")]
#[path = "provider_capture.rs"]
mod capture;
#[path = "provider_compose.rs"]
mod compose;
#[cfg(test)]
#[path = "provider_compose_tests.rs"]
mod compose_tests;
#[path = "provider_drafts.rs"]
mod drafts;
#[cfg(test)]
#[path = "provider_export_tests.rs"]
mod export_tests;
#[path = "provider_filing.rs"]
mod filing;
#[path = "provider_folders.rs"]
mod folders;
#[path = "provider_history.rs"]
mod history;
#[path = "provider_hooks.rs"]
mod hooks;
#[path = "provider_identities.rs"]
mod identities;
#[path = "provider_junk.rs"]
mod junk;
#[path = "provider_keywords.rs"]
mod keywords;
#[path = "provider_lifecycle.rs"]
mod lifecycle;
#[path = "provider_list_actions.rs"]
mod list_actions;
#[path = "provider_listing.rs"]
mod listing;
#[path = "provider_lists.rs"]
mod lists;
#[path = "provider_mail_operations.rs"]
mod mail_operations;
#[path = "provider_mailboxes.rs"]
mod mailboxes;
#[path = "provider_meeting_briefs.rs"]
mod meeting_briefs;
#[path = "provider_navigation.rs"]
mod navigation;
#[cfg(test)]
#[path = "provider_navigation_tests.rs"]
mod navigation_tests;
#[path = "provider_outbox.rs"]
mod outbox;
#[path = "provider_outside.rs"]
mod outside;
#[path = "provider_outside_auth.rs"]
mod outside_auth;
#[path = "provider_partitions.rs"]
mod partitions;
#[path = "provider_publish.rs"]
mod publish;
#[path = "provider_reader.rs"]
mod reader;
#[cfg(all(feature = "capture", target_os = "macos"))]
#[path = "provider_reader_bench.rs"]
pub(crate) mod reader_bench;
#[cfg(feature = "capture")]
#[path = "provider_reader_fidelity.rs"]
pub(crate) mod reader_fidelity;
#[path = "provider_reader_view.rs"]
mod reader_view;
#[path = "provider_relationships.rs"]
mod relationships;
#[path = "provider_reply_zero.rs"]
mod reply_zero;
#[path = "provider_rules.rs"]
mod rules;
#[path = "provider_safety.rs"]
mod safety;
#[path = "provider_search.rs"]
mod search;
#[path = "provider_security.rs"]
mod security;
#[path = "session_search.rs"]
mod session_search;
#[path = "provider_settings.rs"]
mod settings;
#[path = "provider_snapshot.rs"]
mod snapshot;
#[path = "provider_spamsieve.rs"]
mod spamsieve;
#[path = "provider_subscriptions.rs"]
mod subscriptions;
#[path = "provider_sync.rs"]
mod sync;
#[path = "provider_tick.rs"]
mod tick;
#[path = "provider_toolbar.rs"]
mod toolbar;
#[path = "provider_workers.rs"]
mod workers;
// keep-sorted end

// keep-sorted start
#[cfg(test)]
#[path = "provider_agent_security_tests.rs"]
mod agent_security_tests;
#[cfg(test)]
#[path = "provider_forward_tests.rs"]
mod forward_tests;
#[cfg(test)]
#[path = "provider_identity_tests.rs"]
mod identity_tests;
#[cfg(test)]
#[path = "provider_reader_tests.rs"]
mod reader_tests;
#[cfg(test)]
#[path = "provider_reader_view_tests.rs"]
mod reader_view_tests;
#[cfg(test)]
#[path = "provider_relationship_tests.rs"]
mod relationship_tests;
// keep-sorted end

pub use calendar::{CalendarProvider, CalendarSlot};
pub(crate) use outside::AGENT_ACTIONS;

enum Event {
    Progress(String),
    Done(std::result::Result<(), String>),
    /// Setup failed on a certificate the system refused.
    CertificateRefused,
    /// Certificates fetched for the account being set up.
    Certificates(String, Vec<moonmail_network::CertificateDetails>),
}

#[derive(Clone, Copy)]
enum QueueSource {
    SavedDraft { approval: Option<i64> },
    CalendarReply,
}

/// Default message list window size: unlimited (`usize::MAX`) so All Messages,
/// Inbox, folders, and searches show every message like MailMate via
/// Moonframe's virtualized `ui.list` backed by [`moonframe::ListSource`].
pub const DEFAULT_PAGE_SIZE: usize = usize::MAX;

/// Match SQLite's built-in `COLLATE NOCASE` (ASCII case-insensitive byte comparison).
fn cmp_nocase(a: &str, b: &str) -> std::cmp::Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

/// Fetch a message list page. When sorting Date ascending (oldest → newest,
/// most recent at the bottom like MailMate), query the newest `limit` rows
/// descending and reverse them so the newest messages always sit at the bottom
/// and newly arrived mail appends at the bottom.
pub(super) fn fetch_page(
    archive: &Archive,
    query: &MailQuery,
    limit: usize,
) -> moonmail_store::Result<MailPage> {
    if query.sort == SortField::Date && query.ascending {
        let mut tail_query = query.clone();
        tail_query.ascending = false;
        let mut page = archive.page(&tail_query, limit)?;
        page.rows.reverse();
        std::mem::swap(&mut page.first, &mut page.last);
        return Ok(page);
    }
    archive.page(query, limit)
}

pub struct Mail {
    root: PathBuf,
    demo: bool,
    scrambled: bool,
    archive: Option<Archive>,
    writer: Option<ArchiveWriter>,
    writer_handle: Option<ArchiveWriterHandle>,
    index: Option<SqliteIndex>,
    query: MailQuery,
    session_search: session_search::SessionSearch,
    search: String,
    saved_predicate: Option<moonmail_core::MailPredicate>,
    active_saved_search: Option<i64>,
    partition_selection: Option<(moonmail_store::PartitionField, String)>,
    partition_after: Option<String>,
    partition_panel: bool,
    people: Vec<moonmail_store::Correspondent>,
    prepared_search: Option<(String, Option<moonmail_core::MailPredicate>)>,
    page: MailPage,
    collapsed_branches: std::collections::BTreeSet<(MessageId, MessageId)>,
    expanded: HashMap<MessageId, Option<PageCursor>>,
    checked: HashSet<MessageId>,
    /// Anchor row for Shift-click range selection in the currently focused list.
    selection_anchor: Option<MessageId>,
    /// Monotonic counter bumped on every selection mutation so virtual list
    /// caches redraw even when the number of selected rows stays the same.
    checked_version: u64,
    /// The last message click was in Correspondence / Reply Thread rather
    /// than the main list: Select All and filing act on that list.
    related_focus: bool,
    selected: Option<MailDetail>,
    /// Last message whose reader document (`documents` / `html_url` / `plain_url`)
    /// is actually loaded, so the reader transitions directly old -> new without
    /// flashing a blank frame while `ReaderWorker` decodes the next click.
    loaded_selected: Option<MailDetail>,
    attachments: Vec<moonmail_core::Attachment>,
    attachment_message: Option<MessageId>,
    anchor: Option<MessageId>,
    related_before: Option<PageCursor>,
    related_sort: SortField,
    related_ascending: bool,
    relationship: Relationship,
    composers: Option<crate::composer_windows::Windows>,
    draft: Option<Draft>,
    draft_before: Option<DraftCursor>,
    suggestions: Option<compose::Suggestions>,
    outbox_before: Option<i64>,
    outbox_history: Vec<Option<i64>>,
    outbox_show_history: bool,
    outbox_reader: outbox::OutboxReader,
    keyword_account: Option<String>,
    keyword_after: i64,
    rule_before: Option<i64>,
    rule_preview: Option<serde_json::Value>,
    identity_new_id: String,
    certificates: account_settings::Certificates,
    identity_account: Option<String>,
    job: Option<Receiver<Event>>,
    calendar_slot: CalendarSlot,
    cached_snapshot: Option<serde_json::Value>,
    spamsieve: spamsieve::Filter,
    hooks: hooks::HooksState,
    meeting_brief: meeting_briefs::MeetingBriefState,
    reply_zero: reply_zero::ReplyZeroState,
    subscriptions: subscriptions::SubscriptionsState,
    last_slow_tick: Option<std::time::Instant>,
    last_calendar_mail_publish: Option<std::time::Instant>,
    deferred_mail_refresh: bool,
    workers: sync::Workers,
    maildir: Option<crate::live_maildir::Worker>,
    msgvault: Option<crate::msgvault::Worker>,
    status: String,
    error: String,
    html_url: String,
    plain_url: String,
    reader_links: crate::reader_resources::ReaderLinks,
    reader_images: String,
    image_state: reader::ImageState,
    body_fetch: reader::BodyFetchState,
    view: reader_view::ReaderView,
    security: security::SecurityState,
    reader_dir: Option<tempfile::TempDir>,
    preferences: crate::fonts::Preferences,
    font_config: PathBuf,
    reader_revision: u64,
    documents: crate::reader_backend::DocumentSlot,
    web_documents: moonframe::WebDocumentSlot,
    web_documents_attached: bool,
    wake: Arc<dyn Fn() + Send + Sync>,
    reader_cache: crate::reader_cache::ReaderCache,
    outbox_active: bool,
    font_families: Vec<String>,
    font_preview_url: String,
    font_preview_revision: u64,
    font_documents: crate::reader_backend::DocumentSlot,
    discovery: Option<crate::account_setup::Discovery>,
    discovery_job: Option<Receiver<std::result::Result<crate::account_setup::Discovery, String>>>,
    discovery_error: String,
    outside: outside::Outside,
    boxes: mailboxes::Boxes,
    history: crate::history::History,
    /// Display-only queries, interactive search, smart counts, and backfill off
    /// the UI thread; None works inline (tests, or when the worker could not start).
    background: Option<background::Worker>,
    /// Dedicated background FTS5 indexer owning the single RW `search.sqlite3`.
    search_indexer: Option<crate::search_worker::SearchIndexer>,
    /// Dedicated read-only message reader worker for body/blob/MIME/HTML loading.
    reader_worker: Option<crate::reader_worker::ReaderWorker>,
    /// Lightweight shared sync status slice backing `provider:sync` (`app.sync`).
    sync_slice: Option<crate::sync_slice::SyncSlice>,
    /// Zero-copy [`moonframe::ListSource`] backing the message list (`mail.rows`).
    list_source: Arc<crate::list_source::MailListSource>,
    /// Zero-copy [`moonframe::ListSource`] backing the correspondence list (`mail.related_rows`).
    related_source: Arc<crate::list_source::MailListSource>,
    page_size: usize,
    related_page_size: usize,
    list_version: u64,
    list_dirty: bool,
    list_reverse_only: bool,
    related_version: u64,
    related_dirty: bool,
    related_slot_key: String,
    related_slot_loaded: bool,
    /// Selection version when the related rows were built, so any change in
    /// checked membership redraws the highlighted rows.
    related_slot_checked_version: u64,
    scroll_seq: u64,
    scroll_to_row: Option<usize>,
    counts_generation: u64,
    search_generation: u64,
    /// Bumped whenever the main list's page is replaced or requested, so a
    /// background page read that a click overtook is dropped.
    page_generation: u64,
    reader_generation: u64,
    reader_pending_gen: Option<u64>,
    reader_view_dirty: bool,
    snapshot_seq: u64,
    related_cache: relationships::RelatedCache,
    watchdog: Option<crate::diagnostics::watchdog::WatchdogHandle>,
    last_watchdog_beat: Option<std::time::Instant>,
    last_watchdog_activity: Option<std::time::Instant>,
    watchdog_idle: bool,
    prior_crash_report: Option<PathBuf>,
}

impl Mail {
    pub fn new(root: PathBuf, demo: bool) -> Self {
        let calendar_slot = CalendarSlot::new(root.clone(), demo);
        Self {
            root,
            demo,
            scrambled: false,
            archive: None,
            writer: None,
            writer_handle: None,
            index: None,
            query: MailQuery::default(),
            session_search: Default::default(),
            search: String::new(),
            saved_predicate: None,
            active_saved_search: None,
            partition_selection: None,
            partition_after: None,
            partition_panel: false,
            people: Vec::new(),
            prepared_search: None,
            page: MailPage {
                rows: Vec::new(),
                next: None,
                first: None,
                last: None,
            },
            expanded: HashMap::new(),
            collapsed_branches: Default::default(),
            checked: HashSet::new(),
            selection_anchor: None,
            checked_version: 0,
            related_focus: false,
            selected: None,
            loaded_selected: None,
            attachments: Vec::new(),
            attachment_message: None,
            anchor: None,
            related_before: None,
            related_sort: SortField::Date,
            related_ascending: false,
            relationship: Relationship::Correspondence,
            composers: None,
            draft: None,
            draft_before: None,
            suggestions: None,
            outbox_before: None,
            outbox_history: Vec::new(),
            outbox_show_history: false,
            outbox_reader: Default::default(),
            keyword_account: None,
            keyword_after: 0,
            rule_before: None,
            rule_preview: None,
            identity_new_id: uuid::Uuid::new_v4().to_string(),
            certificates: Default::default(),
            identity_account: None,
            job: None,
            calendar_slot,
            cached_snapshot: None,
            spamsieve: Default::default(),
            hooks: Default::default(),
            meeting_brief: Default::default(),
            reply_zero: Default::default(),
            subscriptions: Default::default(),
            last_slow_tick: None,
            last_calendar_mail_publish: None,
            deferred_mail_refresh: false,
            workers: sync::Workers::default(),
            maildir: None,
            msgvault: None,
            status: if moonmail_network::READ_ONLY_BUILD {
                "Read-only build: nothing changes your mail servers".into()
            } else {
                "Local mail, at your pace".into()
            },
            error: String::new(),
            html_url: String::new(),
            plain_url: String::new(),
            reader_links: crate::reader_resources::ReaderLinks::default(),
            reader_images: String::new(),
            image_state: Default::default(),
            body_fetch: Default::default(),
            view: Default::default(),
            security: Default::default(),
            reader_dir: None,
            preferences: crate::fonts::Preferences::default(),
            font_config: crate::fonts::path(demo),
            reader_revision: 0,
            documents: Default::default(),
            web_documents: Default::default(),
            web_documents_attached: false,
            wake: Arc::new(|| {}),
            reader_cache: Default::default(),
            outbox_active: false,
            font_families: Vec::new(),
            font_preview_url: String::new(),
            font_preview_revision: 0,
            font_documents: Default::default(),
            discovery: None,
            discovery_job: None,
            discovery_error: String::new(),
            outside: outside::Outside::default(),
            boxes: Default::default(),
            history: Default::default(),
            background: None,
            search_indexer: None,
            reader_worker: None,
            sync_slice: None,
            list_source: Arc::new(crate::list_source::MailListSource::empty()),
            related_source: Arc::new(crate::list_source::MailListSource::empty()),
            page_size: DEFAULT_PAGE_SIZE,
            related_page_size: usize::MAX,
            list_version: 0,
            list_dirty: true,
            list_reverse_only: false,
            related_version: 0,
            related_dirty: true,
            related_slot_key: String::new(),
            related_slot_loaded: false,
            related_slot_checked_version: 0,
            scroll_seq: 0,
            scroll_to_row: None,
            counts_generation: 0,
            search_generation: 0,
            page_generation: 0,
            reader_generation: 0,
            reader_pending_gen: None,
            reader_view_dirty: false,
            snapshot_seq: 0,
            related_cache: Default::default(),
            watchdog: None,
            last_watchdog_beat: None,
            last_watchdog_activity: None,
            watchdog_idle: true,
            prior_crash_report: None,
        }
    }

    pub fn with_composers(mut self, windows: crate::composer_windows::Windows) -> Self {
        self.composers = Some(windows);
        self
    }

    pub fn with_calendar(mut self, slot: CalendarSlot) -> Self {
        self.calendar_slot = slot;
        self
    }

    pub fn with_font_config(mut self, path: PathBuf) -> Self {
        self.font_config = path;
        self
    }

    pub fn with_sync_slice(mut self, slice: crate::sync_slice::SyncSlice) -> Self {
        self.sync_slice = Some(slice);
        self
    }

    pub(crate) fn with_watchdog(
        mut self,
        handle: crate::diagnostics::watchdog::WatchdogHandle,
    ) -> Self {
        self.watchdog = Some(handle);
        self
    }

    pub(crate) fn with_prior_crash(mut self, path: Option<PathBuf>) -> Self {
        self.prior_crash_report = path;
        self
    }

    pub fn with_web_documents(mut self, slot: moonframe::WebDocumentSlot) -> Self {
        self.web_documents = slot;
        self.web_documents_attached = true;
        self
    }

    pub(super) fn use_warm_webkit(&self) -> bool {
        cfg!(target_os = "macos") && self.web_documents_attached && !cfg!(feature = "capture")
    }

    #[cfg(test)]
    pub(crate) fn with_wake(mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.wake = wake;
        self
    }
    #[cfg(test)]
    pub fn with_page_size(mut self, size: usize) -> Self {
        self.page_size = size.max(1);
        self
    }

    #[cfg(test)]
    pub fn with_related_page_size(mut self, size: usize) -> Self {
        self.related_page_size = size.max(1);
        self
    }
}

// keep-sorted start
#[cfg(test)]
#[path = "provider_account_setup_tests.rs"]
mod account_setup_tests;
#[cfg(test)]
#[path = "provider_accounts_bench.rs"]
mod accounts_bench;
#[cfg(test)]
#[path = "provider_click_latency_tests.rs"]
mod click_latency_tests;
#[cfg(test)]
#[path = "provider_dispatch_bench.rs"]
mod dispatch_bench;
#[cfg(test)]
#[path = "provider_perf_tests.rs"]
mod perf_tests;
#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
// keep-sorted end
