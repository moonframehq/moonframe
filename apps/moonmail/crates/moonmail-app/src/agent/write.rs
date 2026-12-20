use {
    super::{
        access::AccessContext,
        args::Args,
        read::page,
        undo::{MoveUndoEntry, UndoPayload},
    },
    anyhow::{Context, Result, bail},
    moonmail_core::{
        BlobStore, MailQuery, MailRepository, MailboxRole, MessageId, canonical_keyword,
    },
    moonmail_network::{Account, Auth, Keychain},
    moonmail_store::{Archive, Capability, Draft, FileBlobs, KeywordRule, MoveTarget},
    serde_json::{Value, json},
    std::{collections::BTreeSet, path::Path},
};

/// The most messages `rule_apply` touches in one call.
const RULE_APPLY_MAX: usize = 5000;

/// Result of a write tool: JSON result, activity summary, primary account, and
/// optional structured undo payload.
pub struct WriteOutcome {
    pub value: Value,
    pub summary: String,
    pub account: String,
    pub undo: Option<UndoPayload>,
}

/// Runs a write after checking per-account capabilities and capturing undo
/// metadata for reversible mutations.
pub fn call(
    root: &Path,
    source: &str,
    access: &AccessContext,
    name: &str,
    args: &Args<'_>,
) -> Result<WriteOutcome> {
    if name == "undo" {
        let action_id = args.required("action_id")?;
        let (value, summary) = super::undo::execute(root, access, action_id, source)?;
        return Ok(WriteOutcome {
            value,
            summary,
            account: String::new(),
            undo: None,
        });
    }
    let mut archive = Archive::open(root)?;
    Ok(match name {
        "set_flag" => {
            let ids = args.messages("ids")?;
            let flag = args.required("flag")?;
            let value = args.boolean("value")?.context("Missing `value`")?;
            let account = require_messages(&archive, access, &ids, Capability::Flags)?;
            let prior: Vec<(u64, bool)> = archive
                .message_flag_states(&ids, flag)?
                .into_iter()
                .map(|(id, was)| (id.0, was))
                .collect();
            let count = archive.set_flags(&ids, flag, value)?;
            let what = match (flag, value) {
                ("seen", true) => "read",
                ("seen", false) => "unread",
                (_, true) => "flagged",
                (_, false) => "unflagged",
            };
            WriteOutcome {
                value: json!({ "updated": count }),
                summary: format!("Marked {count} message(s) {what}"),
                account,
                undo: Some(UndoPayload::Flags {
                    flag: flag.to_owned(),
                    prior,
                }),
            }
        },
        "set_keyword" => {
            let ids = args.messages("ids")?;
            let keyword = args.required("keyword")?;
            let value = args.boolean("value")?.unwrap_or(true);
            let account = require_messages(&archive, access, &ids, Capability::Flags)?;
            let canonical = canonical_keyword(keyword).context("Invalid IMAP keyword atom")?;
            let mut prior = Vec::with_capacity(ids.len());
            let unique_ids: BTreeSet<MessageId> = ids.iter().copied().collect();
            for id in unique_ids {
                let had = archive.message_keywords(id)?.contains(&canonical);
                prior.push((id.0, had));
            }
            let count = archive.set_keywords(&ids, keyword, value)?;
            let verb = if value { "Tagged" } else { "Untagged" };
            WriteOutcome {
                value: json!({ "updated": count }),
                summary: format!("{verb} {count} message(s) `{keyword}`"),
                account,
                undo: Some(UndoPayload::Keyword {
                    keyword: canonical,
                    prior,
                }),
            }
        },
        "move" => {
            let ids = args.messages("ids")?;
            let to = args.token("to").context("Missing `to`")?;
            let move_target = target(&to)?;
            let is_trash = is_trash_target(&archive, move_target)?;
            let cap = if is_trash {
                Capability::Trash
            } else {
                Capability::Move
            };
            let account = require_messages(&archive, access, &ids, cap)?;
            if let MoveTarget::Folder(dest_id) = move_target {
                let dest = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == dest_id)
                    .context("No destination folder with that ID")?;
                access.require(&dest.account, cap)?;
            }
            let from_arg = args.integer("from")?;
            let unique_ids: Vec<MessageId> = ids
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut before_folders = Vec::with_capacity(unique_ids.len());
            for &id in &unique_ids {
                before_folders.push((id, archive.message_mailbox_ids(id)?));
            }
            let before_op_id = archive.latest_move_operation_id()?;
            let count = archive.queue_moves(&ids, from_arg, move_target)?;
            let created_ops = archive.move_operations_after(before_op_id)?;
            let mut move_undos = Vec::new();
            if !created_ops.is_empty() {
                for (op_id, msg_id, src_id, dst_id) in created_ops {
                    move_undos.push(MoveUndoEntry {
                        message_id: msg_id.0,
                        operation_id: Some(op_id),
                        from_mailbox: src_id,
                        to_mailbox: dst_id,
                    });
                }
            } else {
                // Local/demo moves complete immediately without a move_operations row.
                for (msg_id, prior_folders) in before_folders {
                    let after_folders = archive.message_mailbox_ids(msg_id)?;
                    let src = from_arg
                        .filter(|id| prior_folders.contains(id))
                        .or_else(|| {
                            prior_folders
                                .iter()
                                .copied()
                                .find(|id| !after_folders.contains(id))
                        });
                    let dst = after_folders
                        .iter()
                        .copied()
                        .find(|id| !prior_folders.contains(id));
                    if let (Some(from_mailbox), Some(to_mailbox)) = (src, dst) {
                        move_undos.push(MoveUndoEntry {
                            message_id: msg_id.0,
                            operation_id: None,
                            from_mailbox,
                            to_mailbox,
                        });
                    }
                }
            }
            let undo = (!move_undos.is_empty()).then_some(UndoPayload::Move {
                moves: move_undos,
                was_trash: is_trash,
            });
            WriteOutcome {
                value: json!({ "moved": count, "note": "Moved locally; the server follows when the app syncs" }),
                summary: format!("Moved {count} message(s) to {to}"),
                account,
                undo,
            }
        },
        "rule_save" => {
            let mailbox = args.required_integer("mailbox")?;
            let folder = archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == mailbox)
                .context("No folder with that ID")?;
            access.require(&folder.account, Capability::Rules)?;
            let account = folder.account.clone();
            let source = args.text("query").unwrap_or_default();
            let predicate = if source.trim().is_empty() {
                moonmail_core::MailPredicate::Account(folder.account)
            } else {
                moonmail_search::parse_query(source)?
            };
            let rule = KeywordRule {
                id: args.integer("id")?.unwrap_or(0),
                revision: args.integer("revision")?.unwrap_or(0),
                mailbox,
                name: args.required("name")?.trim().into(),
                source: source.into(),
                predicate,
                destination: args.integer("destination")?,
                keyword: args.text("keyword").unwrap_or_default().into(),
                value: args.boolean("value")?.unwrap_or(true),
                enabled: args.boolean("enabled")?.unwrap_or(true),
            };
            let id = archive.save_keyword_rule(&rule)?;
            WriteOutcome {
                value: json!({ "id": id, "note": "Applies to messages entering the folder from now on; rule_apply runs it on current ones" }),
                summary: format!("Saved rule “{}” on {}", rule.name, folder.name),
                account,
                undo: None,
            }
        },
        "rule_delete" => {
            let id = args.required_integer("id")?;
            let rule = archive
                .keyword_rules()?
                .into_iter()
                .find(|rule| rule.id == id)
                .context("No rule with that ID")?;
            let folder = archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == rule.mailbox)
                .context("No folder for that rule")?;
            access.require(&folder.account, Capability::Rules)?;
            archive.delete_keyword_rule(id, args.required_integer("revision")?)?;
            WriteOutcome {
                value: json!({ "deleted": id }),
                summary: format!("Deleted rule {id}"),
                account: folder.account,
                undo: None,
            }
        },
        "rule_apply" => {
            let id = args.required_integer("id")?;
            let rule = archive
                .keyword_rules()?
                .into_iter()
                .find(|rule| rule.id == id)
                .context("No rule with that ID")?;
            let folder = archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == rule.mailbox)
                .context("No folder for that rule")?;
            access.require(&folder.account, Capability::Rules)?;
            let ids = folder_matches(root, &mut archive, &rule)?;
            let mut applied = 0;
            for chunk in ids.chunks(100) {
                applied += archive.apply_keyword_rule(rule.id, rule.revision, chunk)?;
            }
            WriteOutcome {
                value: json!({ "matched": ids.len(), "applied": applied, "capped": ids.len() == RULE_APPLY_MAX }),
                summary: format!("Ran rule “{}” on {applied} message(s)", rule.name),
                account: folder.account,
                undo: None,
            }
        },
        "save_search" => {
            access.require_any(Capability::Rules)?;
            let name = args.required("name")?.trim();
            let source = args.required("query")?;
            let predicate = moonmail_search::parse_query(source)?;
            let id = archive.save_search(name, source, &predicate)?;
            WriteOutcome {
                value: json!({ "id": id }),
                summary: format!("Saved search “{name}”"),
                account: String::new(),
                undo: None,
            }
        },
        "delete_search" => {
            access.require_any(Capability::Rules)?;
            let id = args.required_integer("id")?;
            let name = archive.saved_search(id)?.name;
            archive.delete_search(id)?;
            WriteOutcome {
                value: json!({ "deleted": id }),
                summary: format!("Deleted saved search “{name}”"),
                account: String::new(),
                undo: None,
            }
        },
        "create_draft" => {
            if let Some(reply_id) = args.integer("reply_to")?.or(args.integer("forward_of")?) {
                anyhow::ensure!(reply_id > 0, "Message ID must be positive");
                let msg_account = archive.message_account(MessageId(reply_id as u64))?;
                access.require(&msg_account, Capability::Read)?;
            }
            let draft = draft(root, &archive, args)?;
            access.require(&draft.account, Capability::Draft)?;
            archive.save_draft(&draft)?;
            let opened = if args.boolean("open")?.unwrap_or(true) {
                let summary = format!("Opened draft “{}”", draft.subject);
                Some(super::requests::queue(
                    &archive,
                    source,
                    "open_draft",
                    &draft.id,
                    &summary,
                )?)
            } else {
                None
            };
            let draft_id = draft.id.clone();
            WriteOutcome {
                value: json!({ "id": draft.id, "to": draft.recipients, "subject": draft.subject,
                    "opened": opened.is_some(),
                    "note": "Saved as a draft; send_draft sends it" }),
                summary: format!("Drafted “{}”", draft.subject),
                account: draft.account,
                undo: Some(UndoPayload::DraftCreated { draft_id }),
            }
        },
        "update_draft" => {
            let id = args.required("id")?;
            let previous = archive.draft(id)?.context("No draft with that ID")?;
            access.require(&previous.account, Capability::Draft)?;
            let mut draft = previous.clone();
            anyhow::ensure!(
                draft.redirect.is_none(),
                "Redirected messages cannot be edited"
            );
            for (key, field) in [
                ("to", &mut draft.recipients),
                ("cc", &mut draft.cc),
                ("bcc", &mut draft.bcc),
                ("subject", &mut draft.subject),
                ("body", &mut draft.body),
            ] {
                if let Some(value) = args.text(key) {
                    *field = value.into();
                }
            }
            if let Some(more) = args.text("append") {
                if !draft.body.is_empty() && !draft.body.ends_with('\n') {
                    draft.body.push('\n');
                }
                draft.body.push_str(more);
            }
            archive.save_draft(&draft)?;
            // A send waiting for the user was for the draft as it was.
            let cancelled = archive.expire_requests(
                "send",
                id,
                "The assistant changed the draft afterwards",
            )?;
            WriteOutcome {
                value: json!({ "id": id, "cancelled_send_requests": cancelled }),
                summary: format!("Edited draft “{}”", draft.subject),
                account: draft.account,
                undo: Some(UndoPayload::DraftUpdated {
                    previous: Box::new(previous),
                }),
            }
        },
        "delete_draft" => {
            let id = args.required("id")?;
            let previous = archive.draft(id)?.context("No draft with that ID")?;
            access.require(&previous.account, Capability::Draft)?;
            archive.discard_draft(id)?;
            archive.expire_requests("open_draft", id, "The draft was discarded")?;
            archive.expire_requests("send", id, "The draft was discarded")?;
            let subject = previous.subject.clone();
            let account = previous.account.clone();
            WriteOutcome {
                value: json!({ "deleted": id }),
                summary: format!("Discarded draft “{subject}”"),
                account,
                undo: Some(UndoPayload::DraftDeleted {
                    previous: Box::new(previous),
                }),
            }
        },
        "delete_folder" => {
            let id = args.required_integer("id")?;
            let folder = archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == id)
                .context("No folder with that ID")?;
            access.require(&folder.account, Capability::Folders)?;
            folder_edit(
                root,
                &mut archive,
                &folder.account,
                moonmail_store::FolderEdit::Delete(id),
            )?;
            WriteOutcome {
                value: json!({ "deleted": id, "note": "Local folders go at once; server folders on the next sync" }),
                summary: format!("Deleted folder {} ({} messages)", folder.name, folder.total),
                account: folder.account,
                undo: None,
            }
        },
        "copy" => {
            let ids = args.messages("ids")?;
            let to = args.token("to").context("Missing `to`")?;
            let move_target = target(&to)?;
            let account = require_messages(&archive, access, &ids, Capability::Move)?;
            if let MoveTarget::Folder(dest_id) = move_target {
                let dest = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == dest_id)
                    .context("No destination folder with that ID")?;
                access.require(&dest.account, Capability::Move)?;
            }
            let count = archive.queue_copies(&ids, args.integer("from")?, move_target)?;
            WriteOutcome {
                value: json!({ "copied": count }),
                summary: format!("Copied {count} message(s) to {to}"),
                account,
                undo: None,
            }
        },
        "mark_thread" => {
            let id = args.message("id")?;
            let read = args.boolean("read")?.context("Missing `read`")?;
            let account = archive.message_account(id)?;
            access.require(&account, Capability::Flags)?;
            let prior: Vec<(u64, bool)> = archive
                .thread_seen_states(id)?
                .into_iter()
                .map(|(msg_id, seen)| (msg_id.0, seen))
                .collect();
            let count = archive.set_thread_seen(id, read)?;
            let what = if read { "read" } else { "unread" };
            WriteOutcome {
                value: json!({ "updated": count }),
                summary: format!("Marked a thread of {count} {what}"),
                account,
                undo: Some(UndoPayload::Flags {
                    flag: "seen".to_owned(),
                    prior,
                }),
            }
        },
        "create_folder" | "rename_folder" => {
            let name = args.required("name")?.to_owned();
            let (account, edit, summary) = if let Some(id) = args.integer("id")? {
                let folder = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == id)
                    .context("No folder with that ID")?;
                access.require(&folder.account, Capability::Folders)?;
                let summary = format!("Renamed folder {} to {name}", folder.name);
                (
                    folder.account,
                    moonmail_store::FolderEdit::Rename { id, name },
                    summary,
                )
            } else {
                let account = args.required("account")?.to_owned();
                access.require(&account, Capability::Folders)?;
                let summary = format!("Created folder {name}");
                (account, moonmail_store::FolderEdit::Create(name), summary)
            };
            folder_edit(root, &mut archive, &account, edit)?;
            WriteOutcome {
                value: json!({ "account": account, "note": "Local folders change at once; server folders on the next sync" }),
                summary,
                account,
                undo: None,
            }
        },
        "add_account" => {
            if access.agent().is_some() {
                bail!(
                    "Agents cannot connect or remove accounts; add accounts in Settings → Internet Accounts"
                );
            }
            let email = args.required("email")?;
            let provider = args
                .text("provider")
                .or_else(|| {
                    email
                        .rsplit_once('@')
                        .and_then(|(_, domain)| crate::account_setup::domain_provider(domain))
                })
                .unwrap_or("fastmail");
            let account = Account::preset(crate::account_setup::provider(provider)?, email)?;
            account.check_registration(root)?;
            let auth = Auth::new(Keychain);
            auth.authorize_provider(account.provider, email)
                .context("Browser sign-in did not finish")?;
            moonmail_network::check_account(&account, &auth.credentials_for(&account)?)?;
            account.save(root)?;
            WriteOutcome {
                value: json!({ "connected": email, "note": "Moonmail starts syncing it" }),
                summary: format!("Connected {email}"),
                account: email.to_owned(),
                undo: None,
            }
        },
        "hook_save" => {
            let mailbox = args.integer("mailbox")?;
            let account = if let Some(mailbox_id) = mailbox {
                let folder = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == mailbox_id)
                    .context("No folder with that ID")?;
                access.require(&folder.account, Capability::Rules)?;
                folder.account
            } else {
                access.require_any(Capability::Rules)?;
                String::new()
            };
            let source = args.text("query").unwrap_or_default();
            let predicate = if source.trim().is_empty() {
                None
            } else {
                Some(moonmail_search::parse_query(source)?)
            };
            let (profile, mail_scope) = crate::hooks::parse_profile_and_scope(
                args.text("profile"),
                args.text("mail_scope"),
            )?;
            let hook = moonmail_store::AiHook {
                id: args.integer("id")?.unwrap_or(0),
                revision: args.integer("revision")?.unwrap_or(0),
                name: args.required("name")?.trim().into(),
                enabled: args.boolean("enabled")?.unwrap_or(false),
                armed_at: 0,
                mailbox,
                smart_mailbox: args.integer("smart_mailbox")?,
                source: source.into(),
                predicate,
                runner: args.text("runner").unwrap_or("auto").trim().into(),
                model: args.text("model").unwrap_or_default().trim().into(),
                command: args.text("command").unwrap_or_default().trim().into(),
                prompt: args.required("prompt")?.trim().into(),
                profile,
                mail_scope,
                unread_only: args.boolean("unread_only")?.unwrap_or(true),
                timeout_secs: u32::try_from(
                    args.integer("timeout_secs")?.unwrap_or(90).clamp(5, 600),
                )
                .unwrap_or(90),
                max_per_hour: u32::try_from(
                    args.integer("max_per_hour")?.unwrap_or(30).clamp(1, 500),
                )
                .unwrap_or(30),
            };
            let id = archive.save_ai_hook(&hook)?;
            WriteOutcome {
                value: json!({ "id": id, "enabled": hook.enabled, "profile": hook.profile, "mail_scope": hook.mail_scope }),
                summary: format!("Saved AI hook “{}”", hook.name),
                account,
                undo: None,
            }
        },
        "hook_delete" => {
            access.require_any(Capability::Rules)?;
            let id = args.required_integer("id")?;
            archive.delete_ai_hook(id, args.required_integer("revision")?)?;
            WriteOutcome {
                value: json!({ "deleted": id }),
                summary: format!("Deleted AI hook {id}"),
                account: String::new(),
                undo: None,
            }
        },
        "hook_test" => {
            let hook_id = args.required_integer("hook")?;
            let msg_id = args.message("message")?;
            let account = archive.message_account(msg_id)?;
            access.require(&account, Capability::Rules)?;
            let queue_id = archive.enqueue_manual_hook(hook_id, msg_id)?;
            WriteOutcome {
                value: json!({ "queued": queue_id, "hook": hook_id, "message": msg_id }),
                summary: format!(
                    "Queued manual test for AI hook {hook_id} on message {}",
                    msg_id.0
                ),
                account,
                undo: None,
            }
        },
        "hook_summary" => {
            bail!("`hook_summary` is only available inside an active scoped AI hook run")
        },
        _ => bail!("Unknown tool `{name}`"),
    })
}

