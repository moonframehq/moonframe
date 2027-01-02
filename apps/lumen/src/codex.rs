//! Codex device authorization. The UI sees only the user code and
//! fixed messages. Neither credentials nor a provider URL come from the draft.
use {
    moonkit_provider_setup::{OAuthClient, OAuthTokens},
    moonkit_providers::Endpoint,
    reqwest::{Client, Response, StatusCode},
    serde::{Deserialize, de::DeserializeOwned},
    serde_json::{Value, json},
    std::{sync::mpsc::SyncSender, time::Duration},
    tokio::time::{sleep, timeout},
    tokio_util::sync::{CancellationToken, DropGuard},
};

use crate::{Message, Preview, live::Chat};

// keep-sorted start
mod catalog;
#[cfg(unix)]
mod store;
#[cfg(test)]
mod tests;
// keep-sorted end
pub(super) use catalog::{Account, Catalog};

const AUTH: &str = "https://auth.openai.com";
pub(super) const BASE: &str = "https://chatgpt.com/backend-api/codex";
const INVALID: &str = "Invalid device login response";
const NETWORK: &str = "Could not reach OpenAI";
const DENIED: &str = "Check ChatGPT device code settings";
const EXPIRED: &str = "Device code expired";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Default)]
pub(super) enum Mode {
    // keep-sorted start
    #[cfg(unix)]
    #[default]
    Saved,
    #[cfg_attr(not(unix), default)]
    Temporary,
    // keep-sorted end
}

impl Mode {
    async fn connect(self, show: impl FnOnce(String) -> bool) -> Result<Account> {
        match self {
            #[cfg(unix)]
            Self::Saved => store::Store::open()?.login(AUTH, show).await,
            Self::Temporary => {
                let client = client()?;
                let tokens = authorize(&client, AUTH, show).await?;
                account(client, &tokens)
            },
        }
    }
}

#[cfg(unix)]
pub(super) fn logout() -> std::io::Result<()> {
    store::Store::open()
        .and_then(|store| store.logout())
        .map_err(std::io::Error::other)?;
    println!("Removed Lumen’s saved Codex login.");
    Ok(())
}

pub(super) enum Stage {
    // keep-sorted start
    Failed(&'static str),
    Requesting,
    Waiting(String),
    // keep-sorted end
}

pub(super) struct Login {
    pub stage: Stage,
    _cancel: DropGuard,
}

pub(super) struct Event {
    stop: CancellationToken,
    update: Update,
}

enum Update {
    // keep-sorted start
    Finished(Result<Box<Account>>),
    Waiting(String),
    // keep-sorted end
}

impl Login {
    pub fn start(tx: SyncSender<Message>, mode: Mode) -> Self {
        let stop = CancellationToken::new();
        let guard = stop.clone().drop_guard();
        std::thread::spawn(move || {
            let send = |update| {
                tx.send(Message::Codex(Event {
                    stop: stop.clone(),
                    update,
                }))
                .is_ok()
            };
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                send(Update::Finished(Err("Cannot start device login")));
                return;
            };
            runtime.block_on(async {
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => {},
                    result = mode.connect(|code| send(Update::Waiting(code))) => {
                        send(Update::Finished(result.map(Box::new)));
                    }
                }
            });
        });
        Self {
            stage: Stage::Requesting,
            _cancel: guard,
        }
    }
}

impl Event {
    pub fn apply(self, app: &mut Preview, tx: &SyncSender<Message>, size: (u16, u16)) -> bool {
        // Esc can race with an already queued result, even across retries.
        if self.stop.is_cancelled() {
            return false;
        }
        let Some(login) = &mut app.codex else {
            return false;
        };
        match self.update {
            Update::Waiting(code) => login.stage = Stage::Waiting(code),
            Update::Finished(Err(reason)) => login.stage = Stage::Failed(reason),
            Update::Finished(Ok(account)) => {
                app.codex = None;
                app.show(None);
                app.draft.clear();
                let mut chat = Chat::codex(*account, tx.clone());
                chat.resize(size.0, size.1);
                app.live = Some(chat);
            },
        }
        true
    }
}

