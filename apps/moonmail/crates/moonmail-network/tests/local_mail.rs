//! Real adapters against the native fixture or the same daemon running in Docker.
use {
    moonmail_core::{BlobStore, MailRepository, MailboxRole, MimeAttachments, MimeParser},
    moonmail_mime::{MailparseParser, StalwartParser},
    moonmail_network::{
        Account, IncomingMail, LoginSecret, Provider, RemoteChanges, ReplyMode, RustImap,
        SmtpSubmission, Submission, SubmissionFailure, SubmitError, TlsMode, WriteAccess,
        compose_reply, prepare_message_with_attachments, synchronize_cancellable,
    },
    moonmail_store::{Archive, Draft, DraftAttachment, FileBlobs, SentCopyState},
    moonmail_test_maild::{ACCOUNTS, Config, Endpoints, PASSWORD, Server},
    std::{path::PathBuf, sync::Arc},
};

#[path = "support/stalwart_mail.rs"]
mod stalwart_mail;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Permission to change the test server, from a writable synthetic account.
#[allow(unused_qualifications)]
fn write() -> moonmail_network::Result<moonmail_network::WriteAccess> {
    moonmail_network::Account::fastmail("writer@example.org")?.write_access()
}

struct Fixture {
    _server: Option<Server>,
    endpoints: Endpoints,
    stalwart_credentials: Option<[LoginSecret; 2]>,
    imap: native_tls::TlsConnector,
    smtp: tokio_rustls::TlsConnector,
}

impl Fixture {
    fn new(external: bool, server_sent: bool) -> Result<Self> {
        let (server, endpoints, ca) =
            if external && let Some(path) = std::env::var_os("MOONMAIL_TEST_MAILD_STATE") {
                let path = PathBuf::from(path);
                (
                    None,
                    serde_json::from_slice(&std::fs::read(path.join("ready.json"))?)?,
                    std::fs::read(path.join("ca.der"))?,
                )
            } else {
                let server = Server::start(Config {
                    server_sent,
                    ..Default::default()
                })?;
                let endpoints = server.endpoints.clone();
                let ca = server.ca_der.clone();
                (Some(server), endpoints, ca)
            };
        Self::trusted(server, endpoints, ca, None)
    }

    /// A local daemon whose `SEARCH HEADER` finds nothing, like Stalwart 0.15.5.
    fn header_search_misses(server_sent: bool) -> Result<Self> {
        let server = Server::start(Config {
            server_sent,
            header_search_misses: true,
            ..Default::default()
        })?;
        let endpoints = server.endpoints.clone();
        let ca = server.ca_der.clone();
        Self::trusted(Some(server), endpoints, ca, None)
    }

    fn stalwart(bearer: bool) -> Result<Self> {
        let path = PathBuf::from(
            std::env::var_os("MOONMAIL_STALWART_STATE")
                .ok_or("Run just test-stalwart-imap-smtp")?,
        );
        let credentials = |user| -> Result<LoginSecret> {
            let kind = if bearer { "TOKEN" } else { "PASSWORD" };
            Ok(LoginSecret {
                value: std::env::var(format!("MOONMAIL_STALWART_{user}_{kind}"))?.into(),
                bearer,
            })
        };
        Self::trusted(
            None,
            serde_json::from_slice(&std::fs::read(path.join("ready.json"))?)?,
            std::fs::read(path.join("ca.der"))?,
            Some([credentials("ALICE")?, credentials("BOB")?]),
        )
    }

    fn trusted(
        server: Option<Server>,
        endpoints: Endpoints,
        ca: Vec<u8>,
        stalwart_credentials: Option<[LoginSecret; 2]>,
    ) -> Result<Self> {
        let imap = native_tls::TlsConnector::builder()
            .disable_built_in_roots(true)
            .add_root_certificate(native_tls::Certificate::from_der(&ca)?)
            .build()?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(rustls::pki_types::CertificateDer::from(ca))?;
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Ok(Self {
            _server: server,
            endpoints,
            stalwart_credentials,
            imap,
            smtp: Arc::new(config).into(),
        })
    }

