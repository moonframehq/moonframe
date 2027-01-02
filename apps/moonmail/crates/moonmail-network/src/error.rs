#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{account} · {source}")]
    AccountSync {
        account: String,
        #[source]
        source: Box<Error>,
    },
    #[error("IMAP authentication rejected; check the account credentials")]
    LoginRejected,
    /// Says nothing about the password: too many connections or downloads, or
    /// a fault of the server's.
    #[error("The mail server takes no sign-in for now; try again later")]
    LoginUnavailable,
    #[error("Sync cancelled; durable completed work is retained")]
    Cancelled,
    #[error("Sync is incomplete: {0} messages exceed the 64 MiB download limit or can't be read")]
    IncompleteSync(usize),
    #[error(transparent)]
    Blocked(#[from] crate::BlockedError),
    #[error(transparent)]
    Graph(#[from] crate::graph::GraphError),
    #[error(transparent)]
    GraphDelivery(
        #[from] crate::DeliveryError<crate::graph::GraphSubmissionError, moonmail_store::BlobError>,
    ),
    #[error(transparent)]
    FallbackDelivery(
        #[from] crate::DeliveryError<crate::graph::FallbackError, moonmail_store::BlobError>,
    ),
    #[error(transparent)]
    Jmap(#[from] crate::jmap::JmapError),
    #[error(transparent)]
    JmapDelivery(
        #[from]
        crate::DeliveryError<crate::jmap_submission::SubmissionError, moonmail_store::BlobError>,
    ),
    #[error(transparent)]
    GmailRest(#[from] crate::gmail_rest::GmailError),
    #[error(transparent)]
    GmailRestDelivery(
        #[from] crate::DeliveryError<crate::gmail_rest::SubmissionError, moonmail_store::BlobError>,
    ),
    #[error("mail connection failed")]
    Imap(#[from] imap::Error),
    #[error("TLS connection failed")]
    Tls(#[from] native_tls::Error),
    #[error("mail file or socket operation failed")]
    Io(#[from] std::io::Error),
    #[error("invalid account data")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    DraftAttachment(#[from] moonmail_mime::AttachmentError),
    #[error(transparent)]
    DraftParse(#[from] moonmail_mime::StalwartError),
    #[error("invalid recipient address")]
    Address(#[from] mailparse::MailParseError),
    #[error(transparent)]
    Store(#[from] moonmail_store::Error),
    #[error(transparent)]
    Blob(#[from] moonmail_store::BlobError),
    #[error(transparent)]
    Delivery(#[from] crate::DeliveryError<crate::SubmitError, moonmail_store::BlobError>),
    #[error(transparent)]
    Ingest(
        #[from]
        moonmail_store::IngestError<moonmail_mime::StalwartError, moonmail_store::BlobError>,
    ),
    #[error(transparent)]
    Auth(#[from] crate::AuthError<crate::KeychainError>),
    #[error(transparent)]
    Submission(#[from] crate::SubmitError),
    #[error("SMTP accepted the message, but saving its Sent copy failed; inspect Outbox and Sync")]
    SentCopyPending(#[source] Box<Error>),
    #[error(transparent)]
    Certificate(#[from] crate::CertificateError),
    #[error("Read-only: Moonmail does not change this account's server")]
    ReadOnly,
    #[error("{0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// What a `NO` to a sign-in means. Servers tell a passing refusal by a
    /// response code (RFC 5530), or, as Gmail does at its limits, in words
    /// alone. Anything else is taken for a refused password.
    pub(crate) fn login_refused(information: &str) -> Self {
        let said = information.to_ascii_lowercase();
        let passing = [
            // keep-sorted start
            "[inuse]",
            "[limit]",
            "[overquota]",
            "[serverbug]",
            "[unavailable]",
            "bandwidth",
            "temporar",
            "too many",
            "try again later",
            // keep-sorted end
        ];
        if passing.iter().any(|words| said.contains(words)) {
            Self::LoginUnavailable
        } else {
            Self::LoginRejected
        }
    }

    /// Extract a typed service block (e.g. Microsoft `AdminConsent` or
    /// `SmtpAuthOff`) from any wrapped error variant.
    pub fn blocked(&self) -> Option<&crate::BlockedError> {
        match self {
            Self::Blocked(block) => Some(block),
            Self::Graph(crate::graph::GraphError::Blocked(block)) => Some(block),
            Self::Auth(crate::AuthError::Blocked(block)) => Some(block),
            Self::Submission(crate::SubmitError::Blocked(block)) => Some(block),
            Self::Delivery(crate::DeliveryError::Submission(crate::SubmitError::Blocked(
                block,
            ))) => Some(block),
            Self::GraphDelivery(crate::DeliveryError::Submission(
                crate::graph::GraphSubmissionError::Blocked(block),
            )) => Some(block),
            Self::FallbackDelivery(crate::DeliveryError::Submission(error)) => match error {
                crate::graph::FallbackError::Smtp(crate::SubmitError::Blocked(block)) => {
                    Some(block)
                },
                crate::graph::FallbackError::Graph(
                    crate::graph::GraphSubmissionError::Blocked(block),
                ) => Some(block),
                crate::graph::FallbackError::Setup(inner) => inner.blocked(),
                _ => None,
            },
            Self::AccountSync { source, .. } => source.blocked(),
            _ => None,
        }
    }

    /// Server-requested retry delay for throttled sync errors, if any.
    pub fn retry_after(&self) -> Option<std::time::Duration> {
        match self {
            Self::Graph(crate::graph::GraphError::Throttled { retry_after }) => *retry_after,
            Self::AccountSync { source, .. } => source.retry_after(),
            _ => None,
        }
    }

    /// Only transport failures are eligible for background sync reconnect.
    /// Authentication, blocked services, TLS validation, local storage and
    /// incomplete sync require explicit intervention. Submission errors never qualify.
    pub fn retryable_sync(&self) -> bool {
        if self.blocked().is_some() {
            return false;
        }
        match self {
            Self::Graph(crate::graph::GraphError::Http(e)) => {
                e.is_timeout()
                    || e.is_connect()
                    || e.status()
                        .is_some_and(|s| s.is_server_error() || s.as_u16() == 429)
            },
            Self::Graph(
                crate::graph::GraphError::Throttled { .. }
                | crate::graph::GraphError::ServerFailure(_),
            ) => true,
            Self::Jmap(crate::jmap::JmapError::Http(e)) => {
                e.is_timeout()
                    || e.status()
                        .is_some_and(|s| s.is_server_error() || s.as_u16() == 429)
            },
            Self::GmailRest(
                crate::gmail_rest::GmailError::RateLimited { .. }
                | crate::gmail_rest::GmailError::ServerFailure,
            ) => true,
            Self::GmailRest(crate::gmail_rest::GmailError::Http(e)) => {
                e.is_timeout()
                    || e.is_connect()
                    || e.status()
                        .is_some_and(|s| s.is_server_error() || s.as_u16() == 429)
            },
            Self::AccountSync { source, .. } => source.retryable_sync(),
            Self::Imap(imap::Error::ConnectionLost | imap::Error::Bye(_) | imap::Error::Io(_)) => {
                true
            },
            Self::Io(error) => matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::NotConnected
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::HostUnreachable
            ),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconnect_classification_excludes_local_and_nontransport_failures() {
        assert!(Error::Imap(imap::Error::ConnectionLost).retryable_sync());
        assert!(Error::Io(std::io::ErrorKind::ConnectionRefused.into()).retryable_sync());
        assert!(!Error::Io(std::io::ErrorKind::PermissionDenied.into()).retryable_sync());
        assert!(!Error::IncompleteSync(1).retryable_sync());
        assert!(!Error::Cancelled.retryable_sync());
        assert!(!Error::Invalid("Reconnect required").retryable_sync());
        assert!(!Error::Store(moonmail_store::Error::Invalid("disk failure")).retryable_sync());
    }

    #[test]
    fn only_a_refused_password_is_a_refused_password() {
        for passing in [
            "[UNAVAILABLE] Temporary authentication failure",
            "[ALERT] Too many simultaneous connections. (Failure)",
            "[OVERQUOTA] Account exceeded command or bandwidth limits.",
            "[ALERT] Account exceeded command or bandwidth limits.",
        ] {
            let error = Error::login_refused(passing);
            assert!(matches!(error, Error::LoginUnavailable), "{passing}");
        }
        for refused in [
            "",
            "authentication failed",
            "[AUTHENTICATIONFAILED] Invalid credentials (Failure)",
            "[ALERT] Application-specific password required",
        ] {
            let error = Error::login_refused(refused);
            assert!(matches!(error, Error::LoginRejected), "{refused}");
        }
    }
}
