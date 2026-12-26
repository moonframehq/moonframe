//! Reading drafts, what waits to be sent, and what agents did.

use super::*;

pub(super) fn drafts(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;
    access.require_any(Capability::Read)?;
    let limit = args.limit(20, 50)?;
    let drafts = match access.allowed_accounts(root, &archive, Capability::Read)? {
        Some(accounts) => archive.drafts_for_accounts(&accounts, None, limit)?.rows,
        None => archive.drafts(None, limit)?.rows,
    };
    Ok(json!({ "drafts": drafts }))
}

pub(super) fn draft(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let draft = archive
        .draft(args.required("id")?)?
        .context("No draft with that ID")?;
    access.require(&draft.account, Capability::Read)?;
    Ok(json!({ "draft": draft }))
}

pub(super) fn request_status(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    access.require_any(Capability::Read)?;
    crate::agent::requests::status(&archive, access, args)
}

pub(super) fn outbox(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;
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
    Ok(json!({ "outbox": outbox }))
}

pub(super) fn activity(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    access.require_any(Capability::Read)?;
    let after = args.integer("after")?.unwrap_or(0);
    let limit = args.limit(50, 500)?;
    let entries = match access.agent_id() {
        Some(agent_id) => archive.activity_after_for_agent(agent_id, after, limit)?,
        None => archive.activity_after(after, limit)?,
    };
    Ok(json!({ "activity": entries }))
}