/// Verify `cap` on EVERY message's account BEFORE mutating anything.
/// Returns the first message's account (or empty string if mixed).
fn require_messages(
    archive: &Archive,
    access: &AccessContext,
    ids: &[MessageId],
    cap: Capability,
) -> Result<String> {
    let mut accounts = BTreeSet::new();
    for &id in ids {
        let account = archive.message_account(id)?;
        access.require(&account, cap)?;
        accounts.insert(account);
    }
    Ok(if accounts.len() == 1 {
        accounts.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    })
}

fn is_trash_target(archive: &Archive, target: MoveTarget) -> Result<bool> {
    Ok(match target {
        MoveTarget::Role(MailboxRole::Trash) => true,
        MoveTarget::Role(_) => false,
        MoveTarget::Folder(id) => archive
            .mailboxes()?
            .into_iter()
            .find(|folder| folder.id == id)
            .is_some_and(|folder| folder.role == Some(MailboxRole::Trash)),
    })
}

/// A folder ID, or a role such as `archive`.
fn target(to: &str) -> Result<MoveTarget> {
    Ok(match to.parse::<i64>() {
        Ok(id) => MoveTarget::Folder(id),
        Err(_) => MoveTarget::Role(
            MailboxRole::parse(&to.to_ascii_lowercase())
                .with_context(|| format!("No folder role `{to}`"))?,
        ),
    })
}

