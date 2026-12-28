//! The network itself.

use {
    crate::{Error, Request, Response, Transport, header},
    std::time::Duration,
    ureq::http,
};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connect: Duration,
    /// For the whole request.
    pub total: Duration,
    /// The largest answer read, in bytes.
    pub answer: u64,
}

/// Makes requests over HTTPS alone, and follows no redirect: a token must not
/// travel to another host.
pub fn network(user_agent: &str, limits: Limits) -> impl Transport + use<> {
    let agent = ureq::Agent::config_builder()
        .timeout_connect(Some(limits.connect))
        .timeout_global(Some(limits.total))
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(user_agent)
        .build()
        .new_agent();
    move |request: Request| {
        let mut asked = http::Request::new(());
        *asked.method_mut() = request.method;
        *asked.uri_mut() = request
            .url
            .parse()
            .map_err(|_| Error::Refused("not an address".to_owned()))?;
        *asked.headers_mut() = request.headers;
        let sent = if request.body.is_empty() {
            agent.run(asked)
        } else {
            agent.run(asked.map(|()| request.body))
        };
        let (parts, mut body) = sent.map_err(failed)?.into_parts();
        let body = body
            .with_config()
            .limit(limits.answer)
            .read_to_vec()
            .map_err(failed)?;
        let mut headers = parts.headers;
        // Of how it came, not of what is here.
        for name in [
            header::CONNECTION,
            header::CONTENT_ENCODING,
            header::CONTENT_LENGTH,
            header::TRANSFER_ENCODING,
        ] {
            headers.remove(name);
        }
        Ok(Response {
            status: parts.status.as_u16(),
            headers,
            body,
        })
    }
}

fn failed(error: ureq::Error) -> Error {
    match error {
        ureq::Error::BodyExceedsLimit(_) => Error::TooLarge,
        error => Error::Network(error.to_string()),
    }
}
