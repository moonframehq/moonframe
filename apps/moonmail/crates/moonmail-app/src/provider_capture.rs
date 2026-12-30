//! Puts the provider in the state a screenshot shows, one view at a time.

#[path = "provider_capture_mail.rs"]
mod fixtures;

use {super::*, std::path::Path};

/// A synthetic message to put in an account's Inbox.
struct Arrival {
    account: &'static str,
    origin: &'static str,
    seen: bool,
    received_at: i64,
    raw: &'static str,
}

impl Mail {
    /// Prepare actual provider state synchronously before the native scene timer.
    /// The harness owns this synthetic archive and the exported reader files.
    pub(crate) fn capture_snapshot(root: &Path, view: &str) -> Result<serde_json::Value> {
        anyhow::ensure!(
            std::env::var_os("MOONMAIL_DEMO").is_some(),
            "Capture requires synthetic demo mode"
        );
        let mut mail = Self::new(root.to_owned(), true);
        mail.initialize()?;
        mail.prepare_view(root, view)?;
        let selected = mail
            .selected
            .as_ref()
            .context("Capture needs a selected message")?
            .summary
            .id;
        mail.open_view(view, selected)?;
        let mut snapshot = mail.snapshot()?;
        if !mail.scrambled {
            keep_reader_files(root, &mut snapshot)?;
        }
        Ok(snapshot)
    }

    /// What `view` needs before there has to be an open message: its accounts,
    /// its mail and what is selected.
    fn prepare_view(&mut self, root: &Path, view: &str) -> Result<()> {
        if let Some(name) = view.strip_prefix("layout-") {
            return self.ask("layout", [("value", name.into())]);
        }
        if let Some(mode) = view.strip_prefix("calendars") {
            let captured = calendar::capture(root, mode.trim_start_matches('-'))?;
            self.calendar_slot.with(|cal| cal.view = Some(captured));
            return Ok(());
        }
        if view == "meeting-brief" {
            return self.prepare_meeting_brief(root);
        }
        if view == "reply-zero" {
            return self.prepare_reply_zero(root);
        }
        if view == "subscriptions" {
            return self.prepare_subscriptions(root);
        }
        if view.starts_with("outbox") {
            self.handle_outbox(Action::OutboxOpen, &Data::Nil)?;
            self.write_high("capture_reconcile_sent", |archive| {
                archive.reconcile_sent("you@example.com")
            })?;
            return Ok(());
        }
        match view {
            "accounts" => save_accounts(root),
            "address-pattern-reply" => self.reply_from_pattern(root),
            "address-pattern-settings" => {
                save_patterned_account(root)?;
                Account::preset(moonmail_network::Provider::Google, "alex@gmail.com")?
                    .save(root)?;
                Ok(())
            },
            "from-menu" => self.save_identities(root),
            "inbox" => self.show_inbox(root),
            "safety-reader" | "safety-verified" => self.show_safety(root, fixtures::RECEIPT),
            "safety-route" => self.show_safety(root, fixtures::LIST_POST),
            "safety-unsafe" => self.show_safety(root, fixtures::PHISHING),
            "scrambled" => self.ask("toggle_scramble", []),
            "search-results" => self.save_searches(),
            "selection-all-table" | "selection-cmd-card" | "selection-shift-table" => {
                self.select_rows(view)
            },
            "unread-navigation" => {
                self.selected = None;
                self.seek_message(false, true)
            },
            _ => Ok(()),
        }
    }

    /// What `view` shows of the open message, `selected`.
    fn open_view(&mut self, view: &str, selected: MessageId) -> Result<()> {
        let action = match view {
            "attachments" => "attachments",
            "columns" | "threads" => "expand",
            "correspondence" => "related_next",
            "forward" => "forward",
            "identity-compose" => "compose",
            "images" => "reader_images",
            "partitions" => return self.open_partition(),
            "people" => "people",
            "rules" => return self.apply_rule(selected),
            "security-details" => return self.open_security_details(selected),
            "tags" => return self.tag(selected),
            "toolbar-custom" => {
                self.write_high("capture_mute", move |archive| {
                    archive.set_thread_muted(selected, true)
                })?;
                return Ok(());
            },
            _ => return Ok(()),
        };
        self.ask(
            action,
            [
                ("message", id_data(selected)),
                ("id", id_data(selected)),
                ("anchor", id_data(selected)),
            ],
        )
    }

