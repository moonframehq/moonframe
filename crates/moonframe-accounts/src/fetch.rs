//! One request to a service, through the app's HTTP client and its layers
//! (`moonframe-http`): the token goes in last, where neither they nor an
//! error can tell it.

use {
    crate::service::{Call, Method, Sends, Service},
    moonframe_http::{
        Account, Client, Credential, Error, HeaderName, HeaderValue, Limits, Method as Verb,
        Request, Transport, header, network,
    },
    moonframe_http_cache::Scope,
    secrecy::SecretString,
    serde_json::Value,
    std::{sync::Arc, time::Duration},
};

const LIMITS: Limits = Limits {
    connect: Duration::from_secs(10),
    total: Duration::from_secs(120),
    answer: 1024 * 1024,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) body: Value,
    /// Its `ETag`: two answers with the same one are the same.
    pub(crate) tag: Option<String>,
}

/// Whose request it is.
pub(crate) struct As {
    pub(crate) account: Account,
    /// Whose answers it brings, to have them kept.
    pub(crate) scope: Option<Scope>,
}

/// Makes a request, waiting for it.
pub(crate) type Fetch = Arc<dyn Fn(&Service, &Call, &As) -> Result<Answer, String> + Send + Sync>;

pub(crate) fn https() -> impl Transport + 'static {
    network("Moonframe", LIMITS)
}

pub(crate) fn over(client: Arc<Client>) -> Fetch {
    Arc::new(move |service, call, by| {
        let response = client
            .send(request(service, call, by))
            .map_err(|error| told(service, &error))?;
        Ok(answer(response))
    })
}

pub(crate) fn credential(service: &Service, token: SecretString) -> Credential {
    let (header, prefix) = match service.sends {
        Sends::Bearer => (header::AUTHORIZATION, "Bearer "),
        Sends::XApiKey => (HeaderName::from_static("x-api-key"), ""),
    };
    Credential {
        origin: service.origin.to_owned(),
        header,
        prefix,
        token,
    }
}

pub(crate) fn request(service: &Service, call: &Call, by: &As) -> Request {
    let verb = match call.method {
        Method::Get => Verb::GET,
        Method::Post => Verb::POST,
        Method::Put => Verb::PUT,
    };
    let mut request = Request::new(verb, format!("{}{}", service.origin, call.path));
    let json = HeaderValue::from_static("application/json");
    request.headers.insert(header::ACCEPT, json.clone());
    if call.method != Method::Get {
        request.headers.insert(header::CONTENT_TYPE, json);
        let body = call.body.as_ref().unwrap_or(&Value::Null);
        request.body = body.to_string().into_bytes();
    }
    if service.sends == Sends::XApiKey {
        let version = HeaderValue::from_static("2023-06-01");
        request.headers.insert("anthropic-version", version);
    }
    request.extensions.insert(by.account);
    if let Some(scope) = &by.scope {
        request.extensions.insert(scope.clone());
    }
    request
}

pub(crate) fn answer(response: moonframe_http::Response) -> Answer {
    let tag = response.header("etag").map(str::to_owned);
    let body = serde_json::from_slice(&response.body).unwrap_or_else(|_| {
        let text = String::from_utf8_lossy(&response.body);
        Value::String(text.chars().take(500).collect())
    });
    Answer {
        status: response.status,
        body,
        tag,
    }
}

fn told(service: &Service, error: &Error) -> String {
    let name = service.name;
    match error {
        Error::Limited(wait) => format!(
            "{name} was asked too often; ask again in {} s",
            wait.as_secs().max(1)
        ),
        Error::Network(why) => format!("cannot reach {name}: {why}"),
        Error::Refused(why) => format!("{name}: {why}"),
        Error::TooLarge => format!("{name}'s answer is too large; ask for less"),
    }
}
