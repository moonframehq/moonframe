//! Provider state, handlers, and snapshot helpers for Reply Zero.
//!
//! Kept self-contained so the coordinator can wire it into `provider.rs`,
//! `provider_actions.rs`, `provider_snapshot.rs`, and `action.rs` in a few lines.

#![allow(dead_code)]

use {
    super::*,
    moonmail_store::reply_zero::{
        ReplySource, ReplyState, ReplyThreadItem, ReplyZeroCounts, ReplyZeroSettings,
    },
};

const DEFAULT_LIST_LIMIT: usize = 200;

/// Cached Reply Zero UI state held on `Mail`.
#[derive(Clone, Debug)]
pub(super) struct ReplyZeroState {
    pub(super) tab: ReplyState,
    pub(super) counts: ReplyZeroCounts,
    pub(super) items: Vec<ReplyThreadItem>,
    pub(super) settings: ReplyZeroSettings,
    pub(super) banner: Option<ReplyThreadItem>,
    pub(super) loaded: bool,
}

impl Default for ReplyZeroState {
    fn default() -> Self {
        Self {
            tab: ReplyState::ToReply,
            counts: ReplyZeroCounts::default(),
            items: Vec::new(),
            settings: ReplyZeroSettings::default(),
            banner: None,
            loaded: false,
        }
    }
}

impl ReplyZeroState {
    pub(super) fn now_secs() -> i64 {
        chrono::Utc::now().timestamp()
    }

    /// Reload counts, settings, active tab list, and selected message banner.
    pub(super) fn refresh(&mut self, archive: &Archive, selected: Option<MessageId>) -> Result<()> {
        let now = Self::now_secs();
        let active_tab = match self.tab {
            ReplyState::AwaitingReply => ReplyState::AwaitingReply,
            ReplyState::ToReply | ReplyState::None => ReplyState::ToReply,
        };
        self.tab = active_tab;
        self.settings = archive.reply_zero_settings()?;
        self.counts = archive.reply_zero_counts(now)?;
        self.items = archive.reply_zero_list(active_tab, now, DEFAULT_LIST_LIMIT)?;
        self.banner = match selected {
            Some(id) => archive.reply_zero_for_message(id, now)?,
            None => None,
        };
        self.loaded = true;
        Ok(())
    }

    /// Lightweight banner-only refresh when the user selects another message.
    pub(super) fn refresh_banner(
        &mut self,
        archive: &Archive,
        selected: Option<MessageId>,
    ) -> Result<()> {
        let now = Self::now_secs();
        self.banner = match selected {
            Some(id) => archive.reply_zero_for_message(id, now)?,
            None => None,
        };
        Ok(())
    }

    /// Run bounded thread backfill and refresh the cached view.
    pub(super) fn rebuild_and_refresh(
        &mut self,
        archive: &mut Archive,
        selected: Option<MessageId>,
    ) -> Result<usize> {
        let evaluated = archive.rebuild_reply_threads()?;
        self.refresh(archive, selected)?;
        Ok(evaluated)
    }

    pub(super) fn set_tab(
        &mut self,
        archive: &Archive,
        tab: ReplyState,
        selected: Option<MessageId>,
    ) -> Result<()> {
        self.tab = match tab {
            ReplyState::AwaitingReply => ReplyState::AwaitingReply,
            ReplyState::ToReply | ReplyState::None => ReplyState::ToReply,
        };
        self.refresh(archive, selected)
    }

    pub(super) fn mark_done(
        &mut self,
        archive: &mut Archive,
        account: &str,
        thread_ref: &str,
        selected: Option<MessageId>,
    ) -> Result<bool> {
        let changed = archive.mark_reply_thread_done(account, thread_ref)?;
        self.refresh(archive, selected)?;
        Ok(changed)
    }

    pub(super) fn set_state(
        &mut self,
        archive: &mut Archive,
        account: &str,
        thread_ref: &str,
        state: ReplyState,
        reason: &str,
        selected: Option<MessageId>,
    ) -> Result<()> {
        archive.set_reply_thread_state(account, thread_ref, state, ReplySource::Manual, reason)?;
        self.refresh(archive, selected)
    }

    pub(super) fn snooze(
        &mut self,
        archive: &mut Archive,
        account: &str,
        thread_ref: &str,
        until_secs: i64,
        selected: Option<MessageId>,
    ) -> Result<bool> {
        let changed = archive.snooze_reply_thread(account, thread_ref, until_secs)?;
        self.refresh(archive, selected)?;
        Ok(changed)
    }

