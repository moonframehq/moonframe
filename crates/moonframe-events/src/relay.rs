//! Listening on a Sheprd relay for webhooks, over its WebSocket API (the
//! relay's PROTOCOL.md). One socket says who listens here; each delivery
//! comes through a socket of its own, and is answered once it is kept.

use {
    crate::keys,
    base64::{
        Engine as _,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    },
    moonframe_provider::host_call,
    p256::ecdsa::{Signature, SigningKey, signature::Signer as _},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    sha2::{Digest as _, Sha256},
    std::collections::BTreeMap,
};

const LISTEN: &[u8] = b"sheprd-relay/listen/v1\0";
const HOOKS: &[u8] = b"sheprd-relay/hooks-dial/v1\0";
/// The most a delivery's head and body hold, as the relay has it.
const MAX_HEAD: usize = 36 * 1024;
const MAX_BODY: usize = 1 << 20;
/// Another listener proved our key: two apps on one profile would take the
/// place from each other for ever.
const REPLACED: u64 = 4409;
/// A socket can be dead without a word. Naming the keys again is answered, so
/// that is asked this often, and a socket silent for so long is given up.
const ASKED: u64 = 60;
const SILENT: u64 = 150;
/// Seconds to open a socket, and to hear a delivery: GitHub gives up after 10.
const OPENING: u64 = 15;
const HEARING: u64 = 30;

/// What this computer is on the relay. Kept in the keyring, so the addresses
/// given out stay good.
#[derive(Clone, Deserialize, Serialize)]
pub struct Identity {
    key: String,
    secret: String,
}

impl Identity {
    pub fn new() -> Result<Self, String> {
        // A scalar over the group's order is one in 2^32: another is drawn.
        loop {
            let key = keys::random()?;
            if SigningKey::from_slice(&key).is_ok() {
                let (key, secret) = (URL_SAFE_NO_PAD.encode(key), keys::token()?);
                return Ok(Self { key, secret });
            }
        }
    }

    fn key(&self) -> Option<SigningKey> {
        SigningKey::from_slice(&URL_SAFE_NO_PAD.decode(&self.key).ok()?).ok()
    }

    /// The address a service posts to, for the source whose hook is `hook`.
    pub fn address(&self, host: &str, hook: &str) -> Option<String> {
        let route = URL_SAFE_NO_PAD.encode(Sha256::digest(public(&self.key()?)));
        Some(format!(
            "https://{host}/hooks/{route}/{}/h/{hook}",
            self.secret
        ))
    }
}

/// A key's public half, as the relay writes it: 33 bytes.
fn public(key: &SigningKey) -> Vec<u8> {
    key.verifying_key().to_sec1_point(true).as_bytes().to_vec()
}

/// The key the relay dials with for the addresses that hold `secret`.
fn dial_key(secret: &str) -> Option<SigningKey> {
    let secret = URL_SAFE_NO_PAD.decode(secret).ok()?;
    (0..=u8::MAX).find_map(|counter| {
        let digest = Sha256::new()
            .chain_update(HOOKS)
            .chain_update(&secret)
            .chain_update([counter])
            .finalize();
        SigningKey::from_slice(&digest).ok()
    })
}

/// The answer to the relay's challenge.
fn proof(key: &SigningKey, host: &str, nonce: &[u8]) -> Value {
    let message = [LISTEN, host.as_bytes(), &[0], nonce].concat();
    let signature: Signature = key.sign(&message);
    json!({
        "key": URL_SAFE_NO_PAD.encode(public(key)),
        "signature": URL_SAFE_NO_PAD.encode(signature.to_bytes()),
    })
}

/// A webhook that came in.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Delivery {
    pub token: String,
    pub headers: Vec<(String, String)>,
    pub received_at: u64,
    #[serde(skip)]
    pub body: Vec<u8>,
}

/// A frame at the start of `bytes`: a length, then as many bytes.
fn frame(bytes: &[u8], most: usize) -> Result<Option<(&[u8], &[u8])>, ()> {
    let Some((length, rest)) = bytes.split_first_chunk::<4>() else {
        return Ok(None);
    };
    let length = usize::try_from(u32::from_be_bytes(*length)).map_err(drop)?;
    if length > most {
        return Err(());
    }
    Ok((rest.len() >= length).then(|| rest.split_at(length)))
}

/// The delivery in what came so far, `None` while it is not all there.
fn delivery(bytes: &[u8]) -> Result<Option<Delivery>, ()> {
    let Some((head, rest)) = frame(bytes, MAX_HEAD)? else {
        return Ok(None);
    };
    let Some((body, _)) = frame(rest, MAX_BODY)? else {
        return Ok(None);
    };
    let mut delivery: Delivery = serde_json::from_slice(head).map_err(drop)?;
    delivery.body = body.to_vec();
    Ok(Some(delivery))
}

