//! Reading accounts, folders and mail.

use super::*;

pub(super) fn accounts(call: Call<'_>) -> Result<Value> {
    let Call { root, access, .. } = call;
    access.require_any(Capability::Read)?;
    let accounts: Vec<_> = Account::load_all(root)?
        .into_iter()
        .filter(|account| access.allows(&account.email, Capability::Read))
        .map(|account| {
            json!({ "email": account.email, "provider": account.provider, "transport": account.transport })
        })
        .collect();
    Ok(json!({ "accounts": accounts }))
}

pub(super) fn mailboxes(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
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
    Ok(json!({ "mailboxes": mailboxes }))
}

pub(super) fn search(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        mut archive,
    } = call;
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
    Ok(json!({ "messages": page.rows, "more": page.next.is_some() }))
}

pub(super) fn message(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.message("id")?;
    let account = archive.message_account(id)?;
    access.require(&account, Capability::Read)?;
    let detail = archive.detail(id)?;
    let max = args
        .integer("max_chars")?
        .map_or(20_000, |max| max.clamp(100, 200_000) as usize);
    let text: String = detail.text.chars().take(max).collect();
    let truncated = text.len() < detail.text.len();
    Ok(json!({
        "message": detail.summary,
        "account": account,
        "keywords": archive.message_keywords(id)?,
        "folders": folders(&archive, id)?,
        "message_id_header": detail.rfc_message_id,
        "has_html": detail.html.is_some(),
        "text": text,
        "truncated": truncated,
    }))
}

pub(super) fn thread(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.message("id")?;
    let account = archive.message_account(id)?;
    access.require(&account, Capability::Read)?;
    let rows =
        filter_messages_readable(&archive, access, archive.thread(id, args.limit(50, 200)?)?)?;
    Ok(json!({ "messages": rows }))
}

pub(super) fn correspondence(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.message("id")?;
    let account = archive.message_account(id)?;
    access.require(&account, Capability::Read)?;
    let rows = filter_messages_readable(
        &archive,
        access,
        archive.correspondence(id, args.limit(50, 200)?)?,
    )?;
    Ok(json!({ "messages": rows }))
}

pub(super) fn events(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;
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
    let (events, latest) = match access.allowed_accounts(root, &archive, Capability::Read)? {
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
            archive.mail_events_after(after, mailbox, account, include_initial, limit)?,
            archive.latest_mail_event_id()?,
        ),
    };
    let next = events.last().map_or(after, |event| event.id);
    Ok(json!({
        "events": events,
        "next": next,
        "latest": latest,
    }))
}
