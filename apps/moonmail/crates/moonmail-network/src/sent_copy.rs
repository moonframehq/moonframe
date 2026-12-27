use {
    crate::{Account, Error, RemoteChanges, Result, WriteAccess, store::SyncStore},
    moonmail_core::{BlobStore, MailRepository, MailboxRole},
    moonmail_store::{Archive, FileBlobs, OutboxState, SentCopyState},
};

#[derive(Debug, thiserror::Error)]
pub enum SentCopyError<E: std::error::Error + 'static> {
    #[error(transparent)]
    Store(#[from] moonmail_store::Error),
    #[error(transparent)]
    Blob(#[from] moonmail_store::BlobError),
    #[error("Sent copy outcome is uncertain; Sync and inspect Sent before further action")]
    Incoming(#[source] E),
    #[error("IMAP adapter does not support saving a Sent copy")]
    Unsupported,
    #[error("This message is not eligible for a Sent copy")]
    Ineligible,
}

pub fn save_sent_copy<I: RemoteChanges>(
    incoming: &mut I,
    access: &WriteAccess,
    account: &Account,
    archive: &Archive,
    blobs: &FileBlobs,
    id: i64,
) -> std::result::Result<(), SentCopyError<I::Error>> {
    let item = archive.outbox_item(id)?;
    if item.account != account.email
        || item.state != OutboxState::Sent
        || item.sent_copy_state != SentCopyState::Pending
    {
        return Err(SentCopyError::Ineligible);
    }
    let folder = archive.role_mailbox(&account.email, MailboxRole::Sent)?;
    let mailbox = archive
        .mailboxes()?
        .into_iter()
        .find(|mailbox| mailbox.id == folder)
        .ok_or(moonmail_store::Error::Invalid(
            "Sent folder is unavailable; Sync or choose a Sent role first",
        ))?;
    let raw = blobs.get(&item.blob)?;
    if !archive.claim_sent_copy(id, &mailbox.name)? {
        return Err(SentCopyError::Ineligible);
    }
    match incoming.append_sent(access, &mailbox.name, &raw) {
        Ok(true) => archive.sent_copy_result(
            id,
            SentCopyState::Saved,
            "Saved accepted message to IMAP Sent",
        )?,
        Ok(false) => {
            archive.sent_copy_result(
                id,
                SentCopyState::Pending,
                "IMAP adapter does not support APPEND",
            )?;
            return Err(SentCopyError::Unsupported);
        },
        Err(error) => {
            archive.sent_copy_result(
                id,
                SentCopyState::Unknown,
                "Connection failed during APPEND; Sync and inspect Sent. No automatic retry.",
            )?;
            return Err(SentCopyError::Incoming(error));
        },
    }
    Ok(())
}

pub(crate) fn save_native(
    incoming: &mut crate::RustImap,
    access: &WriteAccess,
    account: &Account,
    archive: &Archive,
    blobs: &FileBlobs,
    id: i64,
) -> Result<()> {
    let item = archive.outbox_item(id)?;
    if item.account == account.email && item.state == OutboxState::Sent {
        match item.sent_copy_state {
            SentCopyState::Verify | SentCopyState::Confirm => {
                return crate::check_sent_copy(incoming, access, account, archive, blobs, id)
                    .map(drop);
            },
            SentCopyState::Pending if item.rfc_id.is_some() => {
                return crate::check_sent_copy(incoming, access, account, archive, blobs, id)
                    .map(drop);
            },
            SentCopyState::Verified => return Ok(()),
            _ => {},
        }
    }
    let result = save_sent_copy(incoming, access, account, archive, blobs, id);
    if matches!(result, Err(SentCopyError::Ineligible)) {
        let item = archive.outbox_item(id)?;
        if item.account == account.email
            && item.state == OutboxState::Sent
            && matches!(
                item.sent_copy_state,
                SentCopyState::Copying | SentCopyState::Saved | SentCopyState::Verified
            )
        {
            return Ok(());
        }
    }
    result.map_err(|error| match error {
        SentCopyError::Store(error) => error.into(),
        SentCopyError::Blob(error) => error.into(),
        SentCopyError::Incoming(error) => error,
        SentCopyError::Unsupported => Error::Invalid("IMAP adapter cannot save Sent copies"),
        SentCopyError::Ineligible => Error::Invalid("Sent copy is no longer pending"),
    })
}

pub(crate) fn save_native_store(
    incoming: &mut crate::RustImap,
    access: &WriteAccess,
    account: &Account,
    store: &mut SyncStore<'_>,
    blobs: &FileBlobs,
    id: i64,
) -> Result<()> {
    let item = store.reader().outbox_item(id)?;
    if item.account == account.email && item.state == OutboxState::Sent {
        match item.sent_copy_state {
            SentCopyState::Verify | SentCopyState::Confirm => {
                return crate::sent_verification::check_sent_copy_store(
                    incoming, access, account, store, blobs, id,
                )
                .map(drop);
            },
            SentCopyState::Pending if item.rfc_id.is_some() => {
                return crate::sent_verification::check_sent_copy_store(
                    incoming, access, account, store, blobs, id,
                )
                .map(drop);
            },
            SentCopyState::Verified => return Ok(()),
            _ => {},
        }
    }
    let result = save_sent_copy_store(incoming, access, account, store, blobs, id);
    if matches!(result, Err(SentCopyError::Ineligible)) {
        let item = store.reader().outbox_item(id)?;
        if item.account == account.email
            && item.state == OutboxState::Sent
            && matches!(
                item.sent_copy_state,
                SentCopyState::Copying | SentCopyState::Saved | SentCopyState::Verified
            )
        {
            return Ok(());
        }
    }
    result.map_err(|error| match error {
        SentCopyError::Store(error) => error.into(),
        SentCopyError::Blob(error) => error.into(),
        SentCopyError::Incoming(error) => error,
        SentCopyError::Unsupported => Error::Invalid("IMAP adapter cannot save Sent copies"),
        SentCopyError::Ineligible => Error::Invalid("Sent copy is no longer pending"),
    })
}

fn save_sent_copy_store<I: RemoteChanges>(
    incoming: &mut I,
    access: &WriteAccess,
    account: &Account,
    store: &mut SyncStore<'_>,
    blobs: &FileBlobs,
    id: i64,
) -> std::result::Result<(), SentCopyError<I::Error>> {
    let item = store.reader().outbox_item(id)?;
    if item.account != account.email
        || item.state != OutboxState::Sent
        || item.sent_copy_state != SentCopyState::Pending
    {
        return Err(SentCopyError::Ineligible);
    }
    let folder = store
        .reader()
        .role_mailbox(&account.email, MailboxRole::Sent)?;
    let mailbox = store
        .reader()
        .mailboxes()?
        .into_iter()
        .find(|mailbox| mailbox.id == folder)
        .ok_or(moonmail_store::Error::Invalid(
            "Sent folder is unavailable; Sync or choose a Sent role first",
        ))?;
    let raw = blobs.get(&item.blob)?;
    let folder_name = mailbox.name.clone();
    if !store.write_high("claim_sent_copy", move |archive| {
        archive.claim_sent_copy(id, &folder_name)
    })? {
        return Err(SentCopyError::Ineligible);
    }
    match incoming.append_sent(access, &mailbox.name, &raw) {
        Ok(true) => {
            store.write_high("sent_copy_result", move |archive| {
                archive.sent_copy_result(
                    id,
                    SentCopyState::Saved,
                    "Saved accepted message to IMAP Sent",
                )
            })?;
        },
        Ok(false) => {
            store.write_high("sent_copy_result", move |archive| {
                archive.sent_copy_result(
                    id,
                    SentCopyState::Pending,
                    "IMAP adapter does not support APPEND",
                )
            })?;
            return Err(SentCopyError::Unsupported);
        },
        Err(error) => {
            store.write_high("sent_copy_result", move |archive| {
                archive.sent_copy_result(
                    id,
                    SentCopyState::Unknown,
                    "Connection failed during APPEND; Sync and inspect Sent. No automatic retry.",
                )
            })?;
            return Err(SentCopyError::Incoming(error));
        },
    }
    Ok(())
}
