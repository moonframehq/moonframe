//! One request to a service: a deadline, a size cap, no redirects (a token
//! must not travel to another host), and errors that never carry a token.

use {
    crate::service::{Call, Method, Sends, Service},
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::Value,
    std::{sync::Arc, time::Duration},
};

/// The largest answer read.
const LIMIT: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Value,
}

/// Makes a request, waiting for it: the network, or a test's stand-in.
pub(crate) type Fetch =
    Arc<dyn Fn(&Service, &Call, &SecretString) -> Result<Answer, String> + Send + Sync>;

pub(crate) fn network() -> Fetch {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("Moonframe")
        .build()
        .new_agent();
    Arc::new(move |service, call, token| {
        let url = format!("{}{}", service.origin, call.path);
        let (header, value) = match service.sends {
            Sends::Bearer => ("Authorization", format!("Bearer {}", token.expose_secret())),
            Sends::Key => ("Authorization", token.expose_secret().to_owned()),
            Sends::XApiKey => ("x-api-key", token.expose_secret().to_owned()),
        };
        let sent = if call.method != Method::Get {
            let request = if call.method == Method::Put {
                agent.put(&url)
            } else {
                agent.post(&url)
            };
            let mut request = request
                .header(header, value)
                .header("Accept", "application/json")
                .header("Content-Type", "application/json");
            if service.sends == Sends::XApiKey {
                request = request.header("anthropic-version", "2023-06-01");
            }
            request.send(call.body.as_ref().unwrap_or(&Value::Null).to_string())
        } else {
            let mut request = agent
                .get(&url)
                .header(header, value)
                .header("Accept", "application/json");
            if service.sends == Sends::XApiKey {
                request = request.header("anthropic-version", "2023-06-01");
            }
            request.call()
        };
        let mut response =
            sent.map_err(|error| format!("cannot reach {}: {error}", service.name))?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(LIMIT)
            .read_to_string()
            .map_err(|error| format!("{}'s answer: {error}; ask for less", service.name))?;
        let body = serde_json::from_str(&text)
            .unwrap_or_else(|_| Value::String(text.chars().take(500).collect()));
        Ok(Answer { status, body })
    })
}