/// A delivery under way.
struct Session {
    began: u64,
    held: Vec<u8>,
}

#[derive(Default)]
pub struct Relay {
    host: String,
    identity: Option<Identity>,
    /// The socket that listens, and whether the relay has named us its own.
    socket: Option<u64>,
    pub ready: bool,
    pub error: Option<String>,
    /// Deliveries under way: what came of each so far.
    sessions: BTreeMap<u64, Session>,
    /// A delivery was lost on the way.
    missed: bool,
    /// When the relay last said something, and was last asked to.
    told: u64,
    asked: u64,
    /// Not before then, after so many tries that failed.
    retry: u64,
    failed: u32,
}

/// What a message of the relay's sockets comes to.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Nothing,
    /// It listens as of now: what came before is to be asked for.
    Ready,
    /// To be answered with [`Relay::answer`] on this socket.
    Delivery(u64, Delivery),
}

impl Relay {
    pub fn new(host: &str, identity: Option<Identity>) -> Self {
        Self {
            host: host.to_owned(),
            identity,
            ..Self::default()
        }
    }

    pub fn address(&self, hook: &str) -> Option<String> {
        self.identity.as_ref()?.address(&self.host, hook)
    }

    pub fn identified(&self) -> bool {
        self.identity.is_some()
    }

    pub fn identify(&mut self, identity: Identity) {
        self.identity = Some(identity);
    }

    fn open(&self, path: &str, tag: &str) -> Result<u64, String> {
        let opened: Value = host_call(
            "http",
            "websocket",
            &json!({ "url": format!("wss://{}/v1/{path}", self.host), "tag": tag, "timeout": OPENING }),
        )?;
        opened["id"].as_u64().ok_or_else(|| "no socket".to_owned())
    }

    /// Whether a delivery was lost since this was last asked.
    pub fn missed(&mut self) -> bool {
        std::mem::take(&mut self.missed)
    }

    /// Opens the socket that listens, if it is time to, and sees that it
    /// still does. Says whether that changed anything.
    pub fn listen(&mut self, now: u64) -> bool {
        // One that says nothing holds a place others need.
        let late = |one: &Session| now.saturating_sub(one.began) > HEARING;
        let over: Vec<u64> = self
            .sessions
            .iter()
            .filter(|(_, one)| late(one))
            .map(|(id, _)| *id)
            .collect();
        for id in over {
            self.sessions.remove(&id);
            self.missed = true;
            cancel(id);
        }
        let Some(id) = self.socket else {
            return self.start(now);
        };
        if now.saturating_sub(self.told) > SILENT {
            cancel(id);
            self.lost(now, "The relay does not answer.".to_owned(), 0);
            return true;
        }
        if self.ready && now.saturating_sub(self.told.max(self.asked)) >= ASKED {
            self.asked = now;
            if let Err(error) = self.name(id) {
                self.lost(now, error, 0);
                return true;
            }
        }
        false
    }

    fn start(&mut self, now: u64) -> bool {
        if self.identity.is_none() || now < self.retry {
            return false;
        }
        match self.open("listen", "relay") {
            Ok(id) => (self.socket, self.told) = (Some(id), now),
            Err(error) => self.lost(now, error, 0),
        }
        true
    }

    /// Ends all sockets, to open them anew: after the computer slept they may
    /// be dead without a word.
    pub fn drop_all(&mut self) {
        let all = self
            .socket
            .take()
            .into_iter()
            .chain(std::mem::take(&mut self.sessions).into_keys());
        all.for_each(cancel);
        (self.ready, self.retry, self.failed) = (false, 0, 0);
    }

    fn lost(&mut self, now: u64, error: String, code: u64) {
        // One that listened ends now and then: that is no error yet.
        let was_ready = std::mem::take(&mut self.ready) && code != REPLACED;
        self.socket = None;
        self.failed = if was_ready {
            0
        } else {
            self.failed.saturating_add(1)
        };
        let wait = if code == REPLACED {
            600
        } else {
            2_u64.saturating_pow(self.failed.min(8))
        };
        self.retry = now + wait;
        self.error = match code {
            REPLACED => Some("Another window on this profile listens in its place.".to_owned()),
            _ => (!was_ready).then_some(error),
        };
    }

    fn say(&self, id: u64, message: &Value) -> Result<(), String> {
        let sent: Result<Value, String> = host_call(
            "http",
            "ws_send",
            &json!({ "id": id, "text": message.to_string() }),
        );
        sent.map(drop)
    }