    pub(super) fn save_settings(
        &mut self,
        archive: &mut Archive,
        settings: &ReplyZeroSettings,
        selected: Option<MessageId>,
    ) -> Result<()> {
        let include_cc_changed = self.settings.include_cc != settings.include_cc;
        archive.save_reply_zero_settings(settings)?;
        if include_cc_changed {
            archive.rebuild_reply_threads()?;
        }
        self.refresh(archive, selected)
    }

    /// Serialize Reply Zero state into the Luau provider snapshot (`mail.reply_zero`).
    pub(super) fn write_snapshot(&self, snapshot: &mut serde_json::Value) {
        snapshot["reply_zero"] = json!({
            "tab": self.tab.as_str(),
            "counts": self.counts,
            "items": self.items,
            "settings": self.settings,
            "banner": self.banner,
            "loaded": self.loaded,
        });
    }
}

fn data_str<'a>(message: &'a Data, key: &str) -> &'a str {
    message.get(key).and_then(Data::as_str).unwrap_or_default()
}

fn data_u32(message: &Data, key: &str, fallback: u32) -> u32 {
    message
        .get(key)
        .and_then(Data::as_i64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(fallback)
}

fn data_bool(message: &Data, key: &str, fallback: bool) -> bool {
    message.get(key).and_then(Data::as_bool).unwrap_or(fallback)
}

/// Dispatch Reply Zero provider actions against a `ReplyZeroState` and `Archive`.
/// Returns an optional user-facing status line for `Mail::status`.
pub(super) fn handle_action(
    state: &mut ReplyZeroState,
    archive: &mut Archive,
    selected: Option<MessageId>,
    action: &str,
    message: &Data,
) -> Result<Option<String>> {
    match action {
        "reply_zero_open" => {
            if let Some(tab) = ReplyState::parse(data_str(message, "tab"))
                && tab != ReplyState::None
            {
                state.tab = tab;
            }
            if archive.reply_zero_needs_backfill()? {
                let count = state.rebuild_and_refresh(archive, selected)?;
                Ok(Some(format!(
                    "Reply Zero refreshed ({count} threads checked)"
                )))
            } else {
                archive.reply_zero_sync_dirty()?;
                state.refresh(archive, selected)?;
                Ok(None)
            }
        },
        "reply_zero_refresh" => {
            if let Some(tab) = ReplyState::parse(data_str(message, "tab"))
                && tab != ReplyState::None
            {
                state.tab = tab;
            }
            let count = state.rebuild_and_refresh(archive, selected)?;
            Ok(Some(format!(
                "Reply Zero refreshed ({count} threads checked)"
            )))
        },
        "reply_zero_tab" => {
            let tab = ReplyState::parse(data_str(message, "tab")).unwrap_or(ReplyState::ToReply);
            if !state.loaded && archive.reply_zero_needs_backfill()? {
                state.tab = tab;
                state.rebuild_and_refresh(archive, selected)?;
            } else {
                archive.reply_zero_sync_dirty()?;
                state.set_tab(archive, tab, selected)?;
            }
            Ok(None)
        },
        "reply_zero_done" => {
            let account = data_str(message, "account");
            let thread_ref = data_str(message, "thread_ref");
            anyhow::ensure!(
                !account.is_empty() && !thread_ref.is_empty(),
                "Missing thread identity"
            );
            state.mark_done(archive, account, thread_ref, selected)?;
            Ok(Some("Marked thread done".into()))
        },
        "reply_zero_set_state" => {
            let account = data_str(message, "account");
            let thread_ref = data_str(message, "thread_ref");
            let target = ReplyState::parse(data_str(message, "state"))
                .context("Invalid Reply Zero state")?;
            let reason = data_str(message, "reason");
            anyhow::ensure!(
                !account.is_empty() && !thread_ref.is_empty(),
                "Missing thread identity"
            );
            state.set_state(archive, account, thread_ref, target, reason, selected)?;
            Ok(Some(match target {
                ReplyState::ToReply => "Moved thread to To Reply".into(),
                ReplyState::AwaitingReply => "Moved thread to Awaiting Reply".into(),
                ReplyState::None => "Cleared thread from Reply Zero".into(),
            }))
        },
        "reply_zero_snooze" => {
            let account = data_str(message, "account");
            let thread_ref = data_str(message, "thread_ref");
            anyhow::ensure!(
                !account.is_empty() && !thread_ref.is_empty(),
                "Missing thread identity"
            );
            let until = message
                .get("until")
                .and_then(Data::as_i64)
                .unwrap_or_else(|| {
                    let days = i64::from(data_u32(message, "days", 1).clamp(1, 90));
                    ReplyZeroState::now_secs() + days * 86_400
                });
            state.snooze(archive, account, thread_ref, until, selected)?;
            Ok(Some("Snoozed follow-up reminder".into()))
        },
        "reply_zero_settings" => {
            let current = archive.reply_zero_settings()?;
            let next = ReplyZeroSettings {
                enabled: data_bool(message, "enabled", current.enabled),
                to_reply_days: data_u32(message, "to_reply_days", current.to_reply_days)
                    .clamp(1, 365),
                awaiting_days: data_u32(message, "awaiting_days", current.awaiting_days)
                    .clamp(1, 365),
                include_cc: data_bool(message, "include_cc", current.include_cc),
            };
            state.save_settings(archive, &next, selected)?;
            Ok(Some("Saved Reply Zero thresholds".into()))
        },
        _ => bail!("Unknown Reply Zero action `{action}`"),
    }
}

impl Mail {
    /// Refresh the loaded Reply Zero view on background mail publishes, routing
    /// any pending dirty-account recomputes through `ArchiveWriter` so the
    /// read-only `self.archive` connection never attempts writes.
    pub(super) fn refresh_reply_zero_if_loaded(&mut self) {
        if !self.reply_zero.loaded {
            return;
        }
        let selected = self.selected.as_ref().map(|d| d.summary.id);
        let dirty = self
            .archive
            .as_ref()
            .is_some_and(|archive| archive.reply_zero_has_dirty().unwrap_or(false));
        if dirty
            && let Err(error) = self.write_high("reply_zero_sync_dirty", |archive| {
                archive.reply_zero_sync_dirty()
            })
        {
            self.error = format!("{error:#}");
        }
        if let Some(archive) = self.archive.as_ref()
            && let Err(error) = self.reply_zero.refresh(archive, selected)
        {
            self.error = format!("{error:#}");
        }
    }

    /// Draft a reply/follow-up for any Reply Zero row's `message_id` without
    /// requiring that message to already be open in the reader.
    pub(super) fn reply_zero_follow_up(&mut self, message_id: MessageId) -> Result<()> {
        let archive = self.archive()?;
        let detail = archive.detail(message_id)?;
        let configured = self.configured_account()?;
        let headers = match archive.cached_reply_headers(message_id)? {
            Some(headers) => headers,
            None => archive.reply_headers(
                message_id,
                &moonmail_mime::StalwartParser::default(),
                &FileBlobs::new(&self.root),
            )?,
        };
        let original = archive.message_account(message_id)?;
        let account = if moonmail_network::validate_address(&original).is_ok() {
            original
        } else {
            configured
        };
        let identities = archive.identities(&account)?;
        let identity = self.choose_reply_identity(
            &account,
            &identities,
            Some(&headers),
            Some(message_id),
            None,
        )?;
        let mut draft = if let Some(account_config) = Account::load_for(&self.root, &account)? {
            moonmail_network::compose_reply_for_account(
                &detail,
                headers,
                &account_config,
                moonmail_network::ReplyMode::Sender,
                &identities,
            )?
        } else {
            moonmail_network::compose_reply_with_identities(
                &detail,
                headers,
                &account,
                moonmail_network::ReplyMode::Sender,
                &identities,
            )?
        };
        draft.identity = identity;
        moonmail_network::insert_signature(&mut draft);
        draft.id = uuid::Uuid::new_v4().to_string();
        self.preferences.security.pin_encryption(&mut draft);
        let to_save = draft.clone();
        self.write_high("save_draft", move |archive| archive.save_draft(&to_save))?;
        self.draft = Some(draft);
        self.draft_before = None;
        self.suggestions = None;
        self.status = "Follow-up draft ready".into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use {super::*, moonmail_mime::StalwartParser, moonmail_store::IncomingMessage};

    #[test]
    fn provider_reply_zero_actions_and_snapshot_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let inbox = archive.mailbox("me@example.org", "INBOX")?;
        let old = ReplyZeroState::now_secs() - 8 * 86_400;
        let msg_id = archive.ingest(
            &StalwartParser::default(),
            &blobs,
            IncomingMessage {
                account: "me@example.org",
                mailbox: inbox,
                origin: "rz-1",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <rz-1@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Q1 plan\r\n\r\nAny thoughts?",
            },
        )?;

        let mut state = ReplyZeroState::default();
        let open = Data::map([
            ("action", Data::from("reply_zero_open")),
            ("tab", Data::from("to_reply")),
        ]);
        let open_status = handle_action(
            &mut state,
            &mut archive,
            Some(msg_id),
            "reply_zero_open",
            &open,
        )?;
        assert!(open_status.is_none());
        assert!(state.loaded);
        assert_eq!(state.counts.to_reply, 1);
        assert_eq!(state.counts.to_reply_overdue, 1);
        assert!(state.banner.is_some());

        let refresh = Data::map([
            ("action", Data::from("reply_zero_refresh")),
            ("tab", Data::from("to_reply")),
        ]);
        let status = handle_action(
            &mut state,
            &mut archive,
            Some(msg_id),
            "reply_zero_refresh",
            &refresh,
        )?;
        assert!(status.is_some());

        let mut snap = json!({});
        state.write_snapshot(&mut snap);
        assert_eq!(snap["reply_zero"]["tab"], "to_reply");
        assert_eq!(snap["reply_zero"]["counts"]["to_reply"], 1);
        assert_eq!(
            snap["reply_zero"]["items"]
                .as_array()
                .context("items")?
                .len(),
            1
        );
        assert_eq!(snap["reply_zero"]["banner"]["state"], "to_reply");

        let thread_ref = state.items[0].thread_ref.clone();
        let done = Data::map([
            ("action", Data::from("reply_zero_done")),
            ("account", Data::from("me@example.org")),
            ("thread_ref", Data::from(thread_ref)),
        ]);
        handle_action(
            &mut state,
            &mut archive,
            Some(msg_id),
            "reply_zero_done",
            &done,
        )?;
        assert_eq!(state.counts.to_reply, 0);
        assert!(state.banner.is_none());

        let save = Data::map([
            ("action", Data::from("reply_zero_settings")),
            ("to_reply_days", Data::Integer(5)),
            ("awaiting_days", Data::Integer(4)),
            ("include_cc", Data::Bool(true)),
        ]);
        handle_action(
            &mut state,
            &mut archive,
            Some(msg_id),
            "reply_zero_settings",
            &save,
        )?;
        assert_eq!(state.settings.to_reply_days, 5);
        assert_eq!(state.settings.awaiting_days, 4);
        assert!(state.settings.include_cc);
        Ok(())
    }

    #[test]
    fn reply_zero_follow_up_assigns_uuid_and_targets_external_recipient_for_alias() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let parser = StalwartParser::default();
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let sent = archive.mailbox(acc, "Sent")?;
        archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
        archive.save_identity(&moonmail_store::Identity {
            id: "alias-work".into(),
            account: acc.into(),
            name: "Me Work".into(),
            address: "alias@example.org".into(),
            ..Default::default()
        })?;
        let old = ReplyZeroState::now_secs() - 8 * 86_400;

        let incoming_id = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: inbox,
                origin: "rz-fu-in",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <fu-in@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Proposal\r\n\r\nThoughts?",
            },
        )?;
        let alias_sent_id = archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: sent,
                origin: "rz-fu-alias",
                epoch: 1,
                uid: None,
                seen: true,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <fu-alias@ex>\r\nFrom: Me Work <alias@example.org>\r\nTo: Bob <bob@partner.org>\r\nSubject: Contract\r\n\r\nFollowing up",
            },
        )?;

        let mut mail = Mail::new(dir.path().to_owned(), true);
        mail.attach_test_archive(archive)?;

        // (a) Follow-up assigns a non-empty UUID and persists cleanly to SQLite.
        mail.reply_zero_follow_up(incoming_id)?;
        let first = mail.draft.as_ref().context("first draft")?.clone();
        assert!(!first.id.is_empty(), "draft ID must be assigned");
        assert!(uuid::Uuid::parse_str(&first.id).is_ok());
        assert!(
            first.recipients.contains("alice@client.org"),
            "expected Alice recipient, got `{}`",
            first.recipients
        );
        assert!(mail.archive()?.draft(&first.id)?.is_some());

        // (b) Alias-sent Awaiting Reply follow-up targets external recipient, not the user's alias.
        mail.reply_zero_follow_up(alias_sent_id)?;
        let second = mail.draft.as_ref().context("second draft")?.clone();
        assert!(!second.id.is_empty());
        assert_ne!(second.id, first.id);
        assert!(
            second.recipients.contains("bob@partner.org"),
            "expected external recipient, got `{}`",
            second.recipients
        );
        assert!(
            !second.recipients.contains("alias@example.org"),
            "must not address follow-up to own alias: `{}`",
            second.recipients
        );
        assert!(mail.archive()?.draft(&second.id)?.is_some());
        Ok(())
    }

    #[test]
    fn reply_zero_open_recomputes_after_identity_and_mailbox_role_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut archive = Archive::open(dir.path())?;
        let blobs = FileBlobs::new(dir.path());
        let parser = StalwartParser::default();
        let acc = "me@example.org";
        let inbox = archive.mailbox(acc, "INBOX")?;
        let sent = archive.mailbox(acc, "Sent")?;
        let custom = archive.mailbox(acc, "Triage")?;
        archive.mailbox_server_role(inbox, Some(MailboxRole::Inbox))?;
        archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
        let old = ReplyZeroState::now_secs() - 6 * 86_400;

        // Track one normal To Reply thread so `reply_threads` is already non-empty.
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: inbox,
                origin: "rz-dirty-in",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <dirty-in@ex>\r\nFrom: Alice <alice@client.org>\r\nTo: me@example.org\r\nSubject: Needs answer\r\n\r\nHello?",
            },
        )?;
        // Older sent message from an alias not yet configured as an identity.
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: sent,
                origin: "rz-dirty-alias",
                epoch: 1,
                uid: None,
                seen: true,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <dirty-alias@ex>\r\nFrom: Me Alias <alias@example.org>\r\nTo: Bob <bob@partner.org>\r\nSubject: Alias outreach\r\n\r\nChecking in",
            },
        )?;
        // Incoming message in a custom folder (not Inbox yet).
        archive.ingest(
            &parser,
            &blobs,
            IncomingMessage {
                account: acc,
                mailbox: custom,
                origin: "rz-dirty-role",
                epoch: 1,
                uid: None,
                seen: false,
                starred: false,
                received_at: old,
                raw: b"Message-ID: <dirty-role@ex>\r\nFrom: Carol <carol@vendor.org>\r\nTo: me@example.org\r\nSubject: Custom folder\r\n\r\nPing",
            },
        )?;

        let mut state = ReplyZeroState::default();
        let open = Data::map([("action", Data::from("reply_zero_open"))]);
        handle_action(&mut state, &mut archive, None, "reply_zero_open", &open)?;
        assert_eq!(state.counts.to_reply, 1);
        assert_eq!(state.counts.awaiting_reply, 0);

        // Unchanged second open does zero dirty sync work.
        assert_eq!(archive.reply_zero_sync_dirty()?, 0);

        // Adding the alias marks the account dirty; reopening Reply Zero surfaces the Awaiting Reply thread.
        archive.save_identity(&moonmail_store::Identity {
            id: "alias-1".into(),
            account: acc.into(),
            name: "Me Alias".into(),
            address: "alias@example.org".into(),
            ..Default::default()
        })?;
        handle_action(&mut state, &mut archive, None, "reply_zero_open", &open)?;
        assert_eq!(state.counts.to_reply, 1);
        assert_eq!(state.counts.awaiting_reply, 1);

        // Removing the alias clears the alias-driven Awaiting Reply thread on next open.
        archive.delete_identity(acc, "alias-1")?;
        handle_action(&mut state, &mut archive, None, "reply_zero_open", &open)?;
        assert_eq!(state.counts.awaiting_reply, 0);

        // Promoting the custom folder to Inbox surfaces its To Reply thread on next open.
        archive.set_mailbox_role(custom, Some(MailboxRole::Inbox))?;
        handle_action(&mut state, &mut archive, None, "reply_zero_open", &open)?;
        assert_eq!(state.counts.to_reply, 2);

        // Reassigning the custom folder to Trash removes its thread on next open.
        archive.set_mailbox_role(custom, Some(MailboxRole::Trash))?;
        handle_action(&mut state, &mut archive, None, "reply_zero_open", &open)?;
        assert_eq!(state.counts.to_reply, 1);

        // Verify background refresh on `Mail` (read-only `self.archive` + `ArchiveWriter`)
        // flushes dirty accounts without SQLITE_READONLY errors.
        let mut mail = Mail::new(dir.path().to_owned(), true);
        mail.attach_test_archive(archive)?;
        mail.handle(crate::provider::tests::data(json!({
            "action": "reply_zero_open",
        })))?;
        assert!(mail.reply_zero.loaded);
        assert_eq!(mail.reply_zero.counts.awaiting_reply, 0);

        mail.write_high("save_identity", move |archive| {
            archive.save_identity(&moonmail_store::Identity {
                id: "alias-bg".into(),
                account: acc.into(),
                name: "Me Alias".into(),
                address: "alias@example.org".into(),
                ..Default::default()
            })
        })?;
        assert!(mail.archive()?.reply_zero_has_dirty()?);
        mail.refresh_reply_zero_if_loaded();
        assert!(
            mail.error.is_empty(),
            "background Reply Zero refresh must not fail on read-only archive: {}",
            mail.error
        );
        assert!(!mail.archive()?.reply_zero_has_dirty()?);
        assert_eq!(mail.reply_zero.counts.awaiting_reply, 1);
        Ok(())
    }
}
