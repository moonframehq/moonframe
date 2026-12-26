use {
    super::*,
    crate::reader_resources::EmbeddedImages,
    std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Resources = Arc<HashMap<String, String>>;

#[cfg(test)]
pub(super) type TestGmailClientFactory = Arc<
    dyn Fn(&Account) -> moonmail_network::Result<moonmail_network::gmail_rest::Client>
        + Send
        + Sync,
>;

#[derive(Default)]
pub(super) struct BodyFetchState {
    job: Option<BodyFetchJob>,
    #[cfg(test)]
    pub(super) test_client: Option<TestGmailClientFactory>,
}

enum BodyFetchOutcome {
    Hydrated(MessageId),
    Offline,
    NotApplicable,
    Failed(String),
}

struct BodyFetchJob {
    message: MessageId,
    cancelled: Arc<AtomicBool>,
    result: Receiver<BodyFetchOutcome>,
}

impl Drop for BodyFetchJob {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl BodyFetchState {
    pub(super) fn cancel(&mut self) {
        self.job = None;
    }
}

#[derive(Default)]
pub(super) struct ImageState {
    embedded: Resources,
    remote: Resources,
    requested: bool,
    skipped: Option<usize>,
    job: Option<ImageJob>,
    #[cfg(test)]
    pub(super) test_download: Option<fn(Vec<String>, &AtomicBool) -> EmbeddedImages>,
}

struct ImageJob {
    message: MessageId,
    cancelled: Arc<AtomicBool>,
    result: Receiver<EmbeddedImages>,
}

impl Drop for ImageJob {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl ImageState {
    pub(super) fn clear_remote(&mut self) {
        if let Some(job) = &self.job {
            job.cancelled.store(true, Ordering::Relaxed);
        }
        self.remote = Default::default();
        self.skipped = None;
        self.requested = false;
    }

    pub(super) fn reset(&mut self) {
        self.clear_remote();
        self.embedded = Default::default();
    }

    /// Local CID images decoded from the selected original. They are not
    /// remote resources, so they are shown without asking.
    pub(super) fn set_embedded(&mut self, images: HashMap<String, String>) {
        self.embedded = images.into();
    }

    pub(super) fn notice(&self, urls: &[String], offline: bool) -> serde_json::Value {
        let status = if urls.is_empty() {
            "HTML".into()
        } else if offline {
            "Remote images blocked in offline demo".into()
        } else if let Some(skipped) = self.skipped {
            if skipped == 0 {
                match self.remote.len() {
                    1 => "1 remote image loaded".into(),
                    n => format!("{n} remote images loaded"),
                }
            } else {
                format!("{} loaded · {skipped} unavailable", self.remote.len())
            }
        } else if self.requested {
            "Loading images…".into()
        } else {
            "Remote images blocked".into()
        };
        json!({"status":status, "present":!urls.is_empty(), "can_load": !offline && (!self.requested || self.skipped.is_some_and(|n| n > 0))})
    }
}

pub(super) fn date_label(value: Option<i64>) -> String {
    value
        .and_then(|value| time::OffsetDateTime::from_unix_timestamp(value).ok())
        .and_then(|date| {
            date.format(&time::format_description::well_known::Rfc2822)
                .ok()
        })
        .unwrap_or_default()
}

use crate::reader_backend::{DocumentSlot, Native, NativePages, ReaderBackend, Renderer, WebKit};

impl Mail {
    pub fn with_documents(mut self, documents: DocumentSlot) -> Self {
        self.documents = documents;
        self
    }

    pub fn with_font_documents(mut self, documents: DocumentSlot) -> Self {
        self.font_documents = documents;
        self
    }

    /// Shows `font` in the font browser, as a page or the native reader.
    pub(super) fn preview_font(&mut self, font: &crate::fonts::ReaderFont) -> Result<()> {
        let revision = self.font_preview_revision.wrapping_add(1);
        if crate::reader_backend::WEB_VIEW {
            let path = self
                .reader_dir
                .as_ref()
                .context("Preview directory is missing")?
                .path()
                .join(format!("font-{}.html", revision % 2));
            std::fs::write(&path, crate::fonts::preview(font)?)?;
            let url = url::Url::from_file_path(path)
                .map_err(|_| anyhow::anyhow!("Invalid preview path"))?;
            self.font_preview_url = format!("{url}?revision={revision}");
        } else {
            let document = crate::fonts::native_preview(font)?;
            self.font_documents.replace(NativePages {
                revision,
                plain: Some(document.into()),
                rich: None,
            });
        }
        self.font_preview_revision = revision;
        Ok(())
    }

    pub(super) fn prepare_reader(&mut self, detail: &MailDetail) -> Result<()> {
        let revision = self.reader_revision.wrapping_add(1);
        // Opened (decrypted) content never goes to a WebKit reader file.
        let opened = self.security.view(detail);
        let detail = opened.as_ref().unwrap_or(detail);

        // Opened (decrypted) content never reaches WebKit, which writes files.
        let renderer = if opened.is_some() {
            Renderer::Native
        } else {
            self.preferences.reader_renderer
        };
        let rich = detail.html.as_deref().map(|s| match renderer {
            Renderer::Native => crate::page::sanitize_images_for_native(
                s,
                self.image_state.embedded.clone(),
                self.image_state.remote.clone(),
            ),
            Renderer::Webkit => crate::page::sanitize_images(
                s,
                self.image_state.embedded.clone(),
                self.image_state.remote.clone(),
            ),
        });
        let fragments = self.reader_fragments(detail, rich);
        let font = &self.reader_font();
        match renderer {
            Renderer::Native => {
                let plain = if fragments.plain_is_text {
                    Native.plain(&detail.text, font)?
                } else {
                    Native.prepare(&fragments.plain, font)?
                };
                self.documents.replace(NativePages {
                    revision,
                    plain: Some(plain.into()),
                    rich: fragments
                        .rich
                        .as_deref()
                        .map(|s| Native.prepare(s, font))
                        .transpose()?
                        .map(Into::into),
                });
                self.web_documents.replace(Default::default());
                self.plain_url.clear();
                self.html_url.clear();
            },
            Renderer::Webkit => {
                self.web_documents.replace(moonframe::WebDocumentPages {
                    revision,
                    style: crate::page::stylesheet(font).into(),
                    plain: Some(fragments.plain.clone().into()),
                    rich: fragments.rich.clone().map(Into::into),
                });
                if self.use_warm_webkit() {
                    self.plain_url.clear();
                    self.html_url.clear();
                } else {
                    let directory = self
                        .reader_dir
                        .as_ref()
                        .context("Reader directory is missing")?
                        .path();
                    let web = |alternative| WebKit {
                        directory,
                        alternative,
                        revision,
                    };
                    let plain_url = web("plain").prepare(&fragments.plain, font)?;
                    let html_url = fragments
                        .rich
                        .as_deref()
                        .map(|s| web("message").prepare(s, font))
                        .transpose()?
                        .unwrap_or_default();
                    self.plain_url = plain_url;
                    self.html_url = html_url;
                }
                self.documents.replace(NativePages::default());
            },
        }
        self.reader_revision = revision;
        Ok(())
    }

    pub(super) fn rebuild_reader(&mut self) -> Result<()> {
        self.reader_view_dirty = true;
        let detail = self.loaded_selected()?;
        let result = self.prepare_reader(&detail);
        self.selected = Some(detail);
        result
    }

    pub(super) fn auto_load_images(&mut self) {
        if self.demo
            || self.reader_links.image_urls.is_empty()
            || self.image_state.skipped.is_some()
        {
            return;
        }
        if let Ok((false, trusted)) = self.selected_image_policy()
            && (self.preferences.load_remote_images
                || (self.preferences.trusted_remote_images && trusted))
        {
            self.request_remote_images();
        }
    }

    pub(super) fn selected_image_policy(&self) -> Result<(bool, bool)> {
        let id = self
            .selected
            .as_ref()
            .context("Select a message")?
            .summary
            .id;
        Ok(self.archive()?.remote_image_policy(id)?)
    }

    pub(super) fn refresh_image_policy(&mut self) -> Result<()> {
        if self.demo || self.selected.is_none() || self.reader_links.image_urls.is_empty() {
            return Ok(());
        }
        let (blocked, trusted) = self.selected_image_policy()?;
        if blocked && self.image_state.requested {
            let rendered = !self.image_state.remote.is_empty();
            self.image_state.clear_remote();
            if rendered {
                self.rebuild_reader()?;
            }
        } else if !blocked
            && !self.image_state.requested
            && self.preferences.trusted_remote_images
            && trusted
        {
            self.request_remote_images();
        }
        Ok(())
    }

    fn request_remote_images(&mut self) {
        if self.reader_links.image_urls.is_empty() {
            return;
        }
        if self.image_state.skipped.is_some_and(|n| n > 0) {
            self.image_state.skipped = None;
        }
        self.image_state.requested = true;
        self.start_image_job();
    }

    fn start_image_job(&mut self) {
        let Some(detail) = &self.selected else {
            return;
        };
        if !self.image_state.requested
            || self.image_state.job.is_some()
            || self.image_state.skipped.is_some()
        {
            return;
        }
        let urls = self.reader_links.image_urls.clone();
        #[cfg(test)]
        let download = self
            .image_state
            .test_download
            .unwrap_or(crate::remote_images::download);
        #[cfg(not(test))]
        let download = crate::remote_images::download;
        let (send, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let wake = Arc::clone(&self.wake);
        std::thread::spawn(move || {
            let _ = send.send(download(urls, &stop));
            wake();
        });
        self.image_state.job = Some(ImageJob {
            message: detail.summary.id,
            cancelled,
            result,
        });
    }

    pub(super) fn poll_images(&mut self) -> Result<bool> {
        let Some(job) = &self.image_state.job else {
            return Ok(false);
        };
        let result = match job.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let current = !job.cancelled.load(Ordering::Relaxed)
            && self
                .selected
                .as_ref()
                .is_some_and(|detail| detail.summary.id == job.message);
        self.image_state.job = None;
        if current && !self.selected_image_policy()?.0 {
            let result = result.unwrap_or_else(|| EmbeddedImages {
                resources: Default::default(),
                skipped: self.reader_links.image_urls.len(),
            });
            self.image_state.remote = result.resources.into();
            self.image_state.skipped = Some(result.skipped);
            self.rebuild_reader()?;
        } else if current {
            self.image_state.clear_remote();
        } else {
            // At most one download worker, even when rapidly navigating messages.
            self.start_image_job();
        }
        Ok(true)
    }

    /// Start an on-demand `Lane::Now` Gmail REST raw body download when opening
    /// a headers-only message (`detail.blob.is_empty()`). Performs zero file or
    /// SQLite I/O on the UI thread: all archive/account lookups and network I/O
    /// run on the background worker, which wakes the window when complete.
    pub(super) fn request_gmail_rest_body(&mut self, id: MessageId) -> bool {
        if self.demo {
            return false;
        }
        if self
            .body_fetch
            .job
            .as_ref()
            .is_some_and(|job| job.message == id)
        {
            self.view.set_notice("Loading message body…");
            return true;
        }
        self.body_fetch.cancel();
        let (send, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let wake = Arc::clone(&self.wake);
        let root = self.root.clone();
        let writer = self.writer_handle.clone();
        #[cfg(test)]
        let test_client = self.body_fetch.test_client.clone();
        let spawned = std::thread::Builder::new()
            .name("moonmail-body-fetch".into())
            .spawn(move || {
                let outcome = (|| -> BodyFetchOutcome {
                    if stop.load(Ordering::Acquire) {
                        return BodyFetchOutcome::NotApplicable;
                    }
                    let Ok(archive) = Archive::open_read_only(&root) else {
                        return BodyFetchOutcome::NotApplicable;
                    };
                    let Ok(account_email) = archive.message_account(id) else {
                        return BodyFetchOutcome::NotApplicable;
                    };
                    let Ok(Some((remote_id, false))) =
                        archive.gmail_rest_remote_for_message(&account_email, id)
                    else {
                        return BodyFetchOutcome::NotApplicable;
                    };
                    let Ok(Some(account)) = Account::load_for(&root, &account_email) else {
                        return BodyFetchOutcome::NotApplicable;
                    };
                    if account.transport != moonmail_network::Transport::GmailRest {
                        return BodyFetchOutcome::NotApplicable;
                    }
                    if account.offline {
                        return BodyFetchOutcome::Offline;
                    }
                    #[cfg(test)]
                    let client = match test_client {
                        Some(make) => match make(&account) {
                            Ok(client) => client,
                            Err(error) => return BodyFetchOutcome::Failed(format!("{error:#}")),
                        },
                        None => {
                            match moonmail_network::gmail_rest::Client::connect_live(&account) {
                                Ok(client) => client,
                                Err(error) => {
                                    return BodyFetchOutcome::Failed(format!("{error:#}"));
                                },
                            }
                        },
                    };
                    #[cfg(not(test))]
                    let client = match moonmail_network::gmail_rest::Client::connect_live(&account)
                    {
                        Ok(client) => client,
                        Err(error) => return BodyFetchOutcome::Failed(format!("{error:#}")),
                    };
                    match client.fetch_raw_message_with_writer(
                        &root,
                        &account.email,
                        &remote_id,
                        moonmail_network::gmail_rest::Lane::Now,
                        writer,
                        &|| stop.load(Ordering::Acquire),
                    ) {
                        Ok((hydrated_id, _)) => BodyFetchOutcome::Hydrated(hydrated_id),
                        Err(error) => BodyFetchOutcome::Failed(format!("{error:#}")),
                    }
                })();
                let _ = send.send(outcome);
                wake();
            });
        if let Err(error) = spawned {
            self.view
                .set_notice(format!("Could not start message body download: {error}"));
            return true;
        }
        self.body_fetch.job = Some(BodyFetchJob {
            message: id,
            cancelled,
            result,
        });
        self.view.set_notice("Loading message body…");
        true
    }

    /// Poll a finished on-demand Gmail REST raw body download and reload the
    /// reader automatically when the hydrated message is still selected.
    pub(crate) fn poll_body_fetch(&mut self) -> Result<bool> {
        let Some(job) = &self.body_fetch.job else {
            return Ok(false);
        };
        let outcome = match job.result.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let still_selected = !job.cancelled.load(Ordering::Acquire)
            && self
                .selected
                .as_ref()
                .is_some_and(|detail| detail.summary.id == job.message);
        self.body_fetch.job = None;
        match outcome {
            Some(BodyFetchOutcome::Hydrated(fetched_id)) => {
                self.reader_cache.invalidate_message(fetched_id);
                self.wake_background_workers();
                if still_selected {
                    self.select(fetched_id, false)?;
                    return Ok(true);
                }
                Ok(false)
            },
            Some(BodyFetchOutcome::Offline) if still_selected => {
                self.view
                    .set_notice("Account is offline; take it online to download message body");
                Ok(true)
            },
            Some(BodyFetchOutcome::NotApplicable) if still_selected => {
                self.view.set_notice("Message body is not downloaded yet");
                Ok(true)
            },
            Some(BodyFetchOutcome::Failed(error)) if still_selected => {
                self.view
                    .set_notice(format!("Could not download message body: {error}"));
                Ok(true)
            },
            _ => Ok(false),
        }
    }

    pub(super) fn reader_link_target(&self, message: MessageId, index: usize) -> Result<String> {
        anyhow::ensure!(
            self.selected
                .as_ref()
                .is_some_and(|detail| detail.summary.id == message),
            "This link belongs to a different message"
        );
        let url = self
            .reader_links
            .items
            .get(index)
            .context("Link no longer exists")?;
        crate::reader_resources::external_url(url).context("Unsupported external link")
    }

    pub(super) fn handle_reader(&mut self, action: Action, message: &Data) -> Result<()> {
        let id = MessageId(
            message
                .get("message")
                .and_then(Data::as_i64)
                .context("Missing message ID")? as u64,
        );
        if action == Action::ReaderLink {
            let index = usize::try_from(
                message
                    .get("index")
                    .and_then(Data::as_i64)
                    .context("Missing link index")?,
            )?;
            let url = self.reader_link_target(id, index)?;
            open::that_detached(url)?;
        } else {
            let detail = self
                .selected
                .as_ref()
                .filter(|detail| detail.summary.id == id)
                .context("Select this message before loading its images")?;
            let effective = self.security.view(detail);
            anyhow::ensure!(
                effective.as_ref().unwrap_or(detail).html.is_some(),
                "This message has no HTML alternative"
            );
            if action == Action::ReaderRemoteImages {
                anyhow::ensure!(!self.demo, "The demo keeps remote images offline");
                anyhow::ensure!(
                    !self.reader_links.image_urls.is_empty(),
                    "No remote images in this message"
                );
                anyhow::ensure!(
                    !self.selected_image_policy()?.0,
                    "Remote images are blocked for junk and deleted mail"
                );
                self.request_remote_images();
                return Ok(());
            }
            let raw = FileBlobs::new(&self.root).get(&self.archive()?.message_blob(id)?)?;
            let images = crate::reader_resources::images(&raw, &moonmail_mime::MailparseParser)?;
            let count = images.resources.len();
            self.image_state.embedded = images.resources.into();
            self.rebuild_reader()?;
            self.reader_images = format!(
                "{count} embedded images loaded · {} skipped",
                images.skipped
            );
        }
        Ok(())
    }
}
