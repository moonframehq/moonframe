use {
    super::{Client, GraphError},
    crate::{
        BlockedError, BlockedReason, SentCopy, Service, Submission, SubmissionFailure, SubmitError,
        WriteAccess,
    },
    base64::Engine,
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
    /// base64-encoded MIME). Exchange Online automatically saves a copy in Sent Items
    /// (`SentCopy::Server`).
    fn submit(
        &mut self,
        access: &WriteAccess,
        _sender: &str,
        _recipients: &[String],
        raw: &[u8],
    ) -> Result<(), Self::Error> {
        if self.write.is_none() {
            return Err(GraphSubmissionError::Rejected(GraphError::ReadOnly));
        }
        if raw.len() > MAX_SEND_MAIL_MIME_BYTES {
            return Err(GraphSubmissionError::Rejected(GraphError::Rejected(
                "MIME message exceeds Microsoft Graph /me/sendMail 3 MiB raw limit".into(),
            )));
        }
        let url = self
            .endpoint(&["me", "sendMail"])
            .map_err(GraphSubmissionError::Rejected)?;
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(raw)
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
