//! Native Microsoft Graph mail adapter (incoming sync, mutations, submission).
//!
//! Raw HTTP execution stays private to this module: read paths use GET helpers
//! (`get_json`, `get_bytes`), while every mutating verb (`post_json`,
//! `post_raw`, `patch_json`, `delete`) requires a [`WriteAccess`] token and
//! refuses to run on read-only clients.
// keep-sorted start
mod drafts;
mod folders;
mod submission;
mod sync;
mod writes;
// keep-sorted end

pub use {
    drafts::{GraphAttachment, GraphDraft},
    submission::{FallbackError, FallbackOutcome, FallbackSubmission, GraphSubmissionError},
};

use {
    crate::{Account, BlockedError, ExposeSecret, LoginSecret, SecretString, Service, WriteAccess},
    reqwest::{
        Method, StatusCode,
        blocking::{Client as Http, RequestBuilder, Response},
    },
    serde::de::DeserializeOwned,
    serde_json::Value,
    std::{
        io::Read,
        sync::{Arc, Condvar, Mutex},
        time::{Duration, Instant},
    },
    url::Url,
};

/// Production Microsoft Graph v1.0 root endpoint.
pub const BASE_URL: &str = "https://graph.microsoft.com/v1.0/";

/// Microsoft Graph allows at most 4 concurrent requests per mailbox.
pub const MAX_CONCURRENT_REQUESTS: usize = 4;

/// Maximum raw MIME message size downloaded via `/$value` (64 MiB).
pub(crate) const MAX_MIME_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum JSON payload read from Graph responses (16 MiB).
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum number of retries after HTTP 429/503 responses.
const DEFAULT_MAX_RETRIES: u8 = 3;

/// Default cap on automatic `Retry-After` sleep before surfacing `Throttled`.
const DEFAULT_MAX_RETRY_SLEEP: Duration = Duration::from_secs(30);

/// Header requesting ImmutableId values that remain stable across folder moves.
pub(crate) const PREFER_IMMUTABLE_ID: &str = "IdType=\"ImmutableId\"";

