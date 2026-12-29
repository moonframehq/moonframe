//! Provider state, actions, background workers, and snapshot helpers for
//! Bulk Unsubscriber with Read-Rate Scoring.
//!
//! Safety invariants:
//! - Never executes network I/O or blob scans on the UI thread.
//! - One-click RFC 8058 POSTs require explicit user confirmation naming the
//!   exact target `one_click_host`s AND a valid `moonmail_network::WriteAccess`
//!   from the receiving account (read-only accounts and read-only builds are
//!   refused before any worker is spawned).

#![allow(dead_code)]

use {
    anyhow::{Context, Result, bail, ensure},
    moonmail_core::{BlobStore, MailboxRole},
    moonmail_network::{Account, WriteAccess},
    moonmail_store::{
        Archive, ArchiveWriterHandle, Draft, FileBlobs, MoveTarget,
        subscriptions::{
            MailtoUnsubscribe, SubscriptionFilter, SubscriptionQuery, SubscriptionSort,
            SubscriptionSummary, UnsubscribeMethod, extract_subscription,
        },
    },
    serde::Serialize,
    serde_json::json,
    std::{
        collections::BTreeSet,
        path::{Path, PathBuf},
        sync::{
            Arc,
            mpsc::{self, Receiver},
        },
    },
};

