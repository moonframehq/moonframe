// keep-sorted start
mod mail;
mod meeting_briefs;
mod outgoing;
mod reply_zero;
mod rules;
mod subscriptions;
// keep-sorted end

use {
    super::{access::AccessContext, args::Args},
    anyhow::{Context, Result, bail},
    mail::*,
    meeting_briefs::*,
    moonmail_core::{MailPage, MailQuery, MailRepository, MessageId, ViewFilter},
    moonmail_network::Account,
    moonmail_search::SqliteIndex,
    moonmail_store::{Archive, Capability},
    outgoing::*,
    reply_zero::*,
    rules::*,
    serde_json::{Value, json},
    std::{collections::HashSet, path::Path},
    subscriptions::*,
};

/// What a tool is called with.
struct Call<'a> {
    root: &'a Path,
    access: &'a AccessContext,
    args: &'a Args<'a>,
    archive: Archive,
}

pub fn call(root: &Path, access: &AccessContext, name: &str, args: &Args<'_>) -> Result<Value> {
    let call = Call {
        root,
        access,
        args,
        archive: Archive::open(root)?,
    };
    match name {
        "accounts" => accounts(call),
        "mailboxes" => mailboxes(call),
        "search" => search(call),
        "message" => message(call),
        "thread" => thread(call),
        "correspondence" => correspondence(call),
        "rules" => rules(call),
        "rule_preview" => rule_preview(call),
        "saved_searches" => saved_searches(call),
        "drafts" => drafts(call),
        "request_status" => request_status(call),
        "draft" => draft(call),
        "outbox" => outbox(call),
        "activity" => activity(call),
        "events" => events(call),
        "hooks" => hooks(call),
        "hook_runs" => hook_runs(call),
        "meeting_brief" => meeting_brief(call),
        "reply_zero" => reply_zero(call),
        "subscriptions" => subscriptions(call),
        _ => bail!("Unknown tool `{name}`"),
    }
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