#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("Microsoft Graph network request failed")]
    Http(#[from] reqwest::Error),
    #[error("Microsoft Graph response read failed")]
    Io(#[from] std::io::Error),
    #[error("Invalid Microsoft Graph JSON response")]
    Json(#[from] serde_json::Error),
    #[error("Microsoft Graph credentials expired or unauthorized")]
    Unauthorized,
    #[error(transparent)]
    Blocked(#[from] BlockedError),
    #[error("Microsoft Graph resource no longer exists")]
    NotFound,
    #[error("Microsoft Graph delta cursor expired")]
    CursorExpired,
    #[error("Microsoft Graph throttled the request")]
    Throttled { retry_after: Option<Duration> },
    #[error("Microsoft Graph server error (HTTP {0})")]
    ServerFailure(u16),
    #[error("Microsoft Graph rejected the request: {0}")]
    Rejected(String),
    #[error("Invalid or unexpected Microsoft Graph response: {0}")]
    Protocol(&'static str),
    #[error("Read-only: Moonmail does not change this account's server")]
    ReadOnly,
}

pub(crate) type Result<T> = std::result::Result<T, GraphError>;

/// Blocking semaphore enforcing Microsoft Graph's per-mailbox concurrency limit.
struct ConcurrencyLimiter {
    max: usize,
    in_flight: Mutex<usize>,
    available: Condvar,
}

struct Permit<'a>(&'a ConcurrencyLimiter);

impl ConcurrencyLimiter {
    fn new(max: usize) -> Self {
        Self {
            max: max.max(1),
            in_flight: Mutex::new(0),
            available: Condvar::new(),
        }
    }

    fn acquire(&self) -> Permit<'_> {
        let mut count = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *count >= self.max {
            count = self
                .available
                .wait(count)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *count += 1;
        Permit(self)
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut count = self
            .0
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *count = count.saturating_sub(1);
        self.0.available.notify_one();
    }
}

/// Blocking Microsoft Graph client for a connection-owning mail worker.
pub struct Client {
    http: Http,
    base: Url,
    token: SecretString,
    limiter: Arc<ConcurrencyLimiter>,
    max_retries: u8,
    max_retry_sleep: Duration,
    pub(crate) max_delta_pages: usize,
    /// Permission to change the server. Without it, sync records dry runs
    /// instead of mutating the server.
    pub(crate) write: Option<WriteAccess>,
}

impl Client {
    /// Connect to production Microsoft Graph (`https://graph.microsoft.com/v1.0/`).
    pub fn new(token: SecretString) -> Result<Self> {
        Self::with_base_url(BASE_URL, token)
    }

    /// Connect to a validated base URL (`https://`, or `http://127.0.0.1` for
    /// offline fake-server tests).
    pub fn with_base_url(base_url: &str, token: SecretString) -> Result<Self> {
        let mut base =
            Url::parse(base_url).map_err(|_| GraphError::Protocol("invalid base URL"))?;
        if !allowed_url(&base) {
            return Err(GraphError::Protocol(
                "Graph requires an https:// URL (or 127.0.0.1 fixture)",
            ));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let http = Http::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base,
            token,
            limiter: Arc::new(ConcurrencyLimiter::new(MAX_CONCURRENT_REQUESTS)),
            max_retries: DEFAULT_MAX_RETRIES,
            max_retry_sleep: DEFAULT_MAX_RETRY_SLEEP,
            max_delta_pages: 512,
            write: None,
        })
    }

    /// Connect a registered Microsoft Graph account with its stored Bearer token.
    pub fn connect(account: &Account, secret: &LoginSecret) -> crate::Result<Self> {
        account.validate()?;
        if !secret.bearer {
            return Err(crate::Error::Invalid(
                "Microsoft Graph requires OAuth bearer credentials",
            ));
        }
        let mut client = Self::new(secret.value.clone())?;
        client.write = account.write_access().ok();
        Ok(client)
    }

    /// Grant this client permission to perform server mutations.
    pub fn with_write_access(mut self, access: WriteAccess) -> Self {
        self.write = Some(access);
        self
    }

    /// Configure the maximum automatic sleep on `429`/`503` `Retry-After`
    /// responses (useful in offline tests).
    pub fn with_retry_policy(mut self, max_retries: u8, max_retry_sleep: Duration) -> Self {
        self.max_retries = max_retries;
        self.max_retry_sleep = max_retry_sleep;
        self
    }

    /// Configure how many delta pages each folder processes per sync pass
    /// before persisting `@odata.nextLink` and yielding to other folders.
    pub fn with_max_delta_pages(mut self, pages: usize) -> Self {
        self.max_delta_pages = pages.max(1);
        self
    }

    /// Verify token and `Mail.ReadWrite` access without downloading mail or
    /// modifying server state.
    pub fn check_connection(&self) -> Result<()> {
        let url = self.endpoint(&["me", "mailFolders", "inbox"])?;
        let _: Value = self.get_json(url, Service::Mail)?;
        Ok(())
    }

    pub(crate) fn endpoint(&self, segments: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| GraphError::Protocol("base URL cannot have path segments"))?
            .pop_if_empty()
            .extend(segments);
        Ok(url)
    }

    /// Resolve a Graph `@odata.nextLink` or `@odata.deltaLink` while enforcing
    /// that credentials are never sent to a different origin.
    pub(crate) fn resolve_link(&self, link: &str) -> Result<Url> {
        let url = self
            .base
            .join(link)
            .map_err(|_| GraphError::Protocol("invalid OData link"))?;
        if url.origin() != self.base.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(GraphError::Protocol("OData link changed origin"));
        }
        Ok(url)
    }

    pub(crate) fn get_json<T: DeserializeOwned>(&self, url: Url, service: Service) -> Result<T> {
        let response = self.send_with_retry(
            || {
                self.http
                    .get(url.clone())
                    .header("Prefer", PREFER_IMMUTABLE_ID)
            },
            service,
        )?;
        let bytes = read_bounded(response, MAX_JSON_BYTES)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(crate) fn get_bytes(&self, url: Url, limit: u64, service: Service) -> Result<Vec<u8>> {
        let response = self.send_with_retry(
            || {
                self.http
                    .get(url.clone())
                    .header("Prefer", PREFER_IMMUTABLE_ID)
            },
            service,
        )?;
        read_bounded(response, limit)
    }

    pub(crate) fn post_json<T: DeserializeOwned>(
        &self,
        _access: &WriteAccess,
        url: Url,
        body: &Value,
        service: Service,
    ) -> Result<T> {
        self.ensure_writable()?;
        let response = self.send_with_retry(
            || {
                self.http
                    .post(url.clone())
                    .header("Prefer", PREFER_IMMUTABLE_ID)
                    .json(body)
            },
            service,
        )?;
        let bytes = read_bounded(response, MAX_JSON_BYTES)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Submit raw bytes (e.g. base64 MIME to `/me/sendMail`). Never retries
    /// automatically after a transport ambiguity so a message cannot double-send.
    pub(crate) fn post_raw_once(
        &self,
        _access: &WriteAccess,
        url: Url,
        content_type: &str,
        body: Vec<u8>,
        service: Service,
    ) -> Result<()> {
        self.ensure_writable()?;
        let _permit = self.limiter.acquire();
        let request = self
            .http
            .request(Method::POST, url)
            .bearer_auth(self.token.expose_secret())
            .header("Content-Type", content_type)
            .header("Prefer", PREFER_IMMUTABLE_ID)
            .body(body);
        let response = request
            .send()
            .map_err(|e| GraphError::Http(e.without_url()))?;
        let _ = classify_response(response, service)?;
        Ok(())
    }

    pub(crate) fn patch_json(
        &self,
        _access: &WriteAccess,
        url: Url,
        body: &Value,
        service: Service,
    ) -> Result<Value> {
        self.ensure_writable()?;
        let response = self.send_with_retry(
            || {
                self.http
                    .patch(url.clone())
                    .header("Prefer", PREFER_IMMUTABLE_ID)
                    .json(body)
            },
            service,
        )?;
        let bytes = read_bounded(response, MAX_JSON_BYTES)?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(crate) fn delete(&self, _access: &WriteAccess, url: Url, service: Service) -> Result<()> {
        self.ensure_writable()?;
        let _ = self.send_with_retry(
            || {
                self.http
                    .delete(url.clone())
                    .header("Prefer", PREFER_IMMUTABLE_ID)
            },
            service,
        )?;
        Ok(())
    }

    fn ensure_writable(&self) -> Result<()> {
        if self.write.is_none() {
            return Err(GraphError::ReadOnly);
        }
        Ok(())
    }

    /// Raw HTTP dispatch is private to `graph::mod`. Enforces concurrency
    /// limits and bounded `Retry-After` handling on HTTP 429 and 503.
    fn send_with_retry(
        &self,
        build: impl Fn() -> RequestBuilder,
        service: Service,
    ) -> Result<Response> {
        let mut attempt = 0u8;
        loop {
            let result = {
                let _permit = self.limiter.acquire();
                let response = build()
                    .bearer_auth(self.token.expose_secret())
                    .send()
                    .map_err(|e| GraphError::Http(e.without_url()))?;
                classify_response(response, service)
            };
            match result {
                Ok(ok) => return Ok(ok),
                Err(GraphError::Throttled { retry_after }) if attempt < self.max_retries => {
                    let wait = retry_after.unwrap_or_else(|| Duration::from_secs(1 << attempt));
                    if wait > self.max_retry_sleep {
                        return Err(GraphError::Throttled {
                            retry_after: Some(wait),
                        });
                    }
                    attempt += 1;
                    let deadline = Instant::now() + wait;
                    while Instant::now() < deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        std::thread::sleep(remaining.min(Duration::from_millis(50)));
                    }
                },
                Err(other) => return Err(other),
            }
        }
    }
}

fn allowed_url(url: &Url) -> bool {
    (url.scheme() == "https" || url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn read_bounded(mut response: Response, limit: u64) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(GraphError::Protocol("response exceeds size limit"));
    }
    let mut bytes = Vec::new();
    (&mut response).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(GraphError::Protocol("response exceeds size limit"));
    }
    Ok(bytes)
}

fn classify_response(response: Response, service: Service) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let retry_after = parse_retry_after(response.headers());
    let body = read_bounded(response, 65536).unwrap_or_default();
    let text = String::from_utf8_lossy(&body);
    let code = extract_graph_error_code(&text);
    if status == StatusCode::GONE || is_cursor_expired_code(code.as_deref()) {
        return Err(GraphError::CursorExpired);
    }
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(GraphError::Throttled { retry_after });
    }
    if status == StatusCode::UNAUTHORIZED {
        if crate::blocked::is_microsoft_admin_consent_json(&text) {
            return Err(GraphError::Blocked(BlockedError::admin_consent(
                service, None,
            )));
        }
        return Err(GraphError::Unauthorized);
    }
    if status == StatusCode::FORBIDDEN {
        return Err(GraphError::Blocked(BlockedError::admin_consent(
            service, None,
        )));
    }
    if status == StatusCode::NOT_FOUND {
        return Err(GraphError::NotFound);
    }
    if status.is_server_error() {
        return Err(GraphError::ServerFailure(status.as_u16()));
    }
    let detail = code.unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
    Err(GraphError::Rejected(detail))
}

pub(crate) fn extract_graph_error_code(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

pub(crate) fn is_cursor_expired_code(code: Option<&str>) -> bool {
    code.is_some_and(|c| {
        c.eq_ignore_ascii_case("syncStateNotFound")
            || c.eq_ignore_ascii_case("syncStateInvalid")
            || c.eq_ignore_ascii_case("errorSyncStateNotFound")
    })
}

/// Parse HTTP `Retry-After` header (integer delta-seconds).
pub(crate) fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let value = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    None
}
