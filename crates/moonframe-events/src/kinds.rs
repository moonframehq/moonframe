//! The connectors. Each turns what its service pushes ([`hook`]) and what it
//! says when asked ([`ask`], [`pulled`]) into the same events. To add one, add
//! its `Kind`, a module here, and a line to each `match`.

pub mod cloudflare;
pub mod github;
pub mod grafana;
pub mod ntfy;
pub mod webhook;

use {
    crate::{
        event::Event,
        source::{Ask, Kind, Private, Pulled, Since},
    },
    serde_json::Value,
};

/// A webhook as it was sent: header names in lower case.
pub struct Hook<'a> {
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
    pub at: u64,
}

impl Hook<'_> {
    pub fn header(&self, name: &str) -> &str {
        let found = self
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map_or("", |(_, value)| value)
    }
}

/// Why a webhook is not taken, as the status its sender gets.
pub const FORGED: u16 = 401;
/// GitHub was left at sending a form.
pub const FORM: u16 = 415;

/// A webhook's events, once it is known to be from the service.
pub fn hook(kind: Kind, private: &Private, hook: &Hook<'_>) -> Result<Vec<Event>, u16> {
    let real = match kind {
        Kind::Github => crate::keys::signed(
            &private.secret,
            hook.body,
            hook.header("x-hub-signature-256"),
        ),
        Kind::Grafana => crate::keys::signed(
            &private.secret,
            hook.body,
            hook.header("x-grafana-alerting-signature"),
        ),
        Kind::Cloudflare => crate::keys::same(hook.header("cf-webhook-auth"), &private.secret),
        // Its address is the secret.
        Kind::Ntfy | Kind::Webhook => true,
    };
    if !real {
        return Err(FORGED);
    }
    let Ok(body) = serde_json::from_slice::<Value>(hook.body) else {
        if kind == Kind::Github {
            return Err(FORM);
        }
        return Ok(vec![webhook::plain(
            &String::from_utf8_lossy(hook.body),
            hook.at,
        )]);
    };
    Ok(match kind {
        Kind::Cloudflare => cloudflare::events(&body, hook.at),
        Kind::Github => github::hook(hook.header("x-github-event"), &body),
        Kind::Grafana => grafana::events(&body, hook.at),
        Kind::Ntfy | Kind::Webhook => vec![webhook::event(&body, hook.at)],
    })
}

/// A message of the source's ntfy topic: its events, and whether the service
/// had more to say than fits in one.
pub fn message(kind: Kind, message: &Value) -> (Vec<Event>, bool) {
    let at = message["time"].as_u64().unwrap_or(0);
    let said = message["message"].as_str().unwrap_or("");
    match kind {
        Kind::Cloudflare if said.starts_with("c1\t") => {
            (cloudflare::events(&cloudflare::unpack(said), at), false)
        },
        Kind::Grafana if said.starts_with("g1\t") => {
            let body = grafana::unpack(said);
            let more = body["truncatedAlerts"] != 0;
            (grafana::events(&body, at), more)
        },
        _ => (vec![ntfy::event(message)], false),
    }
}

/// What the address of an ntfy topic has to end in for the service's own
/// message to come out as [`message`] reads it.
pub fn template(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Cloudflare => Some(cloudflare::TEMPLATE),
        Kind::Grafana => Some(grafana::TEMPLATE),
        Kind::Github | Kind::Ntfy | Kind::Webhook => None,
    }
}

/// The first request of reading back, or `None` where the service keeps
/// nothing to read, or the user gave no way in.
pub fn ask(since: &Since<'_>, private: &Private) -> Option<Ask> {
    match since.source.kind {
        Kind::Cloudflare => private.token.as_ref().and(cloudflare::ask(since)),
        Kind::Github => github::ask(since),
        Kind::Grafana => private.token.as_ref().and(grafana::ask(since)),
        Kind::Ntfy | Kind::Webhook => None,
    }
}

pub fn pulled(since: &Since<'_>, step: &str, body: &Value) -> Result<Pulled, String> {
    match since.source.kind {
        Kind::Cloudflare => cloudflare::pulled(since, step, body),
        Kind::Github => github::pulled(since, step, body),
        Kind::Grafana => grafana::pulled(since, step, body),
        Kind::Ntfy | Kind::Webhook => Ok(Pulled::default()),
    }
}

/// Seconds between two times of reading back. While `pushed`, it only makes
/// up for what a service could not deliver.
pub fn every(kind: Kind, signed: bool, pushed: bool) -> u64 {
    match kind {
        // Signed out, GitHub answers 60 times an hour in all.
        Kind::Github if !signed => 900,
        // A page of runs is some 400 KB.
        Kind::Github if pushed => 1800,
        _ if pushed => 600,
        _ => 180,
    }
}