/// As the folder editor does it: local folders change now, server folders
/// queue for the account's worker.
pub fn folder_edit(
    root: &Path,
    archive: &mut Archive,
    account: &str,
    edit: moonmail_store::FolderEdit,
) -> Result<()> {
    let demo = std::env::var_os("MOONMAIL_DEMO").is_some();
    if demo || account == "local" {
        archive.edit_local_folder(account, edit)?;
    } else {
        anyhow::ensure!(
            Account::load_for(root, account)?.is_some(),
            "Connect this account before changing its server folders"
        );
        archive.queue_folder_edit(account, edit)?;
    }
    Ok(())
}

/// Messages now in the rule's folder that match it, up to the cap.
fn folder_matches(
    root: &Path,
    archive: &mut Archive,
    rule: &KeywordRule,
) -> Result<Vec<MessageId>> {
    let mut query = MailQuery {
        mailbox: Some(rule.mailbox),
        ..MailQuery::default()
    };
    let mut ids = Vec::new();
    loop {
        let found = page(root, archive, &rule.source, query.clone(), 100)?;
        ids.extend(found.rows.iter().map(|row| row.id));
        match found.next {
            Some(next) if ids.len() < RULE_APPLY_MAX => query.before = Some(next),
            _ => break,
        }
    }
    ids.truncate(RULE_APPLY_MAX);
    Ok(ids)
}

