//! What goes through the layers.

use {
    std::time::Duration,
    ureq::http::{Extensions, HeaderMap, Method},
};

#[derive(Clone, Debug)]
pub struct Request {
    pub method: Method,
    /// The whole address.
    pub url: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    /// What layers are told of this request, by type: never sent.
    pub extensions: Extensions,
}

impl Request {
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: HeaderMap::new(),
            body: Vec::new(),
            extensions: Extensions::new(),
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::GET, url)
    }

    /// The scheme, host and port: `https://api.example.com`.
    pub fn origin(&self) -> &str {
        let host = self.url.find("://").map_or(0, |at| at + 3);
        let end = self
            .url
            .get(host..)
            .and_then(|rest| rest.find(['/', '?', '#']))
            .map_or(self.url.len(), |at| host + at);
        self.url.get(..end).unwrap_or(&self.url)
    }
}

/// An answer, whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: body.into(),
        }
    }

    /// The header `name`, where it is text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

/// Why there is no answer. None of these says what a request carried.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    /// The service said to wait this long; nothing was sent, or this request
    /// was turned away.
    #[error("asked too often; wait {} s", .0.as_secs().max(1))]
    Limited(Duration),
    #[error("cannot be reached: {0}")]
    Network(String),
    /// A layer would not send it, or not pass on its answer.
    #[error("{0}")]
    Refused(String),
    #[error("the answer is too large; ask for less")]
    TooLarge,
    // keep-sorted end
}