    /// What a socket told. `tag` is `relay` for the one that listens.
    pub fn heard(&mut self, tag: &str, told: &Value, now: u64) -> Heard {
        let Some(id) = told["id"].as_u64() else {
            return Heard::Nothing;
        };
        if tag == "relay" {
            return self.control(id, told, now);
        }
        if told["done"] == true || told.get("error").is_some_and(|error| !error.is_null()) {
            self.missed |= self.sessions.remove(&id).is_some();
            return Heard::Nothing;
        }
        let piece = told["base64"]
            .as_str()
            .and_then(|piece| STANDARD.decode(piece).ok());
        let (Some(piece), Some(session)) = (piece, self.sessions.get_mut(&id)) else {
            return Heard::Nothing;
        };
        session.held.extend(piece);
        match delivery(&session.held) {
            Ok(None) => Heard::Nothing,
            Ok(Some(delivery)) => {
                self.sessions.remove(&id);
                Heard::Delivery(id, delivery)
            },
            Err(()) => {
                self.sessions.remove(&id);
                cancel(id);
                Heard::Nothing
            },
        }
    }

    fn control(&mut self, id: u64, told: &Value, now: u64) -> Heard {
        if self.socket != Some(id) {
            return Heard::Nothing;
        }
        self.told = now;
        if told["done"] == true || told.get("error").is_some_and(|error| !error.is_null()) {
            let why = told["error"]
                .as_str()
                .unwrap_or("The relay closed the connection.");
            self.lost(now, why.to_owned(), told["code"].as_u64().unwrap_or(0));
            return Heard::Nothing;
        }
        let message: Value = told["text"]
            .as_str()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null);
        let done = match message["t"].as_str().unwrap_or("") {
            "challenge" => self.prove(id, &message),
            "ready" => self.name(id),
            "incoming" => {
                self.accept(&message, now);
                Ok(())
            },
            "status" if message["status"] == "ok" && !self.ready => {
                (self.ready, self.failed, self.error) = (true, 0, None);
                return Heard::Ready;
            },
            "status" if message["status"] != "ok" => {
                Err(format!("The relay said {}.", message["status"]))
            },
            _ => Ok(()),
        };
        if let Err(error) = done {
            cancel(id);
            self.lost(now, error, 0);
        }
        Heard::Nothing
    }

    fn prove(&self, id: u64, message: &Value) -> Result<(), String> {
        let nonce = message["nonce"]
            .as_str()
            .and_then(|nonce| URL_SAFE_NO_PAD.decode(nonce).ok());
        let key = self.identity.as_ref().and_then(Identity::key);
        let (Some(nonce), Some(key)) = (nonce, key) else {
            return Err("The relay's challenge could not be read.".to_owned());
        };
        self.say(id, &proof(&key, &self.host, &nonce))
    }

    /// Says whose deliveries to let in: those for our own address.
    fn name(&self, id: u64) -> Result<(), String> {
        let key = self.identity.as_ref().and_then(|own| dial_key(&own.secret));
        let key = key.ok_or("This computer's address on the relay is damaged.")?;
        self.say(
            id,
            &json!({ "t": "dial_keys", "keys": [URL_SAFE_NO_PAD.encode(public(&key))] }),
        )
    }

    fn accept(&mut self, message: &Value, now: u64) {
        let session = message["session"].as_str().unwrap_or("");
        let plain = |one: u8| one.is_ascii_alphanumeric() || one == b'-' || one == b'_';
        if session.is_empty() || !session.bytes().all(plain) {
            return;
        }
        // None free: the sender is told to try later, or it is read back.
        match self.open(&format!("accept/{session}"), "hook") {
            Ok(id) => drop(self.sessions.insert(id, Session {
                began: now,
                held: Vec::new(),
            })),
            Err(_) => self.missed = true,
        }
    }

    /// Answers a delivery's sender.
    pub fn answer(&self, id: u64, status: u16) {
        let body = json!({ "status": status }).to_string();
        let length = u32::try_from(body.len()).unwrap_or(0).to_be_bytes();
        let bytes = [&length, body.as_bytes()].concat();
        // The relay closes the socket once it has read it.
        let sent: Result<Value, String> = host_call(
            "http",
            "ws_send",
            &json!({ "id": id, "base64": STANDARD.encode(bytes) }),
        );
        if let Err(error) = sent {
            moonframe_provider::log(&format!("a webhook went unanswered: {error}"));
        }
    }
}

pub fn cancel(id: u64) {
    let _: Result<Value, String> = host_call("http", "cancel", &json!({ "id": id }));
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "relay_tests.rs"]
mod tests;