fn draft(root: &Path, archive: &Archive, args: &Args<'_>) -> Result<Draft> {
    let configured = match args.text("account") {
        Some(account) => Some(account.to_owned()),
        None => Account::load(root)?
            .map(|account| account.email)
            .or_else(|| {
                archive
                    .mailboxes()
                    .ok()
                    .and_then(|boxes| boxes.into_iter().next().map(|box_| box_.account))
            }),
    };
    let forward = args.integer("forward_of")?;
    anyhow::ensure!(
        forward.is_none() || args.integer("reply_to")?.is_none(),
        "Choose reply_to or forward_of, not both"
    );
    let mut draft = match args.integer("reply_to")?.or(forward) {
        Some(id) => {
            anyhow::ensure!(id > 0, "`reply_to` must be a positive message ID");
            let id = MessageId(id as u64);
            let detail = archive.detail(id)?;
            let headers = archive.reply_headers(
                id,
                &moonmail_mime::StalwartParser::default(),
                &FileBlobs::new(root),
            )?;
            let original = archive.message_account(id)?;
            let account = match configured {
                Some(account) if args.text("account").is_some() => account,
                _ if moonmail_network::validate_address(&original).is_ok() => original,
                configured => configured.context("Connect an account first")?,
            };
            let identities = archive.identities(&account)?;
            let account_config = Account::load_for(root, &account)?;
            let identity = if let Some(account_config) = &account_config {
                let delivered_to =
                    if !account_config.address_pattern.is_empty() || !identities.is_empty() {
                        archive
                            .message_blob(id)
                            .ok()
                            .and_then(|blob| FileBlobs::new(root).get(&blob).ok())
                            .map(|raw| moonmail_mime::delivered_to_addresses(&raw))
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                moonmail_network::choose_identity_for_account(
                    account_config,
                    &identities,
                    Some(&headers),
                    &delivered_to,
                )
            } else {
                moonmail_network::choose_identity(&identities, &account, Some(&headers))
            };
            if forward.is_some() {
                let mut draft = moonmail_network::compose_forward(&detail, &headers, &account)?;
                draft.identity = identity;
                crate::forward::copy_attachments(root, archive, &mut draft, id)?;
                draft
            } else {
                let mode = if args.boolean("reply_all")? == Some(true) {
                    moonmail_network::ReplyMode::All
                } else {
                    moonmail_network::ReplyMode::Sender
                };
                let mut draft = if let Some(account_config) = &account_config {
                    moonmail_network::compose_reply_for_account(
                        &detail,
                        headers,
                        account_config,
                        mode,
                        &identities,
                    )?
                } else {
                    moonmail_network::compose_reply_with_identities(
                        &detail,
                        headers,
                        &account,
                        mode,
                        &identities,
                    )?
                };
                draft.identity = identity;
                draft
            }
        },
        None => {
            let account = configured.context("Connect an account first")?;
            Draft {
                identity: moonmail_network::choose_identity(
                    &archive.identities(&account)?,
                    &account,
                    None,
                ),
                account,
                ..Default::default()
            }
        },
    };
    moonmail_network::insert_signature(&mut draft);
    if let Some(to) = args.text("to") {
        draft.recipients = to.into();
    }
    if let Some(cc) = args.text("cc") {
        draft.cc = cc.into();
    }
    if let Some(bcc) = args.text("bcc") {
        draft.bcc = bcc.into();
    }
    if let Some(subject) = args.text("subject") {
        draft.subject = subject.into();
    }
    let body = args.required("body")?;
    draft.body = if draft.body.is_empty() {
        body.into()
    } else {
        format!("{body}\n{}", draft.body)
    };
    draft.id = uuid::Uuid::new_v4().to_string();
    Ok(draft)
}