    /// Send the provider what a mod would: `action` with `fields`.
    fn ask<const N: usize>(&mut self, action: &str, fields: [(&str, Data); N]) -> Result<()> {
        self.handle(Data::map(
            [("action", Data::from(action))].into_iter().chain(fields),
        ))
    }

    fn arrive(&mut self, root: &Path, arrival: Arrival) -> Result<MessageId> {
        let raw = moonmail_store::StoredMime::prepare(
            &moonmail_mime::StalwartParser::default(),
            &FileBlobs::new(root),
            arrival.raw.as_bytes(),
        )?;
        self.write_high("capture_ingest", move |archive| {
            let mailbox = archive.mailbox(arrival.account, "INBOX")?;
            archive.ingest_stored_with_keywords(
                moonmail_store::IncomingMessage {
                    account: arrival.account,
                    mailbox,
                    origin: arrival.origin,
                    epoch: 0,
                    uid: None,
                    seen: arrival.seen,
                    starred: false,
                    received_at: arrival.received_at,
                    raw,
                },
                &[],
            )
        })
    }

    fn show_inbox(&mut self, root: &Path) -> Result<()> {
        let id = self.arrive(
            root,
            Arrival {
                account: "studio@example.net",
                origin: "studio-review",
                seen: false,
                received_at: 0,
                raw: fixtures::REVIEW,
            },
        )?;
        self.ask("inbox", [])?;
        self.select(id, true)
    }

    fn show_safety(&mut self, root: &Path, raw: &'static str) -> Result<()> {
        let account = "you@example.com";
        Account::fastmail(account)?.save(root)?;
        let id = self.arrive(
            root,
            Arrival {
                account,
                origin: "safety-capture",
                seen: true,
                received_at: 1_796_030_042,
                raw,
            },
        )?;
        self.reader_worker = None;
        self.refresh()?;
        self.select(id, true)
    }

    fn reply_from_pattern(&mut self, root: &Path) -> Result<()> {
        save_patterned_account(root)?;
        let id = self.arrive(
            root,
            Arrival {
                account: "alex@example.org",
                origin: "pattern-capture",
                seen: true,
                received_at: 1_796_114_400,
                raw: fixtures::PULL_REQUEST,
            },
        )?;
        self.refresh()?;
        self.select(id, false)?;
        self.ask("reply_all", [])
    }

    fn save_identities(&mut self, root: &Path) -> Result<()> {
        for email in ["you@example.com", "work@example.org", "studio@example.net"] {
            Account::fastmail(email)?.save(root)?;
        }
        self.write_high("capture_identity", |archive| {
            archive.save_identity(&moonmail_store::Identity {
                id: "studio-alias".into(),
                account: "studio@example.net".into(),
                name: "Design team".into(),
                address: "design@example.net".into(),
                ..Default::default()
            })
        })?;
        Ok(())
    }

    /// Two saved searches, one within the other, the outer one open.
    fn save_searches(&mut self) -> Result<()> {
        while self.index_pending()? {}
        for (name, source) in [
            ("Unread mail", "is:unread"),
            ("Clara history", "(from:clara OR to:clara) NOT in:Trash"),
        ] {
            self.ask("search", [("value", source.into())])?;
            self.ask("search_save", [("name", name.into())])?;
        }
        let parent = self
            .archive()?
            .saved_searches()?
            .into_iter()
            .find(|search| search.name == "Clara history")
            .context("Missing source search")?
            .id;
        self.ask("search", [("value", "is:unread".into())])?;
        self.ask(
            "search_save",
            [
                ("name", "Unread Clara".into()),
                ("sources", Data::List(vec![Data::Integer(parent)])),
            ],
        )?;
        self.ask("search_open", [("id", Data::Integer(parent))])?;
        let Some(first) = self.page.rows.first().map(|row| row.id) else {
            return Ok(());
        };
        self.select(first, true)
    }