const DISPLAY_LIMIT: usize = 200;
const BACKFILL_BATCH: usize = 200;
const TRANSFER_BATCH: usize = 100;
const MAX_ARCHIVE_PER_SENDER: usize = 500;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct OneClickTarget {
    pub sender_key: String,
    pub display_name: String,
    pub host: String,
    pub url: String,
    pub account: String,
    pub inbox_count: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct WebTarget {
    pub sender_key: String,
    pub display_name: String,
    pub url: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct MailtoTarget {
    pub sender_key: String,
    pub display_name: String,
    pub mailto: MailtoUnsubscribe,
    pub account: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct NoMethodTarget {
    pub sender_key: String,
    pub display_name: String,
}

/// Explicit confirmation payload shown before any RFC 8058 POST runs.
/// Separates automated one-click targets (and exact hosts) from browser/mailto.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct PendingUnsubscribeConfirmation {
    pub one_click: Vec<OneClickTarget>,
    pub hosts: Vec<String>,
    pub web: Vec<WebTarget>,
    pub mailto: Vec<MailtoTarget>,
    pub no_method: Vec<NoMethodTarget>,
    pub archive_existing: bool,
    pub existing_inbox_count: u64,
    pub existing_total_count: u64,
    pub selected_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(super) struct SubscriptionOutcome {
    pub sender_key: String,
    pub display_name: String,
    pub host: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct AutoArchiveOutcome {
    pub rules_linked: usize,
    pub messages_queued: usize,
    pub skipped: usize,
}

struct OneClickJobResult {
    outcomes: Vec<SubscriptionOutcome>,
    archive_existing: bool,
}

struct BackfillBatchResult {
    processed: usize,
    remaining: u64,
}

#[derive(Default)]
pub(super) struct SubscriptionsState {
    pub items: Vec<SubscriptionSummary>,
    pub filter: SubscriptionFilter,
    pub sort: SubscriptionSort,
    pub selected: BTreeSet<String>,
    pub unhandled_count: usize,
    pub rarely_read_count: usize,
    pub all_count: usize,
    pub done_count: usize,
    pub pending_confirmation: Option<PendingUnsubscribeConfirmation>,
    pub outcomes: Vec<SubscriptionOutcome>,
    pub status: String,
    pub error: String,
    pub backfill_remaining: u64,
    one_click_job: Option<Receiver<OneClickJobResult>>,
    backfill_job: Option<Receiver<std::result::Result<BackfillBatchResult, String>>>,
}

impl SubscriptionsState {
    pub(super) fn is_running(&self) -> bool {
        self.one_click_job.is_some()
    }

    pub(super) fn refresh(&mut self, archive: &Archive) -> Result<()> {
        let all = archive.subscriptions(&SubscriptionQuery {
            filter: SubscriptionFilter::All,
            sort: self.sort,
            limit: 1000,
        })?;
        self.all_count = all.len();
        self.unhandled_count = all.iter().filter(|i| i.status.is_none()).count();
        self.rarely_read_count = all.iter().filter(|i| i.rarely_read).count();
        self.done_count = all.iter().filter(|i| i.status.is_some()).count();
        let mut visible: Vec<_> = all
            .into_iter()
            .filter(|i| matches_filter(i, self.filter))
            .collect();
        visible.truncate(DISPLAY_LIMIT);
        let keys: BTreeSet<&str> = visible.iter().map(|i| i.sender_key.as_str()).collect();
        self.selected.retain(|k| keys.contains(k.as_str()));
        self.items = visible;
        self.backfill_remaining = archive.subscription_backfill_remaining()?;
        Ok(())
    }

    pub(super) fn set_filter(
        &mut self,
        archive: &Archive,
        filter: SubscriptionFilter,
    ) -> Result<()> {
        self.filter = filter;
        self.pending_confirmation = None;
        self.refresh(archive)
    }

    pub(super) fn set_sort(&mut self, archive: &Archive, sort: SubscriptionSort) -> Result<()> {
        self.sort = sort;
        self.refresh(archive)
    }

    pub(super) fn toggle_selected(&mut self, sender_key: &str) {
        if !self.items.iter().any(|i| i.sender_key == sender_key) {
            return;
        }
        if !self.selected.remove(sender_key) {
            self.selected.insert(sender_key.to_owned());
        }
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected.clear();
        self.pending_confirmation = None;
    }

    pub(super) fn select_rarely_read(&mut self) -> usize {
        self.selected = self
            .items
            .iter()
            .filter(|i| i.rarely_read)
            .map(|i| i.sender_key.clone())
            .collect();
        let n = self.selected.len();
        self.status = match n {
            0 => "No rarely-read senders in this view".into(),
            _ => format!("Selected {n} rarely-read sender(s)"),
        };
        n
    }

    pub(super) fn approve(
        &mut self,
        archive: &mut Archive,
        sender_keys: &[String],
    ) -> Result<usize> {
        self.set_disposition(archive, sender_keys, Some("approved"), "Kept")
    }

    pub(super) fn restore(
        &mut self,
        archive: &mut Archive,
        sender_keys: &[String],
    ) -> Result<usize> {
        self.set_disposition(archive, sender_keys, None, "Restored")
    }

    fn set_disposition(
        &mut self,
        archive: &mut Archive,
        sender_keys: &[String],
        status: Option<&str>,
        verb: &str,
    ) -> Result<usize> {
        let keys = self.resolve_keys(sender_keys);
        ensure!(!keys.is_empty(), "Select at least one sender first");
        for key in &keys {
            archive.set_subscription_status(key, status, None)?;
            self.selected.remove(key);
        }
        self.pending_confirmation = None;
        self.error.clear();
        self.status = format!("{verb} {} sender(s)", keys.len());
        self.refresh(archive)?;
        Ok(keys.len())
    }

    /// Create (or reuse) a folder-entry rule moving future Inbox mail to Archive,
    /// link `rule_id`, and optionally archive existing Inbox messages.
    pub(super) fn auto_archive_future(
        &mut self,
        archive: &mut Archive,
        sender_keys: &[String],
        archive_existing: bool,
    ) -> Result<AutoArchiveOutcome> {
        let keys = self.resolve_keys(sender_keys);
        ensure!(!keys.is_empty(), "Select at least one sender first");
        let items = self.resolve_summaries(archive, &keys)?;
        let mut outcome = AutoArchiveOutcome::default();
        for item in &items {
            let rule_id = archive.ensure_subscription_archive_rule(item)?;
            archive.set_subscription_status(
                &item.sender_key,
                Some("auto_archived"),
                Some(rule_id),
            )?;
            self.selected.remove(&item.sender_key);
            outcome.rules_linked += 1;
            if archive_existing {
                let (q, s) = archive_sender_messages(archive, &item.sender_key)?;
                outcome.messages_queued += q;
                outcome.skipped += s;
            }
        }
        self.pending_confirmation = None;
        self.error.clear();
        self.status = match archive_existing {
            true => format!(
                "Auto-archive enabled for {} sender(s); {} existing message(s) queued for Archive",
                outcome.rules_linked, outcome.messages_queued
            ),
            false => format!(
                "Auto-archive rule created for {} sender(s)",
                outcome.rules_linked
            ),
        };
        self.refresh(archive)?;
        Ok(outcome)
    }

    /// Build the explicit confirmation summary separating one-click hosts from
    /// browser/mailto and headerless lists. Never performs network I/O.
    pub(super) fn prepare_confirmation(
        &mut self,
        archive: &Archive,
        sender_keys: &[String],
        archive_existing: bool,
    ) -> Result<&PendingUnsubscribeConfirmation> {
        let keys = self.resolve_keys(sender_keys);
        ensure!(!keys.is_empty(), "Select at least one sender first");
        let items = self.resolve_summaries(archive, &keys)?;
        let (mut one_click, mut hosts, mut web, mut mailto, mut no_method) = (
            Vec::new(),
            BTreeSet::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let (mut inbox_total, mut msg_total) = (0u64, 0u64);
        for item in items {
            inbox_total = inbox_total.saturating_add(item.inbox_count);
            msg_total = msg_total.saturating_add(item.total);
            let (sk, dn) = (item.sender_key, item.display_name);
            match (
                item.method,
                item.one_click_url,
                item.one_click_host,
                item.web_url,
                item.mailto,
            ) {
                (UnsubscribeMethod::OneClick, Some(url), Some(host), _, _) => {
                    hosts.insert(host.clone());
                    one_click.push(OneClickTarget {
                        sender_key: sk,
                        display_name: dn,
                        host,
                        url,
                        account: item.latest_account,
                        inbox_count: item.inbox_count,
                        total: item.total,
                    });
                },
                (UnsubscribeMethod::Web, _, _, Some(url), _) => web.push(WebTarget {
                    sender_key: sk,
                    display_name: dn,
                    url,
                }),
                (UnsubscribeMethod::Mailto, _, _, _, Some(m)) => mailto.push(MailtoTarget {
                    sender_key: sk,
                    display_name: dn,
                    mailto: m,
                    account: item.latest_account,
                }),
                _ => no_method.push(NoMethodTarget {
                    sender_key: sk,
                    display_name: dn,
                }),
            }
        }
        self.pending_confirmation = Some(PendingUnsubscribeConfirmation {
            one_click,
            hosts: hosts.into_iter().collect(),
            web,
            mailto,
            no_method,
            archive_existing,
            existing_inbox_count: inbox_total,
            existing_total_count: msg_total,
            selected_keys: keys,
        });
        self.error.clear();
        self.pending_confirmation
            .as_ref()
            .context("Missing confirmation state")
    }

    pub(super) fn toggle_confirmation_archive(&mut self) {
        if let Some(pending) = &mut self.pending_confirmation {
            pending.archive_existing = !pending.archive_existing;
        }
    }

    pub(super) fn cancel_confirmation(&mut self) {
        self.pending_confirmation = None;
    }

    /// Execute confirmed one-click RFC 8058 POST requests on a background thread.
    /// Requires exact host confirmation AND `WriteAccess` for every account.
    pub(super) fn confirm_one_click_unsubscribe(
        &mut self,
        root: &Path,
        confirmed_hosts: &[String],
        demo: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<usize> {
        self.confirm_one_click_with(root, confirmed_hosts, demo, wake, |access, url| {
            crate::reader_unsubscribe::post(access, url)
        })
    }

    fn confirm_one_click_with<F>(
        &mut self,
        root: &Path,
        confirmed_hosts: &[String],
        demo: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
        poster: F,
    ) -> Result<usize>
    where
        F: Fn(&WriteAccess, &str) -> Result<u16> + Send + 'static,
    {
        ensure!(!demo, "The demo keeps the network offline");
        ensure!(
            self.one_click_job.is_none(),
            "A bulk unsubscribe request is already running"
        );
        let Some(pending) = self.pending_confirmation.clone() else {
            bail!("Confirm the one-click unsubscribe hosts first");
        };
        ensure!(
            !pending.one_click.is_empty(),
            "No one-click unsubscribe targets are selected"
        );
        let confirmed_set: BTreeSet<String> = confirmed_hosts
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        let expected_set: BTreeSet<String> = pending.hosts.iter().cloned().collect();
        ensure!(
            confirmed_set == expected_set,
            "Target hosts changed; review and confirm the host list again"
        );
        let mut authorized = Vec::with_capacity(pending.one_click.len());
        for target in pending.one_click {
            let account = Account::load_for(root, &target.account)?
                .with_context(|| format!("Reconnect account {}", target.account))?;
            let access = account.write_access().with_context(|| {
                format!(
                    "Account {} is read-only; no unsubscribe requests were sent",
                    target.account
                )
            })?;
            authorized.push((target, access));
        }
        let (count, archive_existing) = (authorized.len(), pending.archive_existing);
        let (send, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("moonmail-bulk-unsubscribe".into())
            .spawn(move || {
                let outcomes = authorized
                    .into_iter()
                    .map(|(t, access)| {
                        let (ok, detail) = match poster(&access, &t.url) {
                            Ok(code) => (true, format!("Accepted (HTTP {code})")),
                            Err(err) => (false, format!("{err:#}")),
                        };
                        SubscriptionOutcome {
                            sender_key: t.sender_key,
                            display_name: t.display_name,
                            host: t.host,
                            ok,
                            detail,
                        }
                    })
                    .collect();
                let _ = send.send(OneClickJobResult {
                    outcomes,
                    archive_existing,
                });
                wake();
            })
            .context("Could not start bulk unsubscribe worker")?;
        self.pending_confirmation = None;
        self.outcomes.clear();
        self.error.clear();
        self.one_click_job = Some(receive);
        self.status = format!("Sending {count} one-click unsubscribe request(s)…");
        Ok(count)
    }

    pub(super) fn poll_one_click(&mut self, archive: &mut Archive) -> Result<bool> {
        let Some(receiver) = &self.one_click_job else {
            return Ok(false);
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.one_click_job = None;
                self.error = "Bulk unsubscribe worker stopped unexpectedly".into();
                return Ok(true);
            },
        };
        self.one_click_job = None;
        let (mut ok_count, mut fail_count, mut archived) = (0usize, 0usize, 0usize);
        for o in &result.outcomes {
            if o.ok {
                ok_count += 1;
                archive.set_subscription_status(&o.sender_key, Some("unsubscribed"), None)?;
                self.selected.remove(&o.sender_key);
                if result.archive_existing {
                    archived += archive_sender_messages(archive, &o.sender_key)?.0;
                }
            } else {
                fail_count += 1;
            }
        }
        self.outcomes = result.outcomes;
        self.status = match (result.archive_existing, archived > 0) {
            (true, true) => format!(
                "Unsubscribed {ok_count} sender(s) ({fail_count} failed); archived {archived} existing message(s)"
            ),
            _ => format!("Unsubscribed {ok_count} sender(s) ({fail_count} failed)"),
        };
        self.refresh(archive)?;
        Ok(true)
    }

    pub(super) fn start_backfill(
        &mut self,
        root: PathBuf,
        writer: Option<ArchiveWriterHandle>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> bool {
        if self.backfill_job.is_some() || self.backfill_remaining == 0 {
            return false;
        }
        let (send, receive) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("moonmail-sub-backfill".into())
            .spawn(move || {
                let res = run_backfill_batch(&root, writer.as_ref(), BACKFILL_BATCH)
                    .map_err(|e| format!("{e:#}"));
                let _ = send.send(res);
                wake();
            });
        if spawned.is_err() {
            return false;
        }
        self.backfill_job = Some(receive);
        true
    }

    pub(super) fn poll_backfill(&mut self, archive: &Archive) -> Result<bool> {
        let Some(receiver) = &self.backfill_job else {
            return Ok(false);
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.backfill_job = None;
                return Ok(false);
            },
        };
        self.backfill_job = None;
        let Ok(batch) = result else {
            tracing::warn!("subscription backfill batch failed");
            return Ok(false);
        };
        self.backfill_remaining = batch.remaining;
        if batch.processed == 0 {
            return Ok(false);
        }
        self.refresh(archive)?;
        Ok(true)
    }

    pub(super) fn web_unsubscribe_url(&self, sender_key: &str) -> Result<String> {
        let item = self
            .items
            .iter()
            .find(|i| i.sender_key == sender_key)
            .context("Sender not found in current view")?;
        let raw = item
            .web_url
            .as_deref()
            .context("This sender offers no web unsubscribe page")?;
        crate::reader_resources::external_url(raw).context("Unsupported unsubscribe URL")
    }

    pub(super) fn build_mailto_draft(
        &self,
        sender_key: &str,
        fallback_account: &str,
    ) -> Result<Draft> {
        let item = self
            .items
            .iter()
            .find(|i| i.sender_key == sender_key)
            .context("Sender not found in current view")?;
        let mailto = item
            .mailto
            .as_ref()
            .context("This sender offers no mailto unsubscribe address")?;
        let account = moonmail_network::validate_address(&item.latest_account)
            .map(|()| item.latest_account.clone())
            .unwrap_or_else(|_| fallback_account.to_owned());
        Ok(Draft {
            id: uuid::Uuid::new_v4().to_string(),
            account,
            recipients: mailto.to.clone(),
            subject: mailto.subject.clone(),
            body: mailto.body.clone(),
            ..Default::default()
        })
    }

    pub(super) fn snapshot(&self, demo: bool) -> serde_json::Value {
        let selected: Vec<&String> = self.selected.iter().collect();
        json!({
            "items": self.items, "filter": self.filter, "sort": self.sort,
            "selected": selected, "selected_count": self.selected.len(),
            "counts": {
                "unhandled": self.unhandled_count, "rarely_read": self.rarely_read_count,
                "all": self.all_count, "done": self.done_count,
            },
            "pending_confirmation": self.pending_confirmation,
            "running": self.one_click_job.is_some(),
            "backfill_remaining": self.backfill_remaining,
            "outcomes": self.outcomes, "status": self.status, "error": self.error, "demo": demo,
        })
    }

    fn resolve_keys(&self, explicit: &[String]) -> Vec<String> {
        if !explicit.is_empty() {
            return explicit.to_vec();
        }
        self.selected.iter().cloned().collect()
    }

    fn resolve_summaries(
        &self,
        archive: &Archive,
        keys: &[String],
    ) -> Result<Vec<SubscriptionSummary>> {
        let want: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
        let mut found: Vec<_> = self
            .items
            .iter()
            .filter(|i| want.contains(i.sender_key.as_str()))
            .cloned()
            .collect();
        if found.len() >= want.len() {
            return Ok(found);
        }
        let q = SubscriptionQuery {
            filter: SubscriptionFilter::All,
            sort: self.sort,
            limit: 1000,
        };
        for item in archive.subscriptions(&q)? {
            if want.contains(item.sender_key.as_str())
                && !found.iter().any(|x| x.sender_key == item.sender_key)
            {
                found.push(item);
            }
        }
        Ok(found)
    }
}

fn matches_filter(item: &SubscriptionSummary, filter: SubscriptionFilter) -> bool {
    match filter {
        SubscriptionFilter::Unhandled => item.status.is_none(),
        SubscriptionFilter::RarelyRead => item.rarely_read,
        SubscriptionFilter::All => true,
        SubscriptionFilter::Approved => item.status.as_deref() == Some("approved"),
        SubscriptionFilter::Unsubscribed => item.status.as_deref() == Some("unsubscribed"),
        SubscriptionFilter::Done => item.status.is_some(),
    }
}

fn archive_sender_messages(archive: &mut Archive, sender_key: &str) -> Result<(usize, usize)> {
    let ids = archive.subscription_message_ids(sender_key, true, MAX_ARCHIVE_PER_SENDER)?;
    let (mut queued, mut skipped) = (0usize, 0usize);
    let target = MoveTarget::Role(MailboxRole::Archive);
    for chunk in ids.chunks(TRANSFER_BATCH) {
        if let Ok(moved) = archive.queue_moves(chunk, None, target) {
            queued += moved;
            continue;
        }
        for id in chunk {
            match archive.queue_moves(&[*id], None, target) {
                Ok(moved) => queued += moved,
                Err(_) => skipped += 1,
            }
        }
    }
    Ok((queued, skipped))
}

fn extract_backfill_batch(
    archive: &Archive,
    blobs: &FileBlobs,
    limit: usize,
) -> Result<
    Vec<(
        moonmail_core::MessageId,
        Option<moonmail_store::subscriptions::ExtractedSubscription>,
    )>,
> {
    let work = archive.subscription_backfill_work(limit)?;
    let mut batch = Vec::with_capacity(work.len());
    for item in work {
        let raw = blobs.get(&item.blob)?;
        batch.push((
            item.message_id,
            extract_subscription(&raw, &item.sender, &item.address),
        ));
    }
    Ok(batch)
}

fn run_backfill_batch(
    root: &Path,
    writer: Option<&ArchiveWriterHandle>,
    limit: usize,
) -> Result<BackfillBatchResult> {
    let reader = Archive::open_read_only(root)?;
    let batch = extract_backfill_batch(&reader, &FileBlobs::new(root), limit)?;
    let processed = batch.len();
    if processed == 0 {
        return Ok(BackfillBatchResult {
            processed: 0,
            remaining: 0,
        });
    }
    match writer {
        Some(writer) => writer.write_low(move |a| a.record_subscription_backfill(&batch))?,
        None => Archive::open(root)?.record_subscription_backfill(&batch)?,
    }
    Ok(BackfillBatchResult {
        processed,
        remaining: reader.subscription_backfill_remaining()?,
    })
}

pub(super) fn backfill_step(
    archive: &mut Archive,
    blobs: &FileBlobs,
    limit: usize,
) -> Result<usize> {
    let batch = extract_backfill_batch(archive, blobs, limit)?;
    let count = batch.len();
    archive.record_subscription_backfill(&batch)?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonmail_core::MailPredicate,
        moonmail_store::IncomingMessage,
        std::sync::atomic::{AtomicUsize, Ordering},
    };

    struct Env {
        dir: tempfile::TempDir,
        blobs: FileBlobs,
        archive: Archive,
        email: &'static str,
        inbox: i64,
    }

    impl Env {
        fn new(email: &'static str) -> Result<Self> {
            let dir = tempfile::tempdir()?;
            let blobs = FileBlobs::new(dir.path());
            let archive = Archive::open(dir.path())?;
            let inbox = archive.mailbox(email, "INBOX")?;
            archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
            Ok(Self {
                dir,
                blobs,
                archive,
                email,
                inbox,
            })
        }

        fn seed(
            &mut self,
            origin: &str,
            seen: bool,
            ts: i64,
            from: (&str, &str),
            hdrs: &str,
        ) -> Result<()> {
            let raw = format!(
                "From: {} <{}>\r\nTo: {}\r\nSubject: {origin}\r\nMessage-ID: <{origin}@x>\r\n{hdrs}\r\nBody",
                from.0, from.1, self.email
            );
            let id = self.archive.ingest(
                &moonmail_mime::StalwartParser::default(),
                &self.blobs,
                IncomingMessage {
                    account: self.email,
                    mailbox: self.inbox,
                    origin,
                    epoch: 0,
                    uid: None,
                    seen,
                    starred: false,
                    received_at: ts,
                    raw: raw.as_bytes(),
                },
            )?;
            if let Some(sub) = extract_subscription(raw.as_bytes(), from.0, from.1) {
                self.archive.record_message_subscription(id, &sub)?;
            }
            Ok(())
        }
    }

    #[test]
    fn confirmation_separates_methods_and_readonly_accounts_cannot_fire_one_click_posts()
    -> Result<()> {
        let mut env = Env::new("reader@example.org")?;
        let mut account = Account::fastmail(env.email)?;
        account.read_only = true;
        account.save(env.dir.path())?;

        let oc = ("Promo", "promo@oneclick.example");
        for i in 1..=3 {
            let h = format!(
                "List-Unsubscribe: <https://unsub.oneclick.example/u/{i}>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n"
            );
            env.seed(&format!("oc{i}"), false, 100 + i, oc, &h)?;
        }
        let w = ("Blog", "news@blog.example");
        let m = ("Club", "club@club.example");
        let l = ("Dev", "dev@lists.example");
        env.seed(
            "w1",
            true,
            200,
            w,
            "List-Unsubscribe: <https://blog.example/unsub>\r\n",
        )?;
        env.seed(
            "m1",
            true,
            300,
            m,
            "List-Unsubscribe: <mailto:leave@club.example?subject=Bye>\r\n",
        )?;
        env.seed("l1", true, 400, l, "List-Id: Dev <dev.lists.example>\r\n")?;

        let mut state = SubscriptionsState::default();
        state.refresh(&env.archive)?;
        assert_eq!((state.items.len(), state.rarely_read_count), (4, 1));
        let keys: Vec<_> = state.items.iter().map(|i| i.sender_key.clone()).collect();
        let p = state
            .prepare_confirmation(&env.archive, &keys, true)?
            .clone();
        assert_eq!(p.hosts, vec!["unsub.oneclick.example"]);
        assert_eq!(
            (
                p.one_click.len(),
                p.web.len(),
                p.mailto.len(),
                p.no_method.len(),
                p.existing_inbox_count
            ),
            (1, 1, 1, 1, 6)
        );
        assert_eq!(p.web[0].sender_key, w.1);
        assert_eq!(p.mailto[0].sender_key, m.1);
        assert_eq!(p.no_method[0].sender_key, "dev.lists.example");

        let calls = Arc::new(AtomicUsize::new(0));
        let try_confirm = |s: &mut SubscriptionsState, hosts: &[String], demo: bool| {
            let c = Arc::clone(&calls);
            s.confirm_one_click_with(env.dir.path(), hosts, demo, Arc::new(|| {}), move |_, _| {
                c.fetch_add(1, Ordering::SeqCst);
                Ok(200)
            })
        };
        assert!(try_confirm(&mut state, &["other.example".into()], false).is_err());
        assert!(try_confirm(&mut state, &p.hosts, false).is_err());
        assert_eq!(
            (calls.load(Ordering::SeqCst), state.is_running()),
            (0, false)
        );

        account.read_only = false;
        account.save(env.dir.path())?;
        assert!(try_confirm(&mut state, &p.hosts, true).is_err());
        Ok(())
    }

    #[test]
    fn select_rarely_read_approve_and_auto_archive_rule_creation() -> Result<()> {
        let mut env = Env::new("me@example.org")?;
        let arch = env.archive.mailbox(env.email, "Archive")?;
        env.archive
            .mailbox_server_role(arch, Some(MailboxRole::Archive))?;
        let noisy = ("Alerts", "alerts@noisy.example");
        let good = ("Digest", "digest@good.example");
        for i in 1..=4 {
            let h = format!(
                "List-Id: Alerts <alerts.noisy.example>\r\nList-Unsubscribe: <https://noisy.example/u/{i}>\r\n"
            );
            env.seed(&format!("a{i}"), false, 100 + i, noisy, &h)?;
        }
        env.seed(
            "g1",
            true,
            200,
            good,
            "List-Unsubscribe: <https://good.example/u>\r\n",
        )?;

        let mut state = SubscriptionsState::default();
        state.refresh(&env.archive)?;
        assert_eq!(state.select_rarely_read(), 1);
        assert!(state.selected.contains("alerts.noisy.example"));

        let auto = state.auto_archive_future(&mut env.archive, &[], true)?;
        assert_eq!((auto.rules_linked, auto.messages_queued), (1, 4));
        let rules = env.archive.keyword_rules()?;
        assert_eq!(rules.len(), 1);
        assert_eq!(
            (rules[0].mailbox, rules[0].destination),
            (env.inbox, Some(arch))
        );
        assert_eq!(
            rules[0].predicate,
            MailPredicate::List("alerts.noisy.example".into())
        );

        state.approve(&mut env.archive, &[good.1.into()])?;
        let snap = state.snapshot(false);
        assert_eq!(snap["counts"]["unhandled"], 0);
        assert_eq!(snap["counts"]["done"], 2);
        Ok(())
    }
}
