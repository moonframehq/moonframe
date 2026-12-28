use crate::sync::*;

/// Managed `ArchiveWriterHandle` path: keeps network scans and `StoredMime::prepare`
/// completely off the writer thread and avoids cross-account `TEMP` table collisions.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_folder_managed<I: IncomingMail>(
    incoming: &mut I,
    account: &Account,
    store: &mut SyncStore<'_>,
    blobs: &FileBlobs,
    (folder, retire_drafts): (&str, bool),
    limit: Option<usize>,
    mut progress: impl FnMut(String),
    cancelled: impl Fn() -> bool,
) -> std::result::Result<FolderSync, SyncError<I::Error>> {
    let mut skipped = 0;
    let mut processed = 0usize;
    let mut has_more = false;
    let parser = StalwartParser::default();
    progress(format!("Checking {folder}"));
    check_cancel(&cancelled)?;
    let mailbox = {
        let email = account.email.clone();
        let name = folder.to_owned();
        store.write_low("sync_mailbox", move |archive| {
            archive.mailbox(&email, &name)
        })?
    };
    let (base_generation, previous) = store.reader().mailbox_inventory_base(mailbox)?;
    let mut chunks = Vec::new();
    let mut scan_upper = 0u32;
    let outcome = incoming
        .scan_changes(folder, previous, |epoch, upper, batch| {
            check_cancel(&cancelled)?;
            scan_upper = upper;
            match batch {
                InventoryBatch::Metadata(rows) => {
                    chunks.push(OwnedInventoryBatch::Metadata(epoch, upper, rows.to_vec()));
                },
                InventoryBatch::Live(uids) => {
                    chunks.push(OwnedInventoryBatch::Live(epoch, upper, uids.to_vec()));
                },
                InventoryBatch::Flags(flags) => {
                    let owned = flags
                        .iter()
                        .map(|f| SyncFlags {
                            uid: f.uid,
                            seen: f.seen,
                            starred: f.starred,
                            keywords: f.keywords.clone(),
                        })
                        .collect();
                    chunks.push(OwnedInventoryBatch::Flags(epoch, upper, owned));
                },
                InventoryBatch::Vanished(lo, hi) => {
                    chunks.push(OwnedInventoryBatch::Vanished(epoch, upper, lo, hi));
                },
            }
            check_cancel(&cancelled)
        })
        .map_err(|error| match error {
            ScanError::Incoming(error) => SyncError::Incoming(error),
            ScanError::Sink(error) => error,
        })?;
    check_cancel(&cancelled)?;
    let (epoch, modseq, generation, missing_messages) = match outcome {
        ScanOutcome::Unchanged(base) => {
            return Ok(FolderSync {
                skipped: 0,
                epoch: base.epoch,
                has_more: false,
            });
        },
        ScanOutcome::Complete { kind, modseq } => {
            // Stage in bounded 250-row `write_low` tasks keyed by an isolated
            // `scan_id` so `write_high` user clicks preempt between slices and
            // concurrent account syncs never collide on shared TEMP tables.
            const STAGE_SLICE: usize = 250;
            let scan_id = store.write_low("sync_begin_scan", move |archive| {
                archive.begin_managed_sync_scan(mailbox, base_generation)
            })?;
            let mut scanned_metadata = Vec::new();
            let staged: std::result::Result<(u32, i64), SyncError<I::Error>> = (|| {
                for chunk in chunks {
                    check_cancel(&cancelled)?;
                    match chunk {
                        OwnedInventoryBatch::Metadata(epoch, upper, rows) => {
                            if rows.is_empty() {
                                store.write_low("sync_stage_inventory", move |archive| {
                                    archive.stage_managed_sync_inventory(scan_id, epoch, upper, &[])
                                })?;
                            } else {
                                scanned_metadata.extend(rows.iter().cloned());
                                for slice in rows.chunks(STAGE_SLICE) {
                                    check_cancel(&cancelled)?;
                                    let slice = slice.to_vec();
                                    store.write_low("sync_stage_inventory", move |archive| {
                                        archive.stage_managed_sync_inventory(
                                            scan_id, epoch, upper, &slice,
                                        )
                                    })?;
                                }
                            }
                        },
                        OwnedInventoryBatch::Live(epoch, upper, uids) => {
                            if uids.is_empty() {
                                store.write_low("sync_stage_live", move |archive| {
                                    archive.stage_managed_sync_live(scan_id, epoch, upper, &[])
                                })?;
                            } else {
                                for slice in uids.chunks(STAGE_SLICE) {
                                    check_cancel(&cancelled)?;
                                    let slice = slice.to_vec();
                                    store.write_low("sync_stage_live", move |archive| {
                                        archive
                                            .stage_managed_sync_live(scan_id, epoch, upper, &slice)
                                    })?;
                                }
                            }
                        },
                        OwnedInventoryBatch::Flags(epoch, upper, flags) => {
                            if flags.is_empty() {
                                store.write_low("sync_stage_flags", move |archive| {
                                    archive.stage_managed_sync_flags(scan_id, epoch, upper, &[])
                                })?;
                            } else {
                                for slice in flags.chunks(STAGE_SLICE) {
                                    check_cancel(&cancelled)?;
                                    let slice = slice.to_vec();
                                    store.write_low("sync_stage_flags", move |archive| {
                                        archive
                                            .stage_managed_sync_flags(scan_id, epoch, upper, &slice)
                                    })?;
                                }
                            }
                        },
                        OwnedInventoryBatch::Vanished(epoch, upper, lo, hi) => {
                            store.write_low("sync_stage_vanished", move |archive| {
                                archive.stage_managed_sync_vanished(scan_id, epoch, upper, lo, hi)
                            })?;
                        },
                    }
                }
                check_cancel(&cancelled)?;
                Ok(store.write_low("sync_merge_inventory", move |archive| {
                    archive.merge_managed_sync_scan(scan_id, mailbox, kind, retire_drafts)
                })?)
            })();
            let (epoch, generation) = match staged {
                Ok(result) => result,
                Err(error) => {
                    let _ = store.write_low("sync_discard_scan", move |archive| {
                        archive.discard_managed_sync_scan(scan_id)
                    });
                    return Err(error);
                },
            };
            // Compute missing messages off the writer thread on the read-only handle.
            let missing =
                store
                    .reader()
                    .filter_missing_sync_messages(mailbox, epoch, &scanned_metadata)?;
            (epoch, modseq, generation, missing)
        },
    };
    let required_uids: Vec<u32> = missing_messages.iter().map(|m| m.uid).collect();
    'chunks: for chunk in missing_messages.chunks(100) {
        check_cancel(&cancelled)?;
        if limit.is_some_and(|max| processed >= max) {
            has_more = true;
            break;
        }
        let chunk_owned = chunk.to_vec();
        let messages = store.write_low("sync_link_cached", move |archive| {
            archive.link_cached_messages_for_generation(mailbox, epoch, generation, chunk_owned)
        })?;
        let mut remaining = messages.as_slice();
        while let Some(first) = remaining.first() {
            check_cancel(&cancelled)?;
            if limit.is_some_and(|max| processed >= max) {
                has_more = true;
                break 'chunks;
            }
            if first.size > BODY_LIMIT {
                skipped += 1;
                processed += 1;
                progress(format!("Skipped UID {}: exceeds 64 MiB", first.uid));
                remaining = &remaining[1..];
                continue;
            }
            let budget = limit.map_or(usize::MAX, |max| max.saturating_sub(processed));
            let count = body_batch_len(remaining).min(budget).max(1);
            let (batch, rest) = remaining.split_at(count);
            remaining = rest;
            let uids: Vec<_> = batch.iter().map(|m| m.uid).collect();
            let mut bodies = if count > 1 {
                incoming.fetch_batch(&uids).map_err(SyncError::Incoming)?
            } else {
                Default::default()
            };
            for message in batch {
                check_cancel(&cancelled)?;
                let raw = match bodies.remove(&message.uid) {
                    Some(raw) => raw,
                    None => match incoming.fetch(message.uid).map_err(SyncError::Incoming)? {
                        Some(raw) => raw,
                        None => continue,
                    },
                };
                check_cancel(&cancelled)?;
                // Blob I/O, hashing, and MIME parsing stay off the writer thread.
                let stored = match StoredMime::prepare(&parser, blobs, &raw) {
                    Ok(stored) => stored,
                    Err(IngestError::Parser(_)) => {
                        skipped += 1;
                        processed += 1;
                        progress(format!("Skipped UID {}: can't be read", message.uid));
                        continue;
                    },
                    Err(error) => return Err(error.into()),
                };
                let email = account.email.clone();
                let origin = message
                    .gmail
                    .as_ref()
                    .map(|g| format!("imap:gmail:{}", g.msgid))
                    .unwrap_or_else(|| format!("imap:{mailbox}:{epoch}:{}", message.uid));
                let uid = message.uid;
                let seen = message.seen;
                let starred = message.starred;
                let received_at = message.received_at;
                let keywords = message.keywords.clone();
                let gmail = message.gmail.clone();
                store.write_low("sync_ingest_staged", move |archive| {
                    archive.ingest_stored_for_generation(
                        IncomingMessage {
                            account: &email,
                            mailbox,
                            origin: &origin,
                            epoch,
                            uid: Some(uid),
                            seen,
                            starred,
                            received_at,
                            raw: stored,
                        },
                        &keywords,
                        gmail.as_ref(),
                        generation,
                    )
                })?;
                processed += 1;
                progress(format!("Downloaded {} · UID {}", folder, message.uid));
            }
        }
    }
    check_cancel(&cancelled)?;
    if !has_more && let Some(modseq) = modseq {
        store.write_low("sync_publish_checkpoint", move |archive| {
            archive.publish_sync_checkpoint_for_generation(
                mailbox,
                epoch,
                scan_upper,
                generation,
                modseq,
                &required_uids,
            )
        })?;
    }
    Ok(FolderSync {
        skipped,
        epoch,
        has_more,
    })
}