    fn peer(&self, index: usize, mode: TlsMode) -> Result<Peer> {
        let (address, secret) = match &self.stalwart_credentials {
            Some(credentials) => (
                ["alice@moonmail.example.org", "bob@moonmail.example.org"][index],
                credentials[index].clone(),
            ),
            None => (ACCOUNTS[index], secret()),
        };
        let mut account = Account::preset(Provider::Other, address)?;
        account.imap_host = "localhost".into();
        account.smtp_host = "localhost".into();
        account.imap_tls = mode;
        account.smtp_tls = mode;
        (account.imap_port, account.smtp_port) = if mode == TlsMode::Implicit {
            (self.endpoints.imap_tls, self.endpoints.smtp_tls)
        } else {
            (self.endpoints.imap_starttls, self.endpoints.smtp_starttls)
        };
        Ok(Peer {
            account,
            secret,
            root: tempfile::tempdir()?,
        })
    }

    fn incoming(&self, peer: &Peer) -> Result<RustImap> {
        Ok(RustImap::connect_with_tls(
            &peer.account,
            &peer.secret,
            &self.imap,
        )?)
    }

    fn session(
        &self,
        peer: &Peer,
    ) -> Result<imap::Session<native_tls::TlsStream<std::net::TcpStream>>> {
        let socket = std::net::TcpStream::connect(("127.0.0.1", peer.account.imap_port))?;
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut client = imap::Client::new(self.imap.connect("localhost", socket)?);
        client.read_greeting()?;
        Ok(client
            .login(&peer.account.email, PASSWORD)
            .map_err(|(e, _)| e)?)
    }

    fn sync(&self, peer: &Peer) -> Result {
        synchronize_cancellable(
            &mut self.incoming(peer)?,
            &peer.account,
            &mut Archive::open(peer.root.path())?,
            &FileBlobs::new(peer.root.path()),
            |_| {},
            || false,
        )?;
        Ok(())
    }
}

fn secret() -> LoginSecret {
    LoginSecret {
        bearer: false,
        value: PASSWORD.into(),
    }
}
struct Peer {
    account: Account,
    secret: LoginSecret,
    root: tempfile::TempDir,
}
struct TrustedSubmission<'a> {
    smtp: SmtpSubmission,
    fixture: &'a Fixture,
}
impl Submission for TrustedSubmission<'_> {
    type Error = SubmitError;
    fn submit(
        &mut self,
        _access: &WriteAccess,
        sender: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> std::result::Result<(), SubmitError> {
        self.smtp
            .submit_with_tls(_access, self.fixture.smtp.clone(), sender, recipients, raw)
    }
    fn failure(error: &SubmitError) -> SubmissionFailure {
        SmtpSubmission::failure(error)
    }
}

impl Peer {
    fn send(&self, fixture: &Fixture, draft: &Draft, server_sent: bool) -> Result<(i64, Vec<u8>)> {
        let (raw, recipients) = prepare_message_with_attachments(
            &self.account,
            draft,
            &FileBlobs::attachments(self.root.path()),
        )?;
        let parsed = StalwartParser::default().parse(&raw)?;
        let mut archive = Archive::open(self.root.path())?;
        let blobs = FileBlobs::new(self.root.path());
        let hash = blobs.put(&raw)?;
        let id = archive.queue_with_message_id(
            draft,
            &self.account.email,
            &hash,
            &recipients,
            parsed.message_id.as_deref(),
        )?;
        let mut account = self.account.clone();
        account.sent_copy = if server_sent {
            moonmail_network::SentCopy::Server
        } else {
            moonmail_network::SentCopy::Append
        };
        moonmail_network::send_smtp_with(
            &archive,
            &account,
            id,
            &blobs,
            &mut TrustedSubmission {
                smtp: SmtpSubmission {
                    account: account.clone(),
                    secret: self.secret.clone(),
                },
                fixture,
            },
            || RustImap::connect_with_tls(&account, &self.secret, &fixture.imap),
        )?;
        Ok((id, raw))
    }

    fn observe(&self, raw: &[u8], role: MailboxRole) -> Result<moonmail_core::MessageId> {
        self.find_observed(raw, role, false)?
            .ok_or_else(|| "Missing remote copy".into())
    }

