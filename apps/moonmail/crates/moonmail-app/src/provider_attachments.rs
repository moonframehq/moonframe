use {super::*, moonmail_core::MimeAttachments, std::io::Read};

impl Mail {
    pub(super) fn copy_forward_attachments(&self, draft: &mut Draft, id: MessageId) -> Result<()> {
        crate::forward::copy_attachments(&self.root, self.archive()?, draft, id)
    }

    pub(super) fn handle_attachment(&mut self, action: &str, message: &Data) -> Result<()> {
        if message.get("cancelled").and_then(Data::as_bool) == Some(true) {
            return Ok(());
        }
        let text = |key| message.get(key).and_then(Data::as_str).unwrap_or_default();
        match action {
            "attachments" => {
                let id = MessageId(
                    message
                        .get("message")
                        .and_then(Data::as_i64)
                        .context("Missing message ID")? as u64,
                );
                anyhow::ensure!(
                    self.selected
                        .as_ref()
                        .is_some_and(|detail| detail.summary.id == id),
                    "Select this message before inspecting its attachments"
                );
                self.attachments.clear();
                self.attachment_message = None;
                let blob = self.archive()?.message_blob(id)?;
                let raw = FileBlobs::new(&self.root).get(&blob)?;
                let attachments = moonmail_mime::MailparseParser.attachments(&raw)?;
                self.attachments = attachments;
                self.attachment_message = Some(id);
            },
            "messages_save" => {
                let ids = self.move_selection();
                self.validate_move_choice(message, &ids)?;
                let Some(Data::List(paths)) = message.get("paths") else {
                    bail!("Choose an export folder");
                };
                anyhow::ensure!(paths.len() == 1, "Choose exactly one export folder");
                let path = paths[0].as_str().context("Invalid export folder")?;
                let directory = crate::file_export::messages(
                    self.archive()?,
                    &FileBlobs::new(&self.root),
                    &ids,
                    &PathBuf::from(path),
                )?;
                self.status = format!(
                    "Exported {} original message(s) to {}",
                    ids.len(),
                    directory.display()
                );
            },
            "message_save" => {
                let id = MessageId(
                    message
                        .get("message")
                        .and_then(Data::as_i64)
                        .filter(|id| *id > 0)
                        .context("Missing message ID")? as u64,
                );
                anyhow::ensure!(
                    self.selected
                        .as_ref()
                        .is_some_and(|detail| detail.summary.id == id),
                    "This save panel belongs to another message; reopen Save message"
                );
                let path = PathBuf::from(text("path"));
                crate::file_export::message(
                    self.archive()?,
                    &FileBlobs::new(&self.root),
                    id,
                    &path,
                )?;
                self.status = format!("Saved original message to {}", path.display());
            },
            "attachment_save" | "attachment_preview" => {
                let id = MessageId(
                    message
                        .get("message")
                        .and_then(Data::as_i64)
                        .context("Missing message ID")? as u64,
                );
                anyhow::ensure!(
                    self.attachment_message == Some(id)
                        && self.attachments.iter().any(|item| item.id == text("part")),
                    "This attachment view is stale; reopen the message attachments"
                );
                let blob = self.archive()?.message_blob(id)?;
                let raw = FileBlobs::new(&self.root).get(&blob)?;
                let bytes = moonmail_mime::MailparseParser.attachment(&raw, text("part"))?;
                if action == "attachment_preview" {
                    let item = self
                        .attachments
                        .iter()
                        .find(|item| item.id == text("part"))
                        .context("Attachment disappeared")?;
                    let reader = self.reader_dir.as_ref().map(|dir| dir.path());
                    return preview(reader, &moonmail_mime::attachment_name(&item.name), &bytes);
                }
                let path = PathBuf::from(text("path"));
                anyhow::ensure!(
                    path.is_absolute(),
                    "Choose an absolute destination with Save As"
                );
                crate::file_export::save_new(&path, &bytes)?;
                self.status = format!("Saved attachment to {}", path.display());
            },
            "draft_attach" | "draft_detach" => {
                let mut draft = self.draft.clone().context("Open a draft first")?;
                anyhow::ensure!(
                    draft.id == text("id"),
                    "The file picker belongs to a different draft; reopen the intended draft"
                );
                if action == "draft_attach" {
                    let Some(Data::List(paths)) = message.get("paths") else {
                        bail!("Choose files to attach");
                    };
                    anyhow::ensure!(
                        draft.attachments.len() + paths.len()
                            <= moonmail_store::MAX_DRAFT_ATTACHMENTS,
                        "A draft supports at most 16 attachments"
                    );
                    draft.validate_attachments()?;
                    let mut remaining = moonmail_store::MAX_ATTACHMENT_BYTES
                        - draft.attachments.iter().map(|item| item.bytes).sum::<u64>();
                    let blobs = FileBlobs::attachments(&self.root);
                    for path in paths {
                        let path = PathBuf::from(path.as_str().context("Invalid attachment path")?);
                        anyhow::ensure!(path.is_absolute(), "Choose an absolute attachment path");
                        anyhow::ensure!(
                            std::fs::metadata(&path)?.is_file(),
                            "Attachments must be regular files"
                        );
                        let file = std::fs::File::open(&path)?;
                        let metadata = file.metadata()?;
                        anyhow::ensure!(metadata.is_file(), "Attachments must be regular files");
                        anyhow::ensure!(
                            metadata.len() <= remaining,
                            "Attachments exceed 25 MiB total"
                        );
                        let mut bytes = Vec::new();
                        file.take(remaining + 1).read_to_end(&mut bytes)?;
                        anyhow::ensure!(
                            bytes.len() as u64 <= remaining,
                            "Attachments exceed 25 MiB total"
                        );
                        remaining -= bytes.len() as u64;
                        let name = moonmail_mime::attachment_name(
                            &path
                                .file_name()
                                .context("Missing filename")?
                                .to_string_lossy(),
                        );
                        let blob = blobs.put(&bytes)?;
                        draft.attachments.push(moonmail_store::DraftAttachment {
                            calendar_reply: false,
                            id: uuid::Uuid::new_v4().to_string(),
                            name,
                            blob,
                            bytes: bytes.len() as u64,
                        });
                    }
                } else {
                    let part = text("part");
                    anyhow::ensure!(
                        draft.attachments.iter().any(|item| item.id == part),
                        "Attachment no longer exists in this draft"
                    );
                    draft.attachments.retain(|item| item.id != part);
                }
                // One durable edit after every selected file has been copied.
                // Failed batches may leave unreferenced blobs, but no partial draft.
                let draft_to_save = draft.clone();
                self.write_high("save_draft_attachments", move |archive| {
                    archive.save_draft(&draft_to_save)
                })?;
                self.draft = Some(draft);
                self.draft_before = None;
            },
            _ => {},
        }
        Ok(())
    }
}