    /// Several rows chosen, as a Shift-click, a Command-click or Select All does.
    fn select_rows(&mut self, view: &str) -> Result<()> {
        self.background = None;
        self.reader_worker = None;
        self.count_scope()?;
        let ids = self.visible_message_ids()?;
        if view == "selection-all-table" {
            if let Some(first) = ids.first() {
                self.ask("select", [("id", id_data(*first))])?;
            }
            return self.ask("select_all", []);
        }
        let [first, _, third, _, fifth, ..] = ids[..] else {
            return Ok(());
        };
        self.ask("select", [("id", id_data(first))])?;
        if view == "selection-shift-table" {
            return self.ask(
                "select",
                [("id", id_data(fifth)), ("shift", Data::Bool(true))],
            );
        }
        for id in [third, fifth] {
            self.ask(
                "select",
                [("id", id_data(id)), ("secondary", Data::Bool(true))],
            )?;
        }
        Ok(())
    }

    fn tag(&mut self, selected: MessageId) -> Result<()> {
        let account = self.archive()?.message_account(selected)?;
        self.write_high("capture_tags", move |archive| {
            archive.set_keywords(&[selected], "project-work", true)?;
            archive.set_keyword_label(&account, "project-work", "Work projects")?;
            archive.set_keyword_label(&account, "$label1", "Follow up")
        })?;
        Ok(())
    }

    fn apply_rule(&mut self, selected: MessageId) -> Result<()> {
        let folder = self
            .archive()?
            .mailboxes()?
            .into_iter()
            .find(|b| b.name == "INBOX")
            .context("Rule source folder")?;
        let rule = moonmail_store::KeywordRule {
            id: 0,
            revision: 0,
            mailbox: folder.id,
            name: "Follow up on new mail".into(),
            source: "NOT keyword:finished".into(),
            destination: None,
            predicate: moonmail_core::MailPredicate::Not(Box::new(
                moonmail_core::MailPredicate::Keyword("finished".into()),
            )),
            keyword: "followup".into(),
            value: true,
            enabled: true,
        };
        self.write_high("capture_rule", move |archive| {
            let id = archive.save_keyword_rule(&rule)?;
            archive.apply_keyword_rule(id, 1, &[selected])
        })?;
        Ok(())
    }

    fn open_partition(&mut self) -> Result<()> {
        let predicate = moonmail_core::MailPredicate::Account("you@example.com".into());
        let id = self.write_high("capture_partition", move |archive| {
            let id =
                archive.save_search("All demo senders", "account:you@example.com", &predicate)?;
            archive.set_search_partition(id, Some(moonmail_store::PartitionField::Sender))?;
            Ok(id)
        })?;
        self.ask("partition_open", [("id", Data::Integer(id))])
    }

    fn open_security_details(&mut self, selected: MessageId) -> Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.security.snapshot()["verdict"].is_null() {
            anyhow::ensure!(
                std::time::Instant::now() < deadline,
                "Timed out verifying the capture fixture"
            );
            self.poll_reader()?;
            self.poll_security()?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.ask("security_details", [("message", id_data(selected))])
    }

