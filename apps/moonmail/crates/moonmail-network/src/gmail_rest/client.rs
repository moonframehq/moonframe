//! Blocking Gmail REST v1 HTTP client with two-lane quota limiting, 429/503
//! `Retry-After` backoff, single-flight OAuth refresh on 401, and strict
//! `&WriteAccess` gating for every mutating request.
use {
    crate::{
        Account, ExposeSecret, LoginSecret, SecretString, WriteAccess,
        gmail_rest::{
            BASE_URL, COST_METADATA, COST_RAW, DraftListResponse, DraftResource, GmailError,
            GmailLabel, HistoryListResponse, LabelListResponse, Lane, MAX_MESSAGE_BYTES,
            MessageListResponse, MessageResource, Profile, QuotaLimiter, Result, SingleFlightToken,
            TokenProvider, quota::parse_retry_after, token::AuthTokenProvider, types::decode_raw,
        },
    },
    reqwest::{
        Method, StatusCode,
        blocking::{Client as Http, Response},
    },
    serde::de::DeserializeOwned,
    serde_json::Value,
    std::{io::Read, sync::Arc, time::Duration},
    url::Url,
};

const MAX_BACKOFF_RETRIES: u32 = 3;
const METADATA_HEADERS: &[&str] = &[
    "From",
    "To",
    "Cc",
    "Reply-To",
    "Subject",
    "Date",
    "Message-ID",
    "In-Reply-To",
    "References",
    "List-Id",
];

pub(crate) fn encode_segment(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn allowed_base(url: &Url) -> bool {
    (url.scheme() == "https" || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1")))
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn bounded(mut response: Response, limit: u64) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(GmailError::Protocol);
    }
    let mut bytes = Vec::new();
    (&mut response).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(GmailError::Protocol);
    }
    Ok(bytes)
}

pub(crate) fn json_body<T: DeserializeOwned>(response: Response, limit: u64) -> Result<T> {
    Ok(serde_json::from_slice(&bounded(response, limit)?)?)
}

/// Blocking Gmail REST v1 client. Raw HTTP stays private to this module:
/// read-only endpoints go through `send_get`, and every server mutation goes
/// through `send_mutation`, which requires `&WriteAccess`.
pub struct Client {
    http: Http,
    base_url: Url,
    tokens: Arc<SingleFlightToken>,
    quota: Arc<QuotaLimiter>,
    /// Permission to mutate the Gmail mailbox. `None` for read-only accounts
    /// and always `None` under `--features read-only`.
    pub(crate) write: Option<WriteAccess>,
    pub(crate) sync_window_days: Option<u32>,
    pub(crate) account: Option<Account>,
}

impl Client {
    /// Connect a Google OAuth account using a static token (used for account checks).
    pub fn connect(account: &Account, secret: &LoginSecret) -> crate::Result<Self> {
        account.validate()?;
        if !secret.bearer {
            return Err(crate::Error::Invalid(
                "Gmail REST requires Google OAuth bearer authentication",
            ));
        }
        let mut client = Self::with_components(
            BASE_URL,
            Arc::new(SingleFlightToken::from_static(secret.value.clone())),
            QuotaLimiter::for_account(&account.email),
        )?;
        client.write = account.write_access().ok();
        client.sync_window_days = account.sync_window_days;
        client.account = Some(account.clone());
        Ok(client)
    }

    /// Connect a Google OAuth account with automatic Keychain token refresh on 401.
    pub fn connect_live(account: &Account) -> crate::Result<Self> {
        account.validate()?;
        let provider: Arc<dyn TokenProvider> = Arc::new(AuthTokenProvider::new(account.clone()));
        let mut client = Self::with_components(
            BASE_URL,
            Arc::new(SingleFlightToken::new(provider)),
            QuotaLimiter::for_account(&account.email),
        )?;
        client.write = account.write_access().ok();
        client.sync_window_days = account.sync_window_days;
        client.account = Some(account.clone());
        Ok(client)
    }

