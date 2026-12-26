//! Writing drafts; sending one is `requests.rs`.

use super::*;

pub(super) fn create_draft(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        root,
        source,
        access,
        args,
        archive,
        ..
    } = call;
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
        Some(crate::agent::requests::queue(
            &archive,
            source,
            access.agent_id(),
            "open_draft",
            &draft.id,
            &summary,
        )?)
    } else {
        None
    };
    let draft_id = draft.id.clone();
    Ok(WriteOutcome {
        value: json!({ "id": draft.id, "to": draft.recipients, "subject": draft.subject,
            "opened": opened.is_some(),
            "note": "Saved as a draft; send_draft sends it" }),
        summary: format!("Drafted “{}”", draft.subject),
        account: draft.account,
        undo: Some(UndoPayload::DraftCreated { draft_id }),
    })
}

pub(super) fn update_draft(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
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
    let cancelled =
        archive.expire_requests("send", id, "The assistant changed the draft afterwards")?;
    Ok(WriteOutcome {
        value: json!({ "id": id, "cancelled_send_requests": cancelled }),
        summary: format!("Edited draft “{}”", draft.subject),
        account: draft.account,
        undo: Some(UndoPayload::DraftUpdated {
            previous: Box::new(previous),
        }),
    })
}

pub(super) fn delete_draft(call: Call<'_>) -> Result<WriteOutcome> {
    let Call {
        access,
        args,
        archive,
        ..
    } = call;
    let id = args.required("id")?;
    let previous = archive.draft(id)?.context("No draft with that ID")?;
    access.require(&previous.account, Capability::Draft)?;
    archive.discard_draft(id)?;
    archive.expire_requests("open_draft", id, "The draft was discarded")?;
    archive.expire_requests("send", id, "The draft was discarded")?;
    let subject = previous.subject.clone();
    let account = previous.account.clone();
    Ok(WriteOutcome {
        value: json!({ "deleted": id }),
        summary: format!("Discarded draft “{subject}”"),
        account,
        undo: Some(UndoPayload::DraftDeleted {
            previous: Box::new(previous),
        }),
    })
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