    fn prepare_reply_zero(&mut self, root: &Path) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let inbox_msgs = [
            (
                "rz-1",
                now - 6 * 86_400,
                "Message-ID: <rz-1@example.org>\r\nFrom: Clara Jensen <clara@example.org>\r\nTo: you@example.com\r\nSubject: Q4 Apollo renewal redlines — need your sign-off\r\n\r\nCan you confirm the SLA wording by Thursday?",
            ),
            (
                "rz-2",
                now - 5 * 86_400,
                "Message-ID: <rz-2@example.org>\r\nFrom: Julian Park <julian@studio.example>\r\nTo: you@example.com\r\nSubject: Print proof approval for winter issue\r\n\r\nAre we good to send the final cover proofs to press?",
            ),
            (
                "rz-3",
                now - 86_400,
                "Message-ID: <rz-3@example.org>\r\nFrom: Maya Lin <maya@design.example>\r\nTo: you@example.com\r\nSubject: Workshop agenda feedback\r\n\r\nLet me know if you want to add a live demo slot.",
            ),
        ];
        for (origin, received_at, raw) in inbox_msgs {
            self.arrive(
                root,
                Arrival {
                    account: "you@example.com",
                    origin,
                    seen: false,
                    received_at,
                    raw,
                },
            )?;
        }
        let sent_raw = moonmail_store::StoredMime::prepare(
            &moonmail_mime::StalwartParser::default(),
            &FileBlobs::new(root),
            b"Message-ID: <rz-sent-1@example.com>\r\nFrom: You <you@example.com>\r\nTo: Sam Patel <sam@partner.io>\r\nSubject: Updated integration timeline\r\n\r\nFollowing up on the sandbox credentials.",
        )?;
        self.write_high("capture_rz_sent", move |archive| {
            let sent = archive.mailbox("you@example.com", "Sent")?;
            archive.mailbox_server_role(sent, Some(MailboxRole::Sent))?;
            archive.ingest_stored_with_keywords(
                moonmail_store::IncomingMessage {
                    account: "you@example.com",
                    mailbox: sent,
                    origin: "rz-sent-1",
                    epoch: 0,
                    uid: None,
                    seen: true,
                    starred: false,
                    received_at: now - 5 * 86_400,
                    raw: sent_raw,
                },
                &[],
            )
        })?;
        self.ask("reply_zero_open", [])
    }

    fn prepare_subscriptions(&mut self, root: &Path) -> Result<()> {
        let now = chrono::Utc::now().timestamp();
        let batches: &[(&str, &str, &str, usize, usize)] = &[
            (
                "Weekly Cloud Deals <deals@cloudpromo.example>",
                "List-Unsubscribe: <https://unsub.cloudpromo.example/u/1>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "Save 40% on managed GPUs this week",
                12,
                1,
            ),
            (
                "Daily Startup Digest <digest@news.example>",
                "List-Id: \"Daily Startup Digest\" <digest.news.example>\r\nList-Unsubscribe: <https://news.example/unsub>, <mailto:leave@news.example>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "Funding rounds and product launches",
                9,
                1,
            ),
            (
                "Retail Flash Alerts <alerts@shopflash.example>",
                "List-Unsubscribe: <https://shopflash.example/optout>\r\n",
                "48-hour member sale ends tonight",
                7,
                0,
            ),
            (
                "Design Systems Weekly <hello@designweekly.example>",
                "List-Id: \"Design Systems Weekly\" <weekly.designweekly.example>\r\nList-Unsubscribe: <https://designweekly.example/unsubscribe>\r\n",
                "Issue #142: Token typography scales",
                5,
                4,
            ),
            (
                "Rust Core Announcements <announce@lists.rust.example>",
                "List-Id: \"Rust Core Announcements\" <announce.lists.rust.example>\r\nList-Unsubscribe: <mailto:announce-leave@lists.rust.example>\r\n",
                "Compiler release notes",
                6,
                5,
            ),
        ];
        for (b_idx, (from, headers, subject, total, read)) in batches.iter().enumerate() {
            for i in 0..*total {
                let raw = format!(
                    "Message-ID: <sub-{b_idx}-{i}@example>\r\nFrom: {from}\r\nTo: you@example.com\r\nSubject: {subject} #{i}\r\n{headers}\r\nBody"
                );
                let stored = moonmail_store::StoredMime::prepare(
                    &moonmail_mime::StalwartParser::default(),
                    &FileBlobs::new(root),
                    raw.as_bytes(),
                )?;
                let origin = format!("sub-{b_idx}-{i}");
                let seen = i < *read;
                let ts = now - ((b_idx as i64) * 3600 + (i as i64) * 86_400);
                self.write_high("capture_sub_ingest", move |archive| {
                    let inbox = archive.mailbox("you@example.com", "INBOX")?;
                    archive.ingest_stored_with_keywords(
                        moonmail_store::IncomingMessage {
                            account: "you@example.com",
                            mailbox: inbox,
                            origin: &origin,
                            epoch: 0,
                            uid: None,
                            seen,
                            starred: false,
                            received_at: ts,
                            raw: stored,
                        },
                        &[],
                    )
                })?;
            }
        }
        self.ask("subscriptions_refresh", [])
    }

    fn prepare_meeting_brief(&mut self, root: &Path) -> Result<()> {
        self.prepare_reply_zero(root)?;
        let captured = calendar::capture(root, "week")?;
        let view_json = serde_json::to_value(&captured)?;
        let rev = view_json["revision"].as_str().unwrap_or_default();
        let idx = view_json["events"]
            .as_array()
            .and_then(|events| {
                events
                    .iter()
                    .position(|ev| ev["title"].as_str() == Some("Apollo Renewal Call"))
            })
            .unwrap_or(0)
            + 1;
        let key = format!("{rev}/{idx}");
        self.calendar_slot.with(|cal| cal.view = Some(captured));
        let (_, cal_id, target) = self
            .calendar_slot
            .event_for_key(&key)
            .context("Capture calendar has no events")?;
        let req = meeting_briefs::BriefRequest::from_event(
            "you@example.com".into(),
            if cal_id.is_empty() {
                "Calendars".into()
            } else {
                cal_id
            },
            &target,
            true,
        );
        self.meeting_brief.request_brief_with(
            root.to_owned(),
            req,
            self.writer_handle.clone(),
            Some(Arc::clone(&self.wake)),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self
            .meeting_brief
            .snapshot(chrono::Local::now().fixed_offset())["loading"]
            == true
        {
            anyhow::ensure!(
                std::time::Instant::now() < deadline,
                "Timed out building capture meeting brief"
            );
            let _ = self.meeting_brief.poll_brief();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }
}

fn id_data(id: MessageId) -> Data {
    Data::Integer(id.0 as i64)
}

fn save_accounts(root: &Path) -> Result<()> {
    for (provider, email) in [
        (moonmail_network::Provider::Google, "you@gmail.com"),
        (moonmail_network::Provider::Fastmail, "work@example.org"),
        (moonmail_network::Provider::Microsoft, "studio@outlook.com"),
    ] {
        Account::preset(provider, email)?.save(root)?;
    }
    Ok(())
}

/// An account that takes mail for every address of its domain.
fn save_patterned_account(root: &Path) -> Result<()> {
    let mut account = Account::fastmail("alex@example.org")?;
    account.name = "Alex Example".into();
    account.label = "FM".into();
    account.address_pattern = r"*@example\.org".into();
    account.save(root)?;
    Ok(())
}

/// Copy the reader's pages beside the archive, where they outlive the provider.
fn keep_reader_files(root: &Path, snapshot: &mut serde_json::Value) -> Result<()> {
    for key in ["html_url", "plain_url"] {
        let Some(source) = snapshot[key].as_str().filter(|url| !url.is_empty()) else {
            continue;
        };
        let mut url = url::Url::parse(source)?;
        url.set_query(None);
        let path = url
            .to_file_path()
            .map_err(|_| anyhow::anyhow!("Invalid reader URL"))?;
        let destination = root.join(format!("capture-{key}.html"));
        std::fs::copy(path, &destination)?;
        snapshot[key] = json!(
            url::Url::from_file_path(destination)
                .map_err(|_| anyhow::anyhow!("Invalid capture path"))?
                .to_string()
        );
    }
    Ok(())
}