#[derive(Deserialize)]
struct Device {
    device_auth_id: String,
    #[serde(alias = "usercode")]
    user_code: String,
    #[serde(default)]
    interval: Value,
}

#[derive(Deserialize)]
struct Grant {
    authorization_code: String,
    code_verifier: String,
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
    decode_bounded(response, 64 * 1024).await
}

async fn decode_bounded<T: DeserializeOwned>(mut response: Response, limit: usize) -> Result<T> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > limit {
            return Err(INVALID);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| INVALID)
}

fn client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| NETWORK)
}

async fn authorize(
    client: &Client,
    issuer: &str,
    show: impl FnOnce(String) -> bool,
) -> Result<OAuthTokens> {
    let config = OAuthClient::defaults("openai-codex").map_err(|_| INVALID)?;
    let response = client
        .post(format!("{issuer}/api/accounts/deviceauth/usercode"))
        .json(&json!({"client_id":config.client_id}))
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if !response.status().is_success() {
        return Err(DENIED);
    }
    let device: Device = decode(response).await?;
    if device.device_auth_id.is_empty()
        || !(1..=32).contains(&device.user_code.len())
        || !device
            .user_code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(INVALID);
    }
    let seconds = match &device.interval {
        Value::String(s) => s.trim().parse::<u64>().map_err(|_| INVALID)?,
        Value::Null => 5,
        n => n.as_u64().ok_or(INVALID)?,
    };
    if !show(device.user_code.clone()) {
        return Err("Login cancelled");
    }
    let grant = timeout(
        Duration::from_secs(900),
        poll(client, issuer, device, seconds),
    )
    .await
    .map_err(|_| EXPIRED)??;
    let response = client
        .post(format!("{issuer}/oauth/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &config.client_id),
            ("code", &grant.authorization_code),
            ("code_verifier", &grant.code_verifier),
            (
                "redirect_uri",
                "https://auth.openai.com/deviceauth/callback",
            ),
        ])
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if !response.status().is_success() {
        return Err("OpenAI declined this sign-in");
    }
    let tokens: Value = decode(response).await?;
    OAuthTokens::import_codex(&json!({"tokens":tokens}).to_string()).map_err(|_| INVALID)
}

fn account(client: Client, auth: &OAuthTokens) -> Result<Account> {
    let account = auth
        .account_id()
        .filter(|s| !s.trim().is_empty())
        .ok_or(INVALID)?;
    Account::new(client, BASE, account, auth.access_token())
}

async fn poll(client: &Client, issuer: &str, device: Device, seconds: u64) -> Result<Grant> {
    let request = json!({"device_auth_id":device.device_auth_id, "user_code":device.user_code});
    let url = format!("{issuer}/api/accounts/deviceauth/token");
    let mut delay = seconds.clamp(1, 900);
    loop {
        sleep(Duration::from_secs(delay)).await;
        let response = client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|_| NETWORK)?;
        match response.status() {
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => continue,
            StatusCode::TOO_MANY_REQUESTS => delay += 5,
            status if status.is_success() => {
                let grant: Grant = decode(response).await?;
                if grant.authorization_code.is_empty() || grant.code_verifier.is_empty() {
                    return Err(INVALID);
                }
                return Ok(grant);
            },
            StatusCode::BAD_REQUEST => {
                let body: Value = decode(response).await?;
                let error = &body["error"];
                match error["code"].as_str().or_else(|| error.as_str()) {
                    Some("deviceauth_authorization_pending" | "authorization_pending") => continue,
                    Some("slow_down") => delay += 5,
                    Some("expired_token") => return Err(EXPIRED),
                    _ => return Err(DENIED),
                }
            },
            _ => return Err(DENIED),
        }
    }
}
