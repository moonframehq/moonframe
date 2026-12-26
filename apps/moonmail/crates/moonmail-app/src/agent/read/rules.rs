//! Reading what files and answers mail: rules, saved searches and hooks.

use super::*;

pub(super) fn rules(call: Call<'_>) -> Result<Value> {
    let Call {
        access, archive, ..
    } = call;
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
        .filter(|rule| access.agent().is_none() || allowed_mailboxes.contains(&rule.mailbox))
        .collect();
    Ok(json!({ "rules": rules }))
}

pub(super) fn rule_preview(call: Call<'_>) -> Result<Value> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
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
    Ok(json!({"matches":matches,"more":more}))
}

pub(super) fn saved_searches(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        archive,
        ..
    } = call;
    access.require_all_known(root, &archive, Capability::Read)?;
    Ok(json!({ "saved_searches": archive.saved_searches()? }))
}

pub(super) fn hooks(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        archive,
        ..
    } = call;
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
    Ok(json!({
        "hooks": hooks,
        "paused": archive.ai_hooks_paused()?,
        "runners": crate::hooks::available_runners(),
    }))
}

pub(super) fn hook_runs(call: Call<'_>) -> Result<Value> {
    let Call {
        root,
        access,
        args,
        archive,
    } = call;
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
        Some(allowed) => archive.ai_hook_runs_for_accounts(hook, message, &allowed, limit)?,
        None => archive.ai_hook_runs(hook, message, limit)?,
    };
    Ok(json!({
        "runs": runs,
    }))
}
