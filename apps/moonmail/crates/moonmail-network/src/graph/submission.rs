use {
    super::{Client, GraphError},
    crate::{
        BlockedError, BlockedReason, SentCopy, Service, Submission, SubmissionFailure, SubmitError,
        WriteAccess, recipients::address_key, validate_address,
    },
    base64::Engine,
    mail_builder::headers::{Header, address::Address},
    mailparse::MailAddr,
    std::{borrow::Cow, collections::HashSet},
};

/// Maximum raw MIME payload accepted by Microsoft Graph `POST /me/sendMail`
/// with `Content-Type: text/plain` (4 MiB base64 ≈ 3 MiB raw).
const MAX_SEND_MAIL_MIME_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum GraphSubmissionError {
    #[error("Microsoft Graph submission blocked")]
    Blocked(#[from] BlockedError),
    #[error("Microsoft Graph rejected the message before delivery")]
    Rejected(#[source] GraphError),
    #[error("Microsoft Graph delivery outcome is uncertain; check Sent Items before retrying")]
    Unknown(#[source] GraphError),
}

fn collect_mail_addrs(list: &[MailAddr], out: &mut Vec<String>) {
    for item in list {
        match item {
            MailAddr::Single(single) => out.push(single.addr.clone()),
            MailAddr::Group(group) => {
                for single in &group.addrs {
                    out.push(single.addr.clone());
                }
            },
        }
    }
}

/// Bind the frozen submission envelope (`sender`, `recipients`) to the MIME
/// payload sent to Microsoft Graph `/me/sendMail`.
///
/// Graph `/me/sendMail` (`Content-Type: text/plain`) derives delivery targets
/// from the MIME `To`, `Cc`, and `Bcc` headers (stripping `Bcc` before
/// external delivery) and has no separate `RCPT TO` envelope. Therefore:
/// - Redirects (`Resent-*` headers) and any message whose `To`/`Cc` headers
///   contain addresses outside the frozen `recipients` envelope are rejected
///   before hitting the network so mail can never be misdelivered.
/// - Envelope recipients absent from `To`/`Cc` (i.e. `Bcc` recipients, which
///   Moonmail keeps out of the stored MIME) are prepended in a wire-only `Bcc`
///   header on the submission request.
fn prepare_graph_mime<'a>(
    sender: &str,
    recipients: &[String],
    raw: &'a [u8],
) -> Result<Cow<'a, [u8]>, GraphSubmissionError> {
    let reject = |msg: &str| GraphSubmissionError::Rejected(GraphError::Rejected(msg.into()));
    validate_address(sender).map_err(|_| reject("invalid envelope sender address"))?;
    if recipients.is_empty() {
        return Err(reject("missing envelope recipients"));
    }
    let mut envelope = HashSet::with_capacity(recipients.len());
    for addr in recipients {
        if addr.chars().any(char::is_control) || validate_address(addr).is_err() {
            return Err(reject("invalid envelope recipient address"));
        }
        envelope.insert(address_key(addr));
    }
    let (headers, _) =
        mailparse::parse_headers(raw).map_err(|_| reject("invalid RFC 5322 MIME headers"))?;
    let mut header_keys = HashSet::new();
    for header in &headers {
        let name = header.get_key_ref();
        if name.eq_ignore_ascii_case("Resent-From")
            || name.eq_ignore_ascii_case("Resent-To")
            || name.eq_ignore_ascii_case("Resent-Cc")
            || name.eq_ignore_ascii_case("Resent-Bcc")
            || name.eq_ignore_ascii_case("Resent-Date")
        {
            return Err(reject(
                "Microsoft Graph /me/sendMail does not support envelope-only redirects",
            ));
        }
        if name.eq_ignore_ascii_case("To")
            || name.eq_ignore_ascii_case("Cc")
            || name.eq_ignore_ascii_case("Bcc")
        {
            let value = header.get_value();
            if value.trim().is_empty() {
                continue;
            }
            let parsed = mailparse::addrparse(&value)
                .map_err(|_| reject("unparseable recipient header in MIME message"))?;
            let mut addrs = Vec::new();
            collect_mail_addrs(&parsed, &mut addrs);
            for addr in addrs {
                let key = address_key(&addr);
                if !envelope.contains(&key) {
                    return Err(reject(
                        "MIME recipient headers do not match the frozen delivery envelope",
                    ));
                }
                header_keys.insert(key);
            }
        }
    }
    let mut bcc_seen = HashSet::new();
    let mut bcc = Vec::new();
    for addr in recipients {
        let key = address_key(addr);
        if !header_keys.contains(&key) && bcc_seen.insert(key) {
            bcc.push(Address::new_address(None::<&str>, addr.as_str()));
        }
    }
    if bcc.is_empty() {
        return Ok(Cow::Borrowed(raw));
    }
    let mut wire = Vec::with_capacity(raw.len() + bcc.len() * 48 + 16);
    wire.extend_from_slice(b"Bcc: ");
    Address::new_list(bcc).write_header(&mut wire, 5);
    wire.extend_from_slice(raw);
    Ok(Cow::Owned(wire))
}

impl Submission for Client {
    type Error = GraphSubmissionError;

    fn failure(error: &Self::Error) -> SubmissionFailure {
        match error {
            GraphSubmissionError::Unknown(_) => SubmissionFailure::Unknown,
            GraphSubmissionError::Blocked(_) | GraphSubmissionError::Rejected(_) => {
                SubmissionFailure::NotSubmitted
            },
        }
    }

    /// Submit raw RFC 5322 MIME bytes via `POST /me/sendMail` (`Content-Type: text/plain`,
    /// base64-encoded MIME), binding the frozen envelope recipients (`Bcc`
    /// recipients are passed in a wire-only `Bcc` header stripped by Exchange
    /// before delivery; envelope-only redirects are rejected fail-closed).
    /// Exchange Online automatically saves a copy in Sent Items (`SentCopy::Server`).
    fn submit(
        &mut self,
        access: &WriteAccess,
        sender: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> Result<(), Self::Error> {
        if self.write.is_none() {
            return Err(GraphSubmissionError::Rejected(GraphError::ReadOnly));
        }
        let wire = prepare_graph_mime(sender, recipients, raw)?;
        if wire.len() > MAX_SEND_MAIL_MIME_BYTES {
            return Err(GraphSubmissionError::Rejected(GraphError::Rejected(
                "MIME message exceeds Microsoft Graph /me/sendMail 3 MiB raw limit".into(),
            )));
        }
        let url = self
            .endpoint(&["me", "sendMail"])
            .map_err(GraphSubmissionError::Rejected)?;
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(wire.as_ref())
            .into_bytes();
        self.post_raw_once(access, url, "text/plain", encoded, Service::Submit)
            .map_err(|error| match error {
                GraphError::Blocked(block) => GraphSubmissionError::Blocked(block),
                error @ (GraphError::Unauthorized
                | GraphError::Rejected(_)
                | GraphError::Throttled { .. }
                | GraphError::ReadOnly
                | GraphError::NotFound) => GraphSubmissionError::Rejected(error),
                other => GraphSubmissionError::Unknown(other),
            })
    }
}

/// Result of submitting through SMTP with automatic fallback to Graph `/me/sendMail`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackOutcome {
    /// Delivered over primary SMTP; follow the account's configured `sent_copy`.
    Smtp,
    /// Primary SMTP returned `535 5.7.139` (`SmtpAuthOff`, strictly before `DATA`);
    /// delivered over Graph `/me/sendMail` with `SentCopy::Server`.
    GraphFallback(SentCopy),
}

#[derive(Debug, thiserror::Error)]
pub enum FallbackError {
    #[error(transparent)]
    Smtp(#[from] SubmitError),
    #[error(transparent)]
    Graph(#[from] GraphSubmissionError),
    #[error(transparent)]
    Setup(#[from] Box<crate::Error>),
}

impl FallbackError {
    pub fn failure(&self) -> SubmissionFailure {
        match self {
            Self::Smtp(error) => crate::SmtpSubmission::failure(error),
            Self::Graph(error) => Client::failure(error),
            Self::Setup(_) => SubmissionFailure::NotSubmitted,
        }
    }
}

/// Primary SMTP submission with safe automatic fallback to Microsoft Graph
/// `/me/sendMail` ONLY when SMTP fails with `535 5.7.139` (`SmtpAuthOff`),
/// which occurs strictly during `AUTH` before `MAIL FROM`/`DATA` so a message
/// can never double-send.
pub struct FallbackSubmission<P, F> {
    primary: P,
    graph: Option<F>,
    used_fallback: bool,
}

impl<P, F> FallbackSubmission<P, F>
where
    P: Submission<Error = SubmitError>,
    F: FnOnce() -> crate::Result<Client>,
{
    pub fn new(primary: P, graph: F) -> Self {
        Self {
            primary,
            graph: Some(graph),
            used_fallback: false,
        }
    }

    pub fn used_fallback(&self) -> bool {
        self.used_fallback
    }

    pub fn submit_with_outcome(
        &mut self,
        access: &WriteAccess,
        sender: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> Result<FallbackOutcome, FallbackError> {
        match self.primary.submit(access, sender, recipients, raw) {
            Ok(()) => Ok(FallbackOutcome::Smtp),
            Err(SubmitError::Blocked(block)) if block.reason == BlockedReason::SmtpAuthOff => {
                let Some(make_graph) = self.graph.take() else {
                    return Err(FallbackError::Smtp(SubmitError::Blocked(block)));
                };
                let mut client = make_graph().map_err(|e| FallbackError::Setup(Box::new(e)))?;
                client.submit(access, sender, recipients, raw)?;
                self.used_fallback = true;
                Ok(FallbackOutcome::GraphFallback(SentCopy::Server))
            },
            Err(other) => Err(FallbackError::Smtp(other)),
        }
    }
}

impl<P, F> Submission for FallbackSubmission<P, F>
where
    P: Submission<Error = SubmitError>,
    F: FnOnce() -> crate::Result<Client>,
{
    type Error = FallbackError;

    fn failure(error: &Self::Error) -> SubmissionFailure {
        error.failure()
    }

    fn submit(
        &mut self,
        access: &WriteAccess,
        sender: &str,
        recipients: &[String],
        raw: &[u8],
    ) -> Result<(), Self::Error> {
        self.submit_with_outcome(access, sender, recipients, raw)
            .map(|_| ())
    }
}