    /// Connect a Google OAuth account seeded with an already-validated bearer
    /// token while retaining automatic Keychain token refresh on HTTP 401.
    pub fn connect_live_seeded(account: &Account, secret: &LoginSecret) -> crate::Result<Self> {
        account.validate()?;
        if !secret.bearer {
            return Err(crate::Error::Invalid(
                "Gmail REST requires Google OAuth bearer authentication",
            ));
        }
        let provider: Arc<dyn TokenProvider> = Arc::new(AuthTokenProvider::new(account.clone()));
        let mut client = Self::with_components(
            BASE_URL,
            Arc::new(SingleFlightToken::with_initial(
                provider,
                secret.value.clone(),
            )),
            QuotaLimiter::for_account(&account.email),
        )?;
        client.write = account.write_access().ok();
        client.sync_window_days = account.sync_window_days;
        client.account = Some(account.clone());
        Ok(client)
    }

    /// Construct a client targeting `base_url` with custom token provider and
    /// quota limiter (for offline fake-server conformance tests and custom wiring).
    pub fn with_components(
        base_url: &str,
        tokens: Arc<SingleFlightToken>,
        quota: Arc<QuotaLimiter>,
    ) -> Result<Self> {
        let mut parsed = Url::parse(base_url).map_err(|_| GmailError::Protocol)?;
        if !allowed_base(&parsed) {
            return Err(GmailError::Protocol);
        }
        // Normalize trailing slash so `join` or path concatenation stays exact.
        let normalized = parsed.as_str().trim_end_matches('/').to_owned();
        parsed = Url::parse(&normalized).map_err(|_| GmailError::Protocol)?;
        let http = Http::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base_url: parsed,
            tokens,
            quota,
            write: None,
            sync_window_days: None,
            account: None,
        })
    }

    /// Attach write permission to this client.
    pub fn with_write_access(mut self, access: WriteAccess) -> Self {
        self.write = Some(access);
        self
    }

    /// Override the sync window in days (`Some(0)` means all mail).
    pub fn with_sync_window_days(mut self, days: Option<u32>) -> Self {
        self.sync_window_days = days;
        self
    }

    /// Access the client's shared two-lane quota limiter.
    pub fn quota(&self) -> &Arc<QuotaLimiter> {
        &self.quota
    }

    fn endpoint(&self, suffix: &str) -> Result<Url> {
        let full = format!("{}{}", self.base_url.as_str(), suffix);
        let url = Url::parse(&full).map_err(|_| GmailError::Protocol)?;
        if url.origin() != self.base_url.origin()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(GmailError::Protocol);
        }
        Ok(url)
    }

    /// Private read-only HTTP GET with quota limiting, 429/503 Retry-After backoff,
    /// and single-flight OAuth refresh + retry-once on 401.
    pub(crate) fn send_get(
        &self,
        suffix: &str,
        query: &[(&str, &str)],
        lane: Lane,
        cost: u32,
        stop: &impl Fn() -> bool,
    ) -> Result<Response> {
        self.execute(Method::GET, suffix, query, None, lane, cost, true, stop)
    }

    /// Private mutating HTTP request (POST/PUT/PATCH/DELETE).
    /// Strictly requires `&WriteAccess` AND `self.write.is_some()`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_mutation(
        &self,
        _access: &WriteAccess,
        method: Method,
        suffix: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
        lane: Lane,
        cost: u32,
        retry_on_throttle: bool,
        stop: &impl Fn() -> bool,
    ) -> Result<Response> {
        if self.write.is_none() || method == Method::GET {
            return Err(GmailError::ReadOnly);
        }
        self.execute(
            method,
            suffix,
            query,
            body,
            lane,
            cost,
            retry_on_throttle,
            stop,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn execute(
        &self,
        method: Method,
        suffix: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
        lane: Lane,
        cost: u32,
        retry_on_throttle: bool,
        stop: &impl Fn() -> bool,
    ) -> Result<Response> {
        let mut url = self.endpoint(suffix)?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        let mut refreshed_once = false;
        let mut throttle_attempt = 0u32;
        loop {
            if stop() {
                return Err(GmailError::Cancelled);
            }
            self.quota.acquire(lane, cost, stop)?;
            let (token, generation) = self.tokens.acquire()?;
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(token.expose_secret());
            if let Some(json) = body {
                req = req.json(json);
            }
            let response = req
                .send()
                .map_err(|error| GmailError::Http(error.without_url()))?;
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED {
                if !refreshed_once {
                    refreshed_once = true;
                    let _ = self.tokens.refresh_after_unauthorized(generation, &token)?;
                    continue;
                }
                return Err(GmailError::Unauthorized);
            }
            if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            {
                let header = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok());
                let delay = parse_retry_after(header, throttle_attempt);
                self.quota.record_backoff(delay);
                if retry_on_throttle && throttle_attempt < MAX_BACKOFF_RETRIES {
                    throttle_attempt += 1;
                    continue;
                }
                return Err(if status == StatusCode::TOO_MANY_REQUESTS {
                    GmailError::RateLimited { retry_after: delay }
                } else {
                    GmailError::ServerFailure
                });
            }
            if status == StatusCode::FORBIDDEN {
                return Err(GmailError::Unauthorized);
            }
            if status == StatusCode::NOT_FOUND {
                return Err(GmailError::NotFound);
            }
            if status == StatusCode::GONE {
                return Err(GmailError::HistoryExpired);
            }
            if status.is_server_error() {
                return Err(GmailError::ServerFailure);
            }
            if status.is_client_error() {
                return Err(GmailError::Rejected);
            }
            if !status.is_success() {
                return Err(GmailError::Protocol);
            }
            return Ok(response);
        }
    }

    // ---- Read-only Gmail REST v1 endpoints ----

    /// `users.getProfile` — returns email address and current `historyId`.
    pub fn profile(&self) -> Result<Profile> {
        let response = self.send_get("/profile", &[], Lane::Now, COST_METADATA, &|| false)?;
        json_body(response, 1024 * 1024)
    }

    /// `users.labels.list` — returns all system and user labels.
    pub fn list_labels(&self, lane: Lane, stop: &impl Fn() -> bool) -> Result<Vec<GmailLabel>> {
        let response = self.send_get("/labels", &[], lane, COST_METADATA, stop)?;
        let list: LabelListResponse = json_body(response, 4 * 1024 * 1024)?;
        Ok(list.labels)
    }

    /// `users.messages.list` — list message IDs matching optional query/label filters.
    pub fn list_messages(
        &self,
        query_filter: Option<&str>,
        label_id: Option<&str>,
        include_spam_trash: bool,
        page_token: Option<&str>,
        max_results: u32,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<MessageListResponse> {
        let max_str = max_results.clamp(1, 500).to_string();
        let mut params: Vec<(&str, &str)> = vec![("maxResults", &max_str)];
        if let Some(q) = query_filter.filter(|q| !q.is_empty()) {
            params.push(("q", q));
        }
        if let Some(label) = label_id.filter(|l| !l.is_empty()) {
            params.push(("labelIds", label));
        }
        if include_spam_trash {
            params.push(("includeSpamTrash", "true"));
        }
        if let Some(token) = page_token.filter(|t| !t.is_empty()) {
            params.push(("pageToken", token));
        }
        let response = self.send_get("/messages", &params, lane, COST_METADATA, stop)?;
        json_body(response, 16 * 1024 * 1024)
    }

    /// `users.messages.get?format=metadata` — headers-only metadata fetch (20 quota units).
    pub fn get_message_metadata(
        &self,
        remote_id: &str,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<MessageResource> {
        let mut params: Vec<(&str, &str)> = Vec::with_capacity(1 + METADATA_HEADERS.len());
        params.push(("format", "metadata"));
        for header in METADATA_HEADERS {
            params.push(("metadataHeaders", header));
        }
        let suffix = format!("/messages/{}", encode_segment(remote_id));
        let response = self.send_get(&suffix, &params, lane, COST_METADATA, stop)?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.messages.get?format=raw` — full RFC 5322 bytes fetch (60 quota units).
    /// Returns the exact decoded RFC 5322 message bytes alongside metadata.
    pub fn get_message_raw(
        &self,
        remote_id: &str,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<(MessageResource, Vec<u8>)> {
        let suffix = format!("/messages/{}", encode_segment(remote_id));
        let response = self.send_get(&suffix, &[("format", "raw")], lane, COST_RAW, stop)?;
        // Base64 expansion is ~4/3 of raw bytes plus JSON wrapper overhead.
        let json_limit = (MAX_MESSAGE_BYTES * 4 / 3) + 1024 * 1024;
        let resource: MessageResource = json_body(response, json_limit)?;
        let encoded = resource.raw.as_deref().ok_or(GmailError::Protocol)?;
        let bytes = decode_raw(encoded)?;
        if bytes.len() as u64 > MAX_MESSAGE_BYTES {
            return Err(GmailError::Protocol);
        }
        Ok((resource, bytes))
    }

    /// `users.history.list` — incremental delta sync from `start_history_id`.
    /// HTTP 404 or 410 maps cleanly to [`GmailError::HistoryExpired`].
    pub fn list_history(
        &self,
        start_history_id: &str,
        page_token: Option<&str>,
        max_results: u32,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<HistoryListResponse> {
        let max_str = max_results.clamp(1, 500).to_string();
        let mut params: Vec<(&str, &str)> = vec![
            ("startHistoryId", start_history_id),
            ("maxResults", &max_str),
        ];
        if let Some(token) = page_token.filter(|t| !t.is_empty()) {
            params.push(("pageToken", token));
        }
        let response = match self.send_get("/history", &params, lane, COST_METADATA, stop) {
            Ok(response) => response,
            Err(GmailError::NotFound | GmailError::HistoryExpired) => {
                return Err(GmailError::HistoryExpired);
            },
            Err(error) => return Err(error),
        };
        json_body(response, 16 * 1024 * 1024)
    }

    /// `users.drafts.list` — read-only draft listing.
    pub fn list_drafts(
        &self,
        page_token: Option<&str>,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<DraftListResponse> {
        let mut params = Vec::new();
        if let Some(token) = page_token.filter(|t| !t.is_empty()) {
            params.push(("pageToken", token));
        }
        let response = self.send_get("/drafts", &params, lane, COST_METADATA, stop)?;
        json_body(response, 4 * 1024 * 1024)
    }

    /// `users.drafts.get?format=raw` — read-only draft retrieval.
    pub fn get_draft(
        &self,
        draft_id: &str,
        lane: Lane,
        stop: &impl Fn() -> bool,
    ) -> Result<(DraftResource, Vec<u8>)> {
        let suffix = format!("/drafts/{}", encode_segment(draft_id));
        let response = self.send_get(&suffix, &[("format", "raw")], lane, COST_RAW, stop)?;
        let json_limit = (MAX_MESSAGE_BYTES * 4 / 3) + 1024 * 1024;
        let resource: DraftResource = json_body(response, json_limit)?;
        let encoded = resource
            .message
            .as_ref()
            .and_then(|m| m.raw.as_deref())
            .ok_or(GmailError::Protocol)?;
        let bytes = decode_raw(encoded)?;
        if bytes.len() as u64 > MAX_MESSAGE_BYTES {
            return Err(GmailError::Protocol);
        }
        Ok((resource, bytes))
    }

    /// Keep test/helper access to `SecretString` ergonomic without exposing HTTP.
    pub(crate) fn dummy_stop() -> bool {
        false
    }
}

#[allow(dead_code)]
fn _assert_secret_type(_: &SecretString) {}
