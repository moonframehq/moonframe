use {
    super::{access::AccessContext, args::Args},
    anyhow::{Context, Result, bail},
    moonmail_core::{MailPage, MailQuery, MailRepository, MessageId, ViewFilter},
    moonmail_network::Account,
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, Capability},
    serde_json::{Value, json},
    std::{collections::HashSet, path::Path},
};

pub fn call(root: &Path, access: &AccessContext, name: &str, args: &Args<'_>) -> Result<Value> {
    let mut archive = Archive::open(root)?;
    Ok(match name {
        "accounts" => {
            access.require_any(Capability::Read)?;
            let accounts: Vec<_> = Account::load_all(root)?
                .into_iter()
                .filter(|account| access.allows(&account.email, Capability::Read))
                .map(|account| {
                    json!({ "email": account.email, "provider": account.provider, "transport": account.transport })
                })
                .collect();
            json!({ "accounts": accounts })
        },
        "mailboxes" => {
            let account = args.text("account");
            if let Some(account) = account {
                access.require(account, Capability::Read)?;
            } else {
                access.require_any(Capability::Read)?;
            }
            let mailboxes: Vec<_> = archive
                .mailboxes()?
                .into_iter()
                .filter(|mailbox| access.allows(&mailbox.account, Capability::Read))
                .filter(|mailbox| account.is_none_or(|account| mailbox.account == account))
                .map(|mailbox| {
                    json!({ "id": mailbox.id, "account": mailbox.account, "name": mailbox.name,
                        "role": mailbox.role, "total": mailbox.total, "unread": mailbox.unread })
                })
                .collect();
            json!({ "mailboxes": mailboxes })
        },
        "search" => {
            let account = args.text("account");
            let mailbox = args.integer("mailbox")?;
            if let Some(account) = account {
                access.require(account, Capability::Read)?;
            }
            if let Some(mailbox_id) = mailbox {
                let folder = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == mailbox_id)
                    .context("No folder with that ID")?;
                access.require(&folder.account, Capability::Read)?;
            }
            if account.is_none() && mailbox.is_none() {
                access.require_any(Capability::Read)?;
            }
            let allowed_accounts = if account.is_none() && mailbox.is_none() {
                access.allowed_accounts(root, &archive, Capability::Read)?
            } else {
                None
            };
            let query = MailQuery {
                mailbox,
                account: account.map(str::to_owned),
                allowed_accounts,
                filter: if args.boolean("unread")? == Some(true) {
                    ViewFilter::Unread
                } else {
                    ViewFilter::All
                },
                ..MailQuery::default()
            };
            let page = page(
                root,
                &mut archive,
                args.text("query").unwrap_or_default(),
                query,
                args.limit(20, 100)?,
            )?;
            json!({ "messages": page.rows, "more": page.next.is_some() })
        },
        "message" => {
            let id = args.message("id")?;
            let account = archive.message_account(id)?;
            access.require(&account, Capability::Read)?;
            let detail = archive.detail(id)?;
            let max = args
                .integer("max_chars")?
                .map_or(20_000, |max| max.clamp(100, 200_000) as usize);
            let text: String = detail.text.chars().take(max).collect();
            let truncated = text.len() < detail.text.len();
            json!({
                "message": detail.summary,
                "account": account,
                "keywords": archive.message_keywords(id)?,
                "folders": folders(&archive, id)?,
                "message_id_header": detail.rfc_message_id,
                "has_html": detail.html.is_some(),
                "text": text,
                "truncated": truncated,
            })
        },
        "thread" => {
            let id = args.message("id")?;
            let account = archive.message_account(id)?;
            access.require(&account, Capability::Read)?;
            let rows = filter_messages_readable(
                &archive,
                access,
                archive.thread(id, args.limit(50, 200)?)?,
            )?;
            json!({ "messages": rows })
        },
        "correspondence" => {
            let id = args.message("id")?;
            let account = archive.message_account(id)?;
            access.require(&account, Capability::Read)?;
            let rows = filter_messages_readable(
                &archive,
                access,
                archive.correspondence(id, args.limit(50, 200)?)?,
            )?;
            json!({ "messages": rows })
        },
        "rules" => {
            access.require_any(Capability::Read)?;
            let allowed_mailboxes: HashSet<i64> = archive
                .mailboxes()?
                .into_iter()
                .filter(|folder| access.allows(&folder.account, Capability::Read))
                .map(|folder| folder.id)
                .collect();
            let rules: Vec<_> = archive
                .keyword_rules()?
                .into_iter()
                .filter(|rule| {
                    access.agent().is_none() || allowed_mailboxes.contains(&rule.mailbox)
                })
                .collect();
            json!({ "rules": rules })
        },
        "rule_preview" => {
            let mailbox_id = args.required_integer("mailbox")?;
            let folder = archive
                .mailboxes()?
                .into_iter()
                .find(|folder| folder.id == mailbox_id)
                .context("No folder with that ID")?;
            access.require(&folder.account, Capability::Read)?;
            let predicate = args
                .text("query")
                .filter(|q| !q.trim().is_empty())
                .map(moonmail_search::parse_query)
                .transpose()?;
            let (matches, more) =
                archive.preview_entry_rule(mailbox_id, predicate.as_ref(), args.limit(20, 100)?)?;
            json!({"matches":matches,"more":more})
        },
        "saved_searches" => {
            access.require_all_known(root, &archive, Capability::Read)?;
            json!({ "saved_searches": archive.saved_searches()? })
        },
        "drafts" => {
            access.require_any(Capability::Read)?;
            let limit = args.limit(20, 50)?;
            let drafts = match access.allowed_accounts(root, &archive, Capability::Read)? {
                Some(accounts) => archive.drafts_for_accounts(&accounts, None, limit)?.rows,
                None => archive.drafts(None, limit)?.rows,
            };
            json!({ "drafts": drafts })
        },
        "request_status" => {
            access.require_any(Capability::Read)?;
            super::requests::status(&archive, access, args)?
        },
        "draft" => {
            let draft = archive
                .draft(args.required("id")?)?
                .context("No draft with that ID")?;
            access.require(&draft.account, Capability::Read)?;
            json!({ "draft": draft })
        },
        "outbox" => {
            access.require_any(Capability::Read)?;
            let limit = args.limit(20, 50)?;
            let outbox = match access.allowed_accounts(root, &archive, Capability::Read)? {
                Some(accounts) => {
                    archive
                        .outbox_page_for_accounts(&accounts, None, limit)?
                        .rows
                },
                None => archive.outbox_page(None, limit)?.rows,
            };
            json!({ "outbox": outbox })
        },
        "activity" => {
            access.require_any(Capability::Read)?;
            let after = args.integer("after")?.unwrap_or(0);
            let limit = args.limit(50, 500)?;
            let entries = match access.agent_id() {
                Some(agent_id) => archive.activity_after_for_agent(agent_id, after, limit)?,
                None => archive.activity_after(after, limit)?,
            };
            json!({ "activity": entries })
        },
        "events" => {
            let account = args.text("account");
            let mailbox = args.integer("mailbox")?;
            if let Some(account) = account {
                access.require(account, Capability::Read)?;
            }
            if let Some(mailbox_id) = mailbox {
                let folder = archive
                    .mailboxes()?
                    .into_iter()
                    .find(|folder| folder.id == mailbox_id)
                    .context("No folder with that ID")?;
                access.require(&folder.account, Capability::Read)?;
            }
            if account.is_none() && mailbox.is_none() {
                access.require_any(Capability::Read)?;
            }
            let after = args.integer("after")?.unwrap_or(0);
            let include_initial = args.boolean("include_initial")?.unwrap_or(false);
            let limit = args.limit(50, 500)?;
            let (events, latest) =
                match access.allowed_accounts(root, &archive, Capability::Read)? {
                    Some(allowed) => (
                        archive.mail_events_after_for_accounts(
                            after,
                            mailbox,
                            account,
                            &allowed,
                            include_initial,
                            limit,
                        )?,
                        archive.latest_mail_event_id_for_accounts(&allowed)?,
                    ),
                    None => (
                        archive.mail_events_after(
                            after,
                            mailbox,
                            account,
                            include_initial,
                            limit,
                        )?,
                        archive.latest_mail_event_id()?,
                    ),
                };
            let next = events.last().map_or(after, |event| event.id);
            json!({
                "events": events,
                "next": next,
                "latest": latest,
            })
        },
        "hooks" => {
            access.require_any(Capability::Read)?;
            let mailboxes = archive.mailboxes()?;
            let can_read_all = access.allows_all_known(root, &archive, Capability::Read)?;
            let hooks: Vec<_> = archive
                .ai_hooks()?
                .into_iter()
                .filter(|hook| match hook.mailbox {
                    Some(mailbox_id) => mailboxes
                        .iter()
                        .find(|folder| folder.id == mailbox_id)
                        .is_some_and(|folder| access.allows(&folder.account, Capability::Read)),
                    None => can_read_all,
                })
                .collect();
            json!({
                "hooks": hooks,
                "paused": archive.ai_hooks_paused()?,
                "runners": crate::hooks::available_runners(),
            })
        },
        "hook_runs" => {
            access.require_any(Capability::Read)?;
            let message = args
                .integer("message")?
                .filter(|id| *id > 0)
                .map(|id| MessageId(id as u64));
            if let Some(message_id) = message {
                let account = archive.message_account(message_id)?;
                access.require(&account, Capability::Read)?;
            }
            let limit = args.limit(50, 200)?;
            let hook = args.integer("hook")?;
            let runs = match access.allowed_accounts(root, &archive, Capability::Read)? {
                Some(allowed) => {
                    archive.ai_hook_runs_for_accounts(hook, message, &allowed, limit)?
                },
                None => archive.ai_hook_runs(hook, message, limit)?,
            };
            json!({
                "runs": runs,
            })
        },
        _ => bail!("Unknown tool `{name}`"),
    })
}

