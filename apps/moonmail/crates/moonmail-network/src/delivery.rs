use {
    crate::{
        Account, Auth, Error, Keychain, Result, SmtpSubmission, Submission, SubmissionFailure,
        WriteAccess, store::SyncStore,
    },
    moonmail_core::BlobStore,
    moonmail_store::{Archive, ArchiveWriterHandle, FileBlobs, OutboxState},
    std::path::Path,
};

#[derive(Debug, thiserror::Error)]
pub enum DeliveryError<S: std::error::Error + 'static, B: std::error::Error + 'static> {
    #[error(transparent)]
    Store(#[from] moonmail_store::Error),
    #[error("frozen message could not be read")]
    Blob(#[source] B),
    #[error("submission failed; inspect Outbox status")]
    Submission(#[source] S),
    #[error("outbox account or state does not allow submission")]
    Ineligible,
}

pub type DeliveryResult<S, B> = std::result::Result<(), DeliveryError<S, B>>;

/// One explicit attempt using exact frozen bytes. Claim competes atomically with
/// cancellation/restoration; failure to claim must never contact the adapter.
pub fn transmit_queued<S: Submission, B: BlobStore>(
    archive: &Archive,
    access: &WriteAccess,
    account: &str,
    id: i64,
    blobs: &B,
    submission: &mut S,
) -> DeliveryResult<S::Error, B::Error> {
    let item = archive.outbox_item(id)?;
    if item.account != account || item.state != OutboxState::Queued {
        return Err(DeliveryError::Ineligible);
    }
    let raw = blobs.get(&item.blob).map_err(DeliveryError::Blob)?;
    if !archive.claim_send(id)? {
        return Err(DeliveryError::Ineligible);
    }
    match submission.submit(access, &item.sender, &item.recipients, &raw) {
        Ok(()) => archive.send_result(id, OutboxState::Sent, "Accepted by mail server")?,
        Err(error) => {
            let state = match S::failure(&error) {
                SubmissionFailure::NotSubmitted => OutboxState::Failed,
                SubmissionFailure::Unknown => OutboxState::Unknown,
            };
            archive.send_result(id, state, &error.to_string())?;
            return Err(DeliveryError::Submission(error));
        },
    }
    Ok(())
}

pub fn send_queued(root: &Path, id: i64) -> Result<()> {
    send_queued_inner(root, id, &Auth::new(Keychain), true)
}

/// Send one queued message routing all outbox transitions through `writer` (`write_high`).
pub fn send_queued_with_writer(root: &Path, id: i64, writer: ArchiveWriterHandle) -> Result<()> {
    let mut store = SyncStore::managed(root, writer)?;
    send_queued_store(root, id, &Auth::new(Keychain), true, &mut store)
}

fn transmit_queued_store<S: Submission, B: BlobStore>(
    store: &mut SyncStore<'_>,
    access: &WriteAccess,
    account: &str,
    id: i64,
    blobs: &B,
    submission: &mut S,
) -> DeliveryResult<S::Error, B::Error> {
    let item = store.reader().outbox_item(id)?;
    if item.account != account || item.state != OutboxState::Queued {
        return Err(DeliveryError::Ineligible);
    }
    let raw = blobs.get(&item.blob).map_err(DeliveryError::Blob)?;
    if !store.write_high("claim_send", move |archive| archive.claim_send(id))? {
        return Err(DeliveryError::Ineligible);
    }
    match submission.submit(access, &item.sender, &item.recipients, &raw) {
        Ok(()) => {
            store.write_high("send_result", move |archive| {
                archive.send_result(id, OutboxState::Sent, "Accepted by mail server")
            })?;
        },
        Err(error) => {
            let state = match S::failure(&error) {
                SubmissionFailure::NotSubmitted => OutboxState::Failed,
                SubmissionFailure::Unknown => OutboxState::Unknown,
            };
            let detail = error.to_string();
            store.write_high("send_result", move |archive| {
                archive.send_result(id, state, &detail)
            })?;
            return Err(DeliveryError::Submission(error));
        },
    }
    Ok(())
}

fn send_queued_store<C>(
    root: &Path,
    id: i64,
    auth: &Auth<C>,
    keychain_refresh: bool,
    store: &mut SyncStore<'_>,
) -> Result<()>
where
    C: crate::CredentialStore,
    Error: From<crate::AuthError<C::Error>>,
{
    let item = store.reader().outbox_item(id)?;
    let account = Account::load_for(root, &item.account)?
        .ok_or(Error::Invalid("Reconnect the message's sending account"))?;
    let access = match sendable(&account) {
        Err(Error::ReadOnly) => {
            crate::dry_run::record(store, &account.email)?;
            return Err(Error::ReadOnly);
        },
        access => access?,
    };
    if item.account != account.email || item.state != OutboxState::Queued {
        return Err(Error::Invalid(
            "Outbox account or state does not allow submission",
        ));
    }
    let secret = auth.credentials_for(&account)?;
    let blobs = FileBlobs::new(root);
    if account.transport == crate::Transport::Jmap {
        let mut client = crate::jmap::Client::connect(&account, &secret)?;
        store.write_high("prepare_sent_copy", move |archive| {
            archive.prepare_sent_copy(id, false)
        })?;
        transmit_queued_store(store, &access, &account.email, id, &blobs, &mut client)?;
        return Ok(());
    }
    if account.transport == crate::Transport::GmailRest {
        let client = if keychain_refresh {
            crate::gmail_rest::Client::connect_live_seeded(&account, &secret)?
        } else {
            crate::gmail_rest::Client::connect(&account, &secret)?
        };
        let raw = blobs.get(&item.blob)?;
        let (in_reply_to, references) = crate::gmail_rest::reply_headers_from_raw(&raw);
        let thread_id = store.reader().gmail_rest_thread_for_reply(
            &account.email,
            in_reply_to.as_deref(),
            &references,
        )?;
        let mut submission = crate::gmail_rest::GmailSubmission::new(&client, thread_id);
        store.write_high("prepare_sent_copy", move |archive| {
            archive.prepare_sent_copy(id, false)
        })?;
        transmit_queued_store(store, &access, &account.email, id, &blobs, &mut submission)?;
        return Ok(());
    }
    if account.transport == crate::Transport::Graph {
        let mut client = crate::graph::Client::connect(&account, &secret)?;
        store.write_high("prepare_sent_copy", move |archive| {
            archive.prepare_sent_copy(id, false)
        })?;
        transmit_queued_store(store, &access, &account.email, id, &blobs, &mut client)?;
        return Ok(());
    }
    let mut smtp = SmtpSubmission {
        account: account.clone(),
        secret: secret.clone(),
    };
    let verify = account.provider == crate::Provider::Fastmail && item.rfc_id.is_some();
    if verify {
        store.write_high("prepare_verified_sent_copy", move |archive| {
            archive.prepare_verified_sent_copy(id)
        })?;
    } else {
        let append = account.sent_copy == crate::SentCopy::Append;
        store.write_high("prepare_sent_copy", move |archive| {
            archive.prepare_sent_copy(id, append)
        })?;
    }
    let fell_back_to_graph = if account.provider == crate::Provider::Microsoft {
        let mut fallback = crate::graph::FallbackSubmission::new(smtp, || {
            let token = auth.microsoft_graph_token(&account.email, crate::Service::Submit)?;
            let mut client = crate::graph::Client::new(token)?;
            client.write = account.write_access().ok();
            Ok(client)
        });
        transmit_queued_store(store, &access, &account.email, id, &blobs, &mut fallback)?;
        if fallback.used_fallback() {
            store.write_high("server_saved_sent_copy", move |archive| {
                archive.server_saved_sent_copy(id)
            })?;
            true
        } else {
            false
        }
    } else {
        transmit_queued_store(store, &access, &account.email, id, &blobs, &mut smtp)?;
        false
    };
    if !fell_back_to_graph && (verify || account.sent_copy == crate::SentCopy::Append) {
        let result = crate::RustImap::connect(&account, &secret).and_then(|mut incoming| {
            crate::sent_copy::save_native_store(&mut incoming, &access, &account, store, &blobs, id)
        });
        result.map_err(|error| Error::SentCopyPending(Box::new(error)))?;
    }
    Ok(())
}

/// Send one queued message with credentials from `auth`; see `send_queued`.
pub fn send_queued_with<C>(root: &Path, id: i64, auth: &Auth<C>) -> Result<()>
where
    C: crate::CredentialStore,
    Error: From<crate::AuthError<C::Error>>,
{
    send_queued_inner(root, id, auth, false)
}

fn send_queued_inner<C>(root: &Path, id: i64, auth: &Auth<C>, keychain_refresh: bool) -> Result<()>
where
    C: crate::CredentialStore,
    Error: From<crate::AuthError<C::Error>>,
{
    let archive = Archive::open(root)?;
    let item = archive.outbox_item(id)?;
    let account = Account::load_for(root, &item.account)?
        .ok_or(Error::Invalid("Reconnect the message's sending account"))?;
    let access = sendable_or_record(&archive, &account)?;
    if item.account != account.email || item.state != OutboxState::Queued {
        return Err(Error::Invalid(
            "Outbox account or state does not allow submission",
        ));
    }
    // Validate the item before touching credentials or refreshing a token.
    let secret = auth.credentials_for(&account)?;
    if account.transport == crate::Transport::Jmap {
        let mut client = crate::jmap::Client::connect(&account, &secret)?;
        archive.prepare_sent_copy(id, false)?;
        transmit_queued(
            &archive,
            &access,
            &account.email,
            id,
            &FileBlobs::new(root),
            &mut client,
        )?;
        return Ok(());
    }
    if account.transport == crate::Transport::GmailRest {
        let client = if keychain_refresh {
            crate::gmail_rest::Client::connect_live_seeded(&account, &secret)?
        } else {
            crate::gmail_rest::Client::connect(&account, &secret)?
        };
        let blobs = FileBlobs::new(root);
        let raw = blobs.get(&item.blob)?;
        let (in_reply_to, references) = crate::gmail_rest::reply_headers_from_raw(&raw);
        let thread_id = archive.gmail_rest_thread_for_reply(
            &account.email,
            in_reply_to.as_deref(),
            &references,
        )?;
        let mut submission = crate::gmail_rest::GmailSubmission::new(&client, thread_id);
        archive.prepare_sent_copy(id, false)?;
        transmit_queued(
            &archive,
            &access,
            &account.email,
            id,
            &blobs,
            &mut submission,
        )?;
        return Ok(());
    }
    if account.transport == crate::Transport::Graph {
        let mut client = crate::graph::Client::connect(&account, &secret)?;
        archive.prepare_sent_copy(id, false)?;
        transmit_queued(
            &archive,
            &access,
            &account.email,
            id,
            &FileBlobs::new(root),
            &mut client,
        )?;
        return Ok(());
    }
    let mut smtp = SmtpSubmission {
        account: account.clone(),
        secret: secret.clone(),
    };
    if account.provider == crate::Provider::Microsoft {
        return send_smtp_with_graph_fallback(
            &archive,
            &account,
            id,
            &FileBlobs::new(root),
            &mut smtp,
            || {
                let token = auth.microsoft_graph_token(&account.email, crate::Service::Submit)?;
                let mut client = crate::graph::Client::new(token)?;
                client.write = account.write_access().ok();
                Ok(client)
            },
            || crate::RustImap::connect(&account, &secret),
        );
    }
    send_smtp_with(
        &archive,
        &account,
        id,
        &FileBlobs::new(root),
        &mut smtp,
        || crate::RustImap::connect(&account, &secret),
    )
}

/// An offline account sends nothing; a read-only one never changes its server,
/// and sending does (submission and the Sent copy). The message stays queued.
fn sendable(account: &Account) -> Result<WriteAccess> {
    if account.offline {
        return Err(Error::Invalid(
            "This account is offline; take it online in Internet Accounts to send",
        ));
    }
    account.write_access()
}

/// Like [`sendable`], logging the held-back message when the account is read-only.
fn sendable_or_record(archive: &Archive, account: &Account) -> Result<WriteAccess> {
    let access = sendable(account);
    if matches!(access, Err(Error::ReadOnly)) {
        archive.record_dry_run(&account.email)?;
    }
    access
}

/// Complete the SMTP workflow with caller-provided connections (including
/// private trust roots). Filing never re-enters the submission adapter.
pub fn send_smtp_with(
    archive: &Archive,
    account: &Account,
    id: i64,
    blobs: &FileBlobs,
    submission: &mut impl Submission<Error = crate::SubmitError>,
    connect: impl FnOnce() -> Result<crate::RustImap>,
) -> Result<()> {
    let access = sendable_or_record(archive, account)?;
    let item = archive.outbox_item(id)?;
    if account.transport != crate::Transport::Imap
        || item.account != account.email
        || item.state != OutboxState::Queued
    {
        return Err(
            DeliveryError::<crate::SubmitError, moonmail_store::BlobError>::Ineligible.into(),
        );
    }
    let verify = account.provider == crate::Provider::Fastmail && item.rfc_id.is_some();
    if verify {
        archive.prepare_verified_sent_copy(id)?;
    } else {
        archive.prepare_sent_copy(id, account.sent_copy == crate::SentCopy::Append)?;
    }
    transmit_queued(archive, &access, &account.email, id, blobs, submission)?;
    if verify || account.sent_copy == crate::SentCopy::Append {
        let result = connect().and_then(|mut incoming| {
            crate::sent_copy::save_native(&mut incoming, &access, account, archive, blobs, id)
        });
        result.map_err(|error| Error::SentCopyPending(Box::new(error)))?;
    }
    Ok(())
}

/// Complete Microsoft SMTP delivery with safe automatic fallback to Microsoft
/// Graph `/me/sendMail` on SMTP `535 5.7.139` (`SmtpAuthOff`, strictly before
/// `DATA`). When fallback succeeds, Sent is saved by Exchange (`SentCopy::Server`)
/// so no duplicate IMAP Sent append is issued.
pub fn send_smtp_with_graph_fallback(
    archive: &Archive,
    account: &Account,
    id: i64,
    blobs: &FileBlobs,
    submission: &mut impl Submission<Error = crate::SubmitError>,
    make_graph: impl FnOnce() -> Result<crate::graph::Client>,
    connect_imap: impl FnOnce() -> Result<crate::RustImap>,
) -> Result<()> {
    let access = sendable_or_record(archive, account)?;
    let item = archive.outbox_item(id)?;
    if account.transport != crate::Transport::Imap
        || item.account != account.email
        || item.state != OutboxState::Queued
    {
        return Err(
            DeliveryError::<crate::SubmitError, moonmail_store::BlobError>::Ineligible.into(),
        );
    }
    archive.prepare_sent_copy(id, account.sent_copy == crate::SentCopy::Append)?;
    let mut fallback = crate::graph::FallbackSubmission::new(submission, make_graph);
    transmit_queued(archive, &access, &account.email, id, blobs, &mut fallback)?;
    if fallback.used_fallback() {
        archive.server_saved_sent_copy(id)?;
        return Ok(());
    }
    if account.sent_copy == crate::SentCopy::Append {
        let result = connect_imap().and_then(|mut incoming| {
            crate::sent_copy::save_native(&mut incoming, &access, account, archive, blobs, id)
        });
        result.map_err(|error| Error::SentCopyPending(Box::new(error)))?;
    }
    Ok(())
}
