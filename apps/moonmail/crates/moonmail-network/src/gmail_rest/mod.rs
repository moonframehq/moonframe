//! Native Gmail REST v1 backend: windowed headers-first sync, on-demand raw
//! RFC 5322 hydration, incremental history delta sync, two-lane quota limiter,
//! single-flight OAuth refresh, and `&WriteAccess`-gated mutations/submission.
// keep-sorted start
mod client;
mod drafts;
mod labels;
mod quota;
mod submission;
mod sync;
mod token;
mod types;
mod writes;
// keep-sorted end

pub(crate) use submission::reply_headers_from_raw;

pub use {
    client::Client,
    labels::{ALL_MAIL_ID, GmailLabel, LabelKind, label_role, resolve_message_labels},
    quota::{COST_METADATA, COST_MUTATION, COST_RAW, GMAIL_QUOTA_PER_MINUTE, Lane, QuotaLimiter},
    submission::{GmailSubmission, SubmissionError},
    sync::{DEFAULT_SYNC_WINDOW_DAYS, SyncConfig},
    token::{AuthTokenProvider, SingleFlightToken, StaticToken, TokenProvider},
    types::{
        DraftListResponse, DraftMessage, DraftResource, Header, HistoryListResponse, HistoryRecord,
        LabelListResponse, MessageListResponse, MessagePayload, MessageRef, MessageResource,
        Profile, SendMessageResponse,
    },
};

/// Canonical Gmail REST API v1 base URL for the authenticated user.
pub const BASE_URL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

/// Maximum accepted raw RFC 5322 message size (64 MiB, matching Moonmail's limit).
pub(crate) const MAX_MESSAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum GmailError {
    #[error("Gmail REST transport failed")]
    Http(#[from] reqwest::Error),
    #[error("Gmail REST response read failed")]
    Io(#[from] std::io::Error),
    #[error("Invalid Gmail REST JSON response")]
    Json(#[from] serde_json::Error),
    #[error("Gmail REST credentials expired or lack permission")]
    Unauthorized,
    #[error("Gmail REST resource was not found")]
    NotFound,
    #[error("Gmail history cursor expired; full resync required")]
    HistoryExpired,
    #[error("Gmail API rate limit reached; retry after backoff")]
    RateLimited { retry_after: std::time::Duration },
    #[error("Gmail server temporarily unavailable")]
    ServerFailure,
    #[error("Gmail rejected the operation")]
    Rejected,
    #[error("Invalid or incomplete Gmail REST response")]
    Protocol,
    #[error("Read-only: Moonmail does not change this account's server")]
    ReadOnly,
    #[error("Gmail REST operation cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, GmailError>;