fn filter_messages_readable(
    archive: &Archive,
    access: &AccessContext,
    rows: Vec<moonmail_core::MailSummary>,
) -> Result<Vec<moonmail_core::MailSummary>> {
    if access.agent().is_none() {
        return Ok(rows);
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if access.allows(&archive.message_account(row.id)?, Capability::Read) {
            out.push(row);
        }
    }
    Ok(out)
}

/// The folders holding a message, by ID and name.
fn folders(archive: &Archive, id: MessageId) -> Result<Vec<Value>> {
    let account = archive.message_account(id)?;
    let mut found = Vec::new();
    for mailbox in archive.mailboxes()? {
        if mailbox.account != account {
            continue;
        }
        let query = MailQuery {
            mailbox: Some(mailbox.id),
            ids: Some(vec![id]),
            ..MailQuery::default()
        };
        if !archive.page(&query, 1)?.rows.is_empty() {
            found.push(json!({ "id": mailbox.id, "name": mailbox.name }));
        }
    }
    Ok(found)
}

/// One page of `query`, restricted to `source` when it is not empty. Reads the
/// search index as the app last built it; this never indexes.
pub fn page(
    root: &Path,
    archive: &mut Archive,
    source: &str,
    mut query: MailQuery,
    limit: usize,
) -> Result<MailPage> {
    if !source.trim().is_empty() {
        let predicate = moonmail_search::parse_query(source)?;
        let path = root.join("search.sqlite3");
        anyhow::ensure!(
            path.exists(),
            "The search index is not built yet; open Moonmail or run `moonmail reindex`"
        );
        let index = SqliteIndex::open(path).context("Could not open the search index")?;
        archive.prepare_predicate(&index, &predicate)?;
        query.search_matches = true;
    }
    Ok(archive.page(&query, limit)?)
}