    fn find_observed(
        &self,
        raw: &[u8],
        role: MailboxRole,
        smtp_trace: bool,
    ) -> Result<Option<moonmail_core::MessageId>> {
        let archive = Archive::open(self.root.path())?;
        let folder = archive.role_mailbox(&self.account.email, role)?;
        let rfc_id = StalwartParser::default()
            .parse(raw)?
            .message_id
            .ok_or("missing Message-ID")?;
        let db = rusqlite::Connection::open_with_flags(
            self.root.path().join("archive.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut query = db.prepare("SELECT m.id FROM messages m JOIN occurrences o ON o.message_id=m.id WHERE m.account=?1 AND m.rfc_id=?2 AND o.mailbox_id=?3 AND o.uid IS NOT NULL")?;
        let ids = query
            .query_map(rusqlite::params![self.account.email, rfc_id, folder], |r| {
                r.get::<_, i64>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if ids.is_empty() {
            return Ok(None);
        }
        assert_eq!(ids.len(), 1, "expected exactly one observed remote copy");
        let id = moonmail_core::MessageId(u64::try_from(ids[0])?);
        let actual = FileBlobs::new(self.root.path()).get(&archive.message_blob(id)?)?;
        // SMTP relays prepend transport headers. The frozen MIME must still be
        // byte-identical, including its headers, attachments, and dot-stuffed body.
        let actual = if smtp_trace && role == MailboxRole::Inbox {
            let start = actual
                .windows(raw.len())
                .position(|w| w == raw)
                .ok_or("Delivered MIME differs from frozen message")?;
            assert!(
                !actual[..start].windows(4).any(|w| w == b"\r\n\r\n"),
                "Transport headers ended before frozen MIME"
            );
            &actual[start..]
        } else {
            actual.as_slice()
        };
        // mail-send terminates DATA with an additional CRLF before the dot.
        assert!(
            actual == raw || actual == [raw, b"\r\n"].concat(),
            "received MIME bytes changed beyond SMTP framing"
        );
        Ok(Some(id))
    }
}

fn await_copy(
    fixture: &Fixture,
    peer: &Peer,
    raw: &[u8],
    role: MailboxRole,
) -> Result<moonmail_core::MessageId> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        fixture.sync(peer)?;
        if let Some(id) = peer.find_observed(raw, role, fixture.stalwart_credentials.is_some())? {
            return Ok(id);
        }
        if std::time::Instant::now() >= until {
            return Err("IMAP delivery deadline expired".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn round_trip(fixture: &Fixture, mode: TlsMode, server_sent: bool) -> Result {
    let a = fixture.peer(0, mode)?;
    let b = fixture.peer(1, mode)?;
    for peer in [&a, &b] {
        SmtpSubmission {
            account: peer.account.clone(),
            secret: peer.secret.clone(),
        }
        .check_connection_with_tls(fixture.smtp.clone())?;
        fixture.sync(peer)?;
    }
    let bytes = b"synthetic attachment\n\0\xff";
    let draft = Draft {
        id: uuid::Uuid::new_v4().to_string(),
        account: a.account.email.clone(),
        recipients: b.account.email.clone(),
        subject: format!("Local round trip {}", uuid::Uuid::new_v4()),
        body: "Unicode café 🌙\n.dot-stuffed line\n".into(),
        attachments: vec![DraftAttachment {
            calendar_reply: false,
            id: "fixture".into(),
            name: "fixture.bin".into(),
            blob: FileBlobs::attachments(a.root.path()).put(bytes)?,
            bytes: bytes.len() as u64,
        }],
        ..Default::default()
    };
    let watcher = if fixture.stalwart_credentials.is_some() {
        Some(stalwart_mail::watch(fixture, &b)?)
    } else {
        None
    };
    let (a_outbox, raw) = a.send(fixture, &draft, server_sent)?;
    let received = if let Some((worker, checkpoint)) = watcher {
        stalwart_mail::pushed(worker, checkpoint, &b, &raw)?
    } else {
        await_copy(fixture, &b, &raw, MailboxRole::Inbox)?
    };
    let attachments = MailparseParser.attachments(&raw)?;
    assert_eq!(attachments.len(), 1);
    assert_eq!(MailparseParser.attachment(&raw, &attachments[0].id)?, bytes);
    let archive = Archive::open(b.root.path())?;
    let mut reply = compose_reply(
        &archive.detail(received)?,
        archive.reply_headers(
            received,
            &StalwartParser::default(),
            &FileBlobs::new(b.root.path()),
        )?,
        &b.account.email,
        ReplyMode::Sender,
    )?;
    reply.id = uuid::Uuid::new_v4().to_string();
    reply.body = format!("Reply from Bob\n{}", reply.body);
    let (b_outbox, response) = b.send(fixture, &reply, server_sent)?;
    let parsed = StalwartParser::default().parse(&response)?;
    let original = StalwartParser::default()
        .parse(&raw)?
        .message_id
        .ok_or("missing Message-ID")?;
    assert_eq!(parsed.in_reply_to.as_deref(), Some(original.as_str()));
    assert!(parsed.references.contains(&original));
    // Reconnect and reopen archives, including a second scan after Sent APPEND.
    for _ in 0..2 {
        fixture.sync(&a)?;
        fixture.sync(&b)?;
    }
    await_copy(fixture, &a, &response, MailboxRole::Inbox)?;
    await_copy(fixture, &b, &raw, MailboxRole::Inbox)?;
    a.observe(&raw, MailboxRole::Sent)?;
    b.observe(&response, MailboxRole::Sent)?;
    for (peer, id) in [(&a, a_outbox), (&b, b_outbox)] {
        let item = Archive::open(peer.root.path())?.outbox_item(id)?;
        assert_eq!(item.state.as_str(), "sent");
        assert_eq!(item.sent_status.as_str(), "visible");
        assert_eq!(
            item.sent_copy_state.as_str(),
            if server_sent { "server" } else { "verified" }
        );
    }
    if fixture.stalwart_credentials.is_some() {
        stalwart_mail::verify_edits(fixture, &a, &b, received)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires an independent loopback Stalwart, run just test-stalwart-imap-smtp"]
fn stalwart_imap_smtp() -> Result {
    for bearer in [false, true] {
        let fixture = Fixture::stalwart(bearer)?;
        for mode in [TlsMode::Implicit, TlsMode::Starttls] {
            round_trip(&fixture, mode, false)?;
            println!(
                "Verified bidirectional delivery, IDLE and mailbox edits over {mode:?} with {}",
                if bearer { "OAuth" } else { "passwords" }
            );
        }
    }
    Ok(())
}

#[test]
fn local_round_trip() -> Result {
    let fixture = Fixture::new(true, false)?;
    for mode in [TlsMode::Implicit, TlsMode::Starttls] {
        round_trip(&fixture, mode, false)?;
    }
    Ok(())
}

#[test]
fn fastmail_verifies_sent_with_and_without_server_filing() -> Result {
    for server_files in [false, true] {
        let fixture = Fixture::new(false, server_files)?;
        let mut sender = fixture.peer(0, TlsMode::Implicit)?;
        sender.account.provider = Provider::Fastmail;
        let recipient = fixture.peer(1, TlsMode::Implicit)?;
        // Sending must also work before the first mailbox sync.
        let draft = Draft {
            id: "verify".into(),
            account: sender.account.email.clone(),
            recipients: recipient.account.email.clone(),
            subject: "Sent verification".into(),
            body: "One submission".into(),
            ..Default::default()
        };
        let (id, raw) = sender.send(&fixture, &draft, true)?;
        let archive = Archive::open(sender.root.path())?;
        assert_eq!(
            archive.outbox_item(id)?.sent_copy_state.as_str(),
            "verified"
        );
        assert_eq!(
            archive.outbox_item(id)?.sent_copy_detail,
            if server_files {
                "Existing copy verified in IMAP Sent"
            } else {
                "Filed and verified in IMAP Sent"
            }
        );
        assert!(archive.retry_outbox(id).is_err());
        moonmail_network::verify_sent_copy(
            &mut fixture.incoming(&sender)?,
            &write()?,
            &sender.account,
            &archive,
            &FileBlobs::new(sender.root.path()),
            id,
        )?;
        fixture.sync(&recipient)?;
        fixture.sync(&sender)?;
        recipient.observe(&raw, MailboxRole::Inbox)?;
        sender.observe(&raw, MailboxRole::Sent)?;
        assert_eq!(archive.outbox_item(id)?.sent_status.as_str(), "visible");
    }
    Ok(())
}

#[test]
fn sent_copy_is_verified_when_header_search_finds_nothing() -> Result {
    // (provider, the server files its own copy)
    for (provider, server_files) in [
        (Provider::Other, false),
        (Provider::Fastmail, false),
        (Provider::Fastmail, true),
    ] {
        let fixture = Fixture::header_search_misses(server_files)?;
        let mut sender = fixture.peer(0, TlsMode::Implicit)?;
        sender.account.provider = provider;
        let recipient = fixture.peer(1, TlsMode::Implicit)?;
        let draft = Draft {
            id: format!("search-{provider:?}-{server_files}"),
            account: sender.account.email.clone(),
            recipients: recipient.account.email.clone(),
            subject: "Header search misses".into(),
            body: "Found without SEARCH".into(),
            ..Default::default()
        };
        let mut session = fixture.session(&sender)?;
        session.select("Sent")?;
        // The daemon really hides the header from SEARCH.
        let (id, raw) = sender.send(&fixture, &draft, false)?;
        let mid = StalwartParser::default()
            .parse(&raw)?
            .message_id
            .ok_or("missing Message-ID")?;
        session.select("Sent")?;
        assert!(
            session
                .uid_search(format!("HEADER Message-ID \"<{mid}>\""))?
                .is_empty()
        );
        let archive = Archive::open(sender.root.path())?;
        let item = archive.outbox_item(id)?;
        assert_eq!(item.sent_copy_state.as_str(), "verified");
        assert_eq!(
            item.sent_copy_detail,
            if server_files {
                "Existing copy verified in IMAP Sent"
            } else {
                "Filed and verified in IMAP Sent"
            }
        );
        // A copy filed by the server is found, never appended a second time.
        assert_eq!(session.examine("Sent")?.exists, 1);
        assert_eq!(archive.outbox_pending_count()?, 0);
    }
    Ok(())
}

#[test]
fn check_sent_copy_finds_an_earlier_filing_without_header_search() -> Result {
    let fixture = Fixture::header_search_misses(false)?;
    let sender = fixture.peer(0, TlsMode::Implicit)?;
    let recipient = fixture.peer(1, TlsMode::Implicit)?;
    for state in [
        SentCopyState::Saved,
        SentCopyState::Confirm,
        SentCopyState::Unknown,
    ] {
        let draft = Draft {
            id: format!("earlier-{state}"),
            account: sender.account.email.clone(),
            recipients: recipient.account.email.clone(),
            subject: "Filed earlier".into(),
            body: "Already in Sent".into(),
            ..Default::default()
        };
        let (id, raw) = sender.send(&fixture, &draft, true)?;
        let archive = Archive::open(sender.root.path())?;
        // Reproduce an earlier filing whose read-back never happened: the
        // APPENDUID is gone after a restart, so only the header scan remains.
        archive.request_sent_verification(id)?;
        assert!(archive.claim_sent_copy(id, "Sent")?);
        fixture
            .incoming(&sender)?
            .append_sent(&write()?, "Sent", &raw)?;
        archive.sent_copy_result(id, state, "Filed by an earlier version")?;
        let before = fixture.session(&sender)?.examine("Sent")?.exists;
        assert_eq!(archive.outbox_pending_count()?, 1);
        moonmail_network::verify_sent_copy(
            &mut fixture.incoming(&sender)?,
            &write()?,
            &sender.account,
            &archive,
            &FileBlobs::new(sender.root.path()),
            id,
        )?;
        let item = archive.outbox_item(id)?;
        assert_eq!(item.sent_copy_state.as_str(), "verified");
        assert_eq!(item.sent_copy_detail, "Filed and verified in IMAP Sent");
        assert_eq!(fixture.session(&sender)?.examine("Sent")?.exists, before);
        assert_eq!(archive.outbox_pending_count()?, 0);
    }
    Ok(())
}

#[test]
fn desktop_client_commands_are_answered() -> Result {
    let fixture = Fixture::new(false, false)?;
    let sender = fixture.peer(0, TlsMode::Implicit)?;
    let mut session = fixture.session(&sender)?;
    let raw = b"From: \"Alice A\" <alice@moonmail.test>\r\nTo: bob@moonmail.test\r\nSubject: Desktop\r\nMessage-ID: <desktop@moonmail.test>\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nPlain\r\n--b\r\nContent-Type: text/html\r\n\r\n<p>Rich</p>\r\n--b--\r\n";
    session.append("INBOX", raw).finish()?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    let id = text(session.run_command_and_read_response("ID (\"name\" \"client\")")?);
    assert!(
        id.contains("* ID (\"name\" \"moonmail-test-maild\""),
        "{id}"
    );
    let lsub = text(session.run_command_and_read_response("LSUB \"\" \"*\"")?);
    assert!(lsub.contains("* LSUB (\\Sent) \"/\" \"Sent\""), "{lsub}");
    let delimiter = text(session.run_command_and_read_response("LIST \"\" \"\"")?);
    assert!(
        delimiter.contains("* LIST (\\Noselect) \"/\" \"\""),
        "{delimiter}"
    );
    let status = text(
        session
            .run_command_and_read_response("STATUS INBOX (MESSAGES UIDNEXT UNSEEN UIDVALIDITY)")?,
    );
    assert!(
        status.contains("MESSAGES 1 UIDNEXT 2 UNSEEN 1 UIDVALIDITY "),
        "{status}"
    );
    session.examine("INBOX")?;
    // Sequence-number FETCH with ENVELOPE, BODYSTRUCTURE and part sections.
    let fetched = session.fetch(
        "1",
        "(ENVELOPE BODYSTRUCTURE BODY.PEEK[2] BODY.PEEK[HEADER.FIELDS (SUBJECT)])",
    )?;
    let message = fetched.iter().next().ok_or("missing message")?;
    let envelope = message.envelope().ok_or("missing ENVELOPE")?;
    assert_eq!(envelope.subject.as_deref(), Some(b"Desktop".as_slice()));
    assert_eq!(
        envelope.message_id.as_deref(),
        Some(b"<desktop@moonmail.test>".as_slice())
    );
    let from = envelope
        .from
        .as_deref()
        .and_then(<[_]>::first)
        .ok_or("missing From")?;
    assert_eq!(from.name.as_deref(), Some(b"Alice A".as_slice()));
    assert_eq!(from.host.as_deref(), Some(b"moonmail.test".as_slice()));
    assert!(matches!(
        message.bodystructure(),
        Some(imap_proto::BodyStructure::Multipart { .. })
    ));
    assert_eq!(
        message.header(),
        Some(b"Subject: Desktop\r\n\r\n".as_slice())
    );
    let part = imap_proto::SectionPath::Part(vec![2], None);
    assert_eq!(message.section(&part), Some(b"<p>Rich</p>".as_slice()));
    assert_eq!(
        session.search("UNSEEN")?.into_iter().collect::<Vec<_>>(),
        [1]
    );
    // EXAMINE is read-only: a non-PEEK fetch does not set \Seen.
    session.fetch("1", "BODY[TEXT]")?;
    assert_eq!(session.search("UNSEEN")?.len(), 1);
    session.select("INBOX")?;
    session.store("1", "+FLAGS (\\Flagged)")?;
    assert_eq!(session.search("FLAGGED")?.len(), 1);
    session.run_command_and_read_response("UNSELECT")?;
    Ok(())
}

#[test]
fn rejected_recipient_allows_draft_recovery_before_any_delivery() -> Result {
    let fixture = Fixture::new(false, false)?;
    let sender = fixture.peer(0, TlsMode::Implicit)?;
    let recipient = fixture.peer(1, TlsMode::Implicit)?;
    let draft = Draft {
        id: "rejected".into(),
        account: sender.account.email.clone(),
        recipients: format!("{}, absent@example.invalid", recipient.account.email),
        subject: "Correct the address".into(),
        body: "Editable original".into(),
        ..Default::default()
    };
    assert!(sender.send(&fixture, &draft, true).is_err());
    let mut archive = Archive::open(sender.root.path())?;
    let item = archive.outbox()?.pop().ok_or("missing rejected entry")?;
    assert_eq!(item.state.as_str(), "failed");
    assert!(item.detail.contains("550"));
    let recovered = archive.restore_outbox_draft(item.id, "corrected")?;
    assert_eq!(recovered.body, draft.body);
    let mut session = fixture.session(&recipient)?;
    assert_eq!(session.examine("INBOX")?.exists, 0);
    Ok(())
}

#[test]
fn legacy_accepted_copy_can_be_repaired_once_after_reopening() -> Result {
    let fixture = Fixture::new(false, false)?;
    let sender = fixture.peer(0, TlsMode::Implicit)?;
    let recipient = fixture.peer(1, TlsMode::Implicit)?;
    let draft = Draft {
        id: "legacy".into(),
        account: sender.account.email.clone(),
        recipients: recipient.account.email.clone(),
        subject: "Older accepted message".into(),
        body: "Frozen before the repair".into(),
        ..Default::default()
    };
    let (id, raw) = sender.send(&fixture, &draft, true)?;
    let archive = Archive::open(sender.root.path())?;
    assert_eq!(archive.outbox_item(id)?.sent_copy_state.as_str(), "server");
    let mut session = fixture.session(&sender)?;
    assert_eq!(session.examine("Sent")?.exists, 0);
    assert_eq!(archive.outbox_pending_count()?, 1);
    archive.request_sent_verification(id)?;
    drop(archive);
    for _ in 0..2 {
        let archive = Archive::open(sender.root.path())?;
        moonmail_network::verify_sent_copy(
            &mut fixture.incoming(&sender)?,
            &write()?,
            &sender.account,
            &archive,
            &FileBlobs::new(sender.root.path()),
            id,
        )?;
        assert_eq!(
            archive.outbox_item(id)?.sent_copy_state.as_str(),
            "verified"
        );
        assert!(archive.retry_outbox(id).is_err());
        assert_eq!(archive.outbox_pending_count()?, 0);
    }
    assert_eq!(session.examine("Sent")?.exists, 1);
    fixture.sync(&recipient)?;
    recipient.observe(&raw, MailboxRole::Inbox)?;
    Ok(())
}

#[test]
fn interrupted_filing_only_observes_remote_state() -> Result {
    let fixture = Fixture::new(false, false)?;
    let sender = fixture.peer(0, TlsMode::Implicit)?;
    let recipient = fixture.peer(1, TlsMode::Implicit)?;
    for server_committed in [false, true] {
        let draft = Draft {
            id: format!("interrupted-{server_committed}"),
            account: sender.account.email.clone(),
            recipients: recipient.account.email.clone(),
            subject: "Interrupted filing".into(),
            body: "Keep the original".into(),
            ..Default::default()
        };
        let (id, raw) = sender.send(&fixture, &draft, true)?;
        let archive = Archive::open(sender.root.path())?;
        archive.request_sent_verification(id)?;
        assert!(archive.claim_sent_copy(id, "Sent")?);
        if server_committed {
            fixture
                .incoming(&sender)?
                .append_sent(&write()?, "Sent", &raw)?;
        }
        drop(archive);
        let archive = Archive::open(sender.root.path())?;
        archive.recover_interrupted_sent_copies()?;
        archive.request_sent_verification(id)?;
        let check = moonmail_network::verify_sent_copy(
            &mut fixture.incoming(&sender)?,
            &write()?,
            &sender.account,
            &archive,
            &FileBlobs::new(sender.root.path()),
            id,
        );
        assert_eq!(check.is_ok(), server_committed);
        assert_eq!(
            archive.outbox_item(id)?.sent_copy_state.as_str(),
            if server_committed {
                "verified"
            } else {
                "unknown"
            }
        );
        assert!(archive.retry_outbox(id).is_err());
        assert_eq!(
            fixture.session(&sender)?.examine("Sent")?.exists,
            u32::from(server_committed)
        );
    }
    Ok(())
}

#[test]
fn server_managed_sent_round_trip() -> Result {
    round_trip(&Fixture::new(false, true)?, TlsMode::Implicit, true)
}

#[test]
fn trust_authentication_isolation_and_uid_operations() -> Result {
    let fixture = Fixture::new(false, false)?;
    let a = fixture.peer(0, TlsMode::Implicit)?;
    let b = fixture.peer(1, TlsMode::Starttls)?;
    assert!(
        RustImap::connect(&a.account, &secret()).is_err(),
        "untrusted fixture CA accepted"
    );
    let unrelated = Fixture::new(false, false)?;
    assert!(RustImap::connect_with_tls(&a.account, &secret(), &unrelated.imap).is_err());
    let mut bad = secret();
    bad.value = "wrong".into();
    assert!(RustImap::connect_with_tls(&a.account, &bad, &fixture.imap).is_err());
    let smtp = SmtpSubmission {
        account: a.account.clone(),
        secret: secret(),
    };
    assert!(
        smtp.check_connection_with_tls(unrelated.smtp.clone())
            .is_err()
    );
    assert!(
        SmtpSubmission {
            account: a.account.clone(),
            secret: bad
        }
        .check_connection_with_tls(fixture.smtp.clone())
        .is_err()
    );
    assert!(
        smtp.submit_with_tls(
            &write()?,
            fixture.smtp.clone(),
            ACCOUNTS[0],
            &["outside@example.org".into()],
            b"Subject: no relay\r\n\r\nno"
        )
        .is_err()
    );
    let mut alice = fixture.incoming(&a)?;
    let mut bob = fixture.incoming(&b)?;
    assert!(alice.append_sent(&write()?, "Sent", b"Subject: literal\r\n\r\nsynthetic")?);
    let snapshot = alice.snapshot("Sent")?;
    assert_eq!(snapshot.messages.len(), 1);
    let uid = snapshot.messages[0].uid;
    let epoch = snapshot.epoch;
    assert!(bob.snapshot("Sent")?.messages.is_empty());
    alice.flag(&write()?, uid, "flagged", true)?;
    drop(alice);
    let mut alice = fixture.incoming(&a)?;
    let snapshot = alice.snapshot("Sent")?;
    assert_eq!(snapshot.epoch, epoch);
    assert_eq!(snapshot.messages[0].uid, uid);
    assert!(snapshot.messages[0].starred);
    alice.move_message(&write()?, uid, "Archive")?;
    assert!(alice.snapshot("Sent")?.messages.is_empty());
    let moved = alice.snapshot("Archive")?;
    assert_eq!(moved.messages.len(), 1);
    alice.remove_copied_source(&write()?, moved.messages[0].uid)?;
    assert!(alice.snapshot("Archive")?.messages.is_empty());
    assert!(alice.append_sent(&write()?, "Archive", b"Subject: next\r\n\r\nnext")?);
    assert!(alice.snapshot("Archive")?.messages[0].uid > moved.messages[0].uid);
    Ok(())
}

#[test]
fn plaintext_auth_is_rejected_and_examine_cannot_mutate_flags() -> Result {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpStream,
        time::Duration,
    };
    let fixture = Fixture::new(false, false)?;
    let a = fixture.peer(0, TlsMode::Implicit)?;
    let socket = TcpStream::connect(("127.0.0.1", fixture.endpoints.imap_starttls))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut client = imap::Client::new(socket);
    client.read_greeting()?;
    assert!(client.login(ACCOUNTS[0], PASSWORD).is_err());

    let socket = TcpStream::connect(("127.0.0.1", fixture.endpoints.smtp_starttls))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut smtp = BufReader::new(socket);
    let mut line = String::new();
    smtp.read_line(&mut line)?;
    assert!(line.starts_with("220 "));
    smtp.get_mut()
        .write_all(b"AUTH PLAIN AGFsaWNlAHBhc3N3b3Jk\r\n")?;
    line.clear();
    smtp.read_line(&mut line)?;
    assert!(line.starts_with("503 "));
    smtp.get_mut()
        .write_all(b"MAIL FROM:<alice@moonmail.test>\r\n")?;
    line.clear();
    smtp.read_line(&mut line)?;
    assert!(line.starts_with("503 "));

    let socket = TcpStream::connect(("127.0.0.1", a.account.imap_port))?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut client = imap::Client::new(fixture.imap.connect("localhost", socket)?);
    client.read_greeting()?;
    let mut session = client.login(ACCOUNTS[0], PASSWORD).map_err(|(e, _)| e)?;
    session
        .append("INBOX", b"Subject: read-only\r\n\r\nbody")
        .finish()?;
    session.examine("INBOX")?;
    assert!(session.uid_store("1", "+FLAGS (\\Seen)").is_err());
    session.select("INBOX")?;
    // An unsupported item refuses the whole FETCH before BODY[] sets \Seen.
    assert!(session.uid_fetch("1", "(BODY[] BINARY[1])").is_err());
    let messages = session.uid_fetch("1", "(UID FLAGS)")?;
    assert_eq!(messages.len(), 1);
    assert!(
        !messages
            .iter()
            .next()
            .ok_or("missing fetched message")?
            .flags()
            .contains(&imap::types::Flag::Seen)
    );
    assert!(
        session.uid_fetch("999", "BINARY[1]").is_err(),
        "unsupported FETCH must not silently pass on empty results"
    );
    session.logout()?;
    Ok(())
}

#[path = "support/mail_sync.rs"]
mod mail_sync;