/// Shows a copy of an attachment in Quick Look.
#[cfg(target_os = "macos")]
fn preview(_reader: Option<&std::path::Path>, name: &str, bytes: &[u8]) -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join(name);
    crate::file_export::save_new(&path, bytes)?;
    let mut preview = std::process::Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .arg(path)
        .spawn()
        .context("Could not open Quick Look")?;
    std::thread::spawn(move || {
        let _ = preview.wait();
        drop(directory);
    });
    Ok(())
}

/// Opens a copy of an attachment in its usual app. Nothing says when that
/// app is done with the file, so it stays in the reader's folder, which goes
/// when Moonmail quits.
#[cfg(not(target_os = "macos"))]
fn preview(reader: Option<&std::path::Path>, name: &str, bytes: &[u8]) -> Result<()> {
    anyhow::ensure!(
        opens_safely(name),
        "Only images, PDFs and plain text open directly. Save this file first"
    );
    let reader = reader.context("Preview directory is missing")?;
    let path = tempfile::tempdir_in(reader)?.keep().join(name);
    crate::file_export::save_new(&path, bytes)?;
    open::that_detached(path).context("Could not open the attachment")
}

/// Kinds that only display. Unlike Quick Look, a usual app runs what it is
/// given: a web page's scripts, a document's macros, a program.
#[cfg(any(test, not(target_os = "macos")))]
fn opens_safely(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["gif", "jpeg", "jpg", "pdf", "png", "txt", "webp"]
                .contains(&extension.to_ascii_lowercase().as_str())
        })
}

#[cfg(test)]
mod preview_tests {
    #[test]
    fn only_files_that_display_open_without_saving() {
        for name in ["photo.JPG", "invoice.pdf", "notes.txt"] {
            assert!(super::opens_safely(name), "{name}");
        }
        for name in [
            "page.html",
            "run.desktop",
            "invoice.pdf.sh",
            "macro.docm",
            "pdf",
        ] {
            assert!(!super::opens_safely(name), "{name}");
        }
    }
}
