//! Flagging, tagging, moving and copying messages.

use super::*;

pub(super) fn set_flag(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let ids = args.messages("ids")?;
    let flag = args.required("flag")?;
    let value = args.boolean("value")?.context("Missing `value`")?;
    let account = require_messages(&archive, access, &ids, Capability::Flags)?;
    let prior: Vec<OccurrenceFlagUndo> = archive
        .message_occurrence_flag_states(&ids, flag)?
        .into_iter()
        .map(|(mailbox_id, id, was)| OccurrenceFlagUndo {
            mailbox_id,
            message_id: id.0,
            value: was,
        })
        .collect();
    let count = archive.set_flags(&ids, flag, value)?;
    let what = match (flag, value) {
        ("seen", true) => "read",
        ("seen", false) => "unread",
        (_, true) => "flagged",
        (_, false) => "unflagged",
    };
    Ok(WriteOutcome {
        value: json!({ "updated": count }),
        summary: format!("Marked {count} message(s) {what}"),
        account,
        undo: Some(UndoPayload::Flags {
            flag: flag.to_owned(),
            prior,
        }),
    })
}

pub(super) fn set_keyword(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let ids = args.messages("ids")?;
    let keyword = args.required("keyword")?;
    let value = args.boolean("value")?.unwrap_or(true);
    let account = require_messages(&archive, access, &ids, Capability::Flags)?;
    let canonical = canonical_keyword(keyword).context("Invalid IMAP keyword atom")?;
    let prior: Vec<OccurrenceFlagUndo> = archive
        .message_occurrence_keyword_states(&ids, &canonical)?
        .into_iter()
        .map(|(mailbox_id, id, had)| OccurrenceFlagUndo {
            mailbox_id,
            message_id: id.0,
            value: had,
        })
        .collect();
    let count = archive.set_keywords(&ids, keyword, value)?;
    let verb = if value { "Tagged" } else { "Untagged" };
    Ok(WriteOutcome {
        value: json!({ "updated": count }),
        summary: format!("{verb} {count} message(s) `{keyword}`"),
        account,
        undo: Some(UndoPayload::Keyword {
            keyword: canonical,
            prior,
        }),
    })
}

pub(super) fn move_messages(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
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
    let (count, records) = archive.queue_moves_detailed(&ids, from_arg, move_target)?;
    let merged_local_copy = records
        .iter()
        .any(|record| record.operation_id.is_none() && record.destination_existed);
    let move_undos: Vec<MoveUndoEntry> = records
        .into_iter()
        .map(|record| MoveUndoEntry {
            message_id: record.message_id.0,
            operation_id: record.operation_id,
            from_mailbox: record.from_mailbox,
            to_mailbox: record.to_mailbox,
        })
        .collect();
    let undo = (!move_undos.is_empty() && !merged_local_copy).then_some(UndoPayload::Move {
        moves: move_undos,
        was_trash: is_trash,
    });
    Ok(WriteOutcome {
        value: json!({ "moved": count, "note": "Moved locally; the server follows when the app syncs" }),
        summary: format!("Moved {count} message(s) to {to}"),
        account,
        undo,
    })
}

pub(super) fn copy_messages(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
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
    Ok(WriteOutcome {
        value: json!({ "copied": count }),
        summary: format!("Copied {count} message(s) to {to}"),
        account,
        undo: None,
    })
}

pub(super) fn mark_thread(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        mut archive,
        ..
    } = call;
    let id = args.message("id")?;
    let read = args.boolean("read")?.context("Missing `read`")?;
    let account = archive.message_account(id)?;
    access.require(&account, Capability::Flags)?;
    let raw_prior = archive.thread_occurrence_seen_states(id)?;
    let thread_ids: Vec<MessageId> = raw_prior
        .iter()
        .map(|(_, msg_id, _)| *msg_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    require_messages(&archive, access, &thread_ids, Capability::Flags)?;
    let prior: Vec<OccurrenceFlagUndo> = raw_prior
        .into_iter()
        .map(|(mailbox_id, msg_id, seen)| OccurrenceFlagUndo {
            mailbox_id,
            message_id: msg_id.0,
            value: seen,
        })
        .collect();
    let count = archive.set_thread_seen(id, read)?;
    let what = if read { "read" } else { "unread" };
    Ok(WriteOutcome {
        value: json!({ "updated": count }),
        summary: format!("Marked a thread of {count} {what}"),
        account,
        undo: Some(UndoPayload::Flags {
            flag: "seen".to_owned(),
            prior,
        }),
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
