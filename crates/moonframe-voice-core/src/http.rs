//! Requests as data, for any client to send, and reading a refusal.

use {crate::Error, serde_json::Value};

/// The most of a refusal's words kept, in characters.
const MAX_DETAIL: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

/// An HTTP request to send as it is. Its headers may carry the key, so log
/// the address at most, never the headers.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// Empty for a GET.
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub(crate) fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::Get,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub(crate) fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: Method::Post,
            url: url.into(),
            headers: Vec::new(),
            body,
        }
    }

    pub(crate) fn json(url: impl Into<String>, body: &Value) -> Result<Self, Error> {
        Ok(Self::post(url, serde_json::to_vec(body)?).header("Content-Type", "application/json"))
    }

    pub(crate) fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    /// Adds `Authorization: Bearer {key}`, unless `key` is empty.
    pub(crate) fn bearer(self, key: &str) -> Self {
        if key.is_empty() {
            self
        } else {
            self.header("Authorization", format!("Bearer {key}"))
        }
    }

    /// The value of the header `name`, ignoring case.
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

impl std::fmt::Debug for HttpRequest {
    /// Headers left out: they may hold the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// A `multipart/form-data` body.
pub struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Multipart {
    /// Parts separated by `boundary`, which must not occur in them: make it
    /// random, with [`boundary`].
    pub fn new(boundary: impl Into<String>) -> Self {
        Self {
            boundary: boundary.into(),
            body: Vec::new(),
        }
    }

    pub fn text(&mut self, name: &str, value: &str) -> &mut Self {
        let boundary = &self.boundary;
        self.body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
        self
    }

    pub fn file(&mut self, name: &str, filename: &str, mime: &str, bytes: &[u8]) -> &mut Self {
        let boundary = &self.boundary;
        self.body.reserve(bytes.len() + 160);
        self.body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; \
                 filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
            )
            .as_bytes(),
        );
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
        self
    }

    /// The `Content-Type` header's value.
    pub fn content_type(&self) -> String {
        format!("multipart/form-data; boundary={}", self.boundary)
    }

    /// The body, closed.
    pub fn finish(mut self) -> Vec<u8> {
        self.body
            .extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        self.body
    }

    pub(crate) fn post(self, url: impl Into<String>) -> HttpRequest {
        let content_type = self.content_type();
        HttpRequest::post(url, self.finish()).header("Content-Type", content_type)
    }
}

/// A multipart boundary from `random` bytes the app drew (16 are plenty).
pub fn boundary(random: &[u8]) -> String {
    let mut text = String::from("voice-");
    for byte in random {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// A refusal's words, as its service puts them: `error.message`, `detail`
/// (a string, or an object with `message`), `message`, `err_msg` (Deepgram)
/// or `error` as a string. Single-line and at most 400 characters.
pub fn refusal_message(body: &[u8]) -> Option<String> {
    let json: Value = serde_json::from_slice(body).ok()?;
    let found = [
        "/error/message",
        "/detail/message",
        "/detail",
        "/message",
        "/err_msg",
        "/error",
    ]
    .iter()
    .find_map(|pointer| json.pointer(pointer).and_then(Value::as_str))?;
    let cleaned = one_line(found);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// A bounded, single-line slice of an answer without control characters,
/// or `"it gave no reason"` when there is nothing readable.
pub fn error_detail(body: &[u8]) -> String {
    let cleaned = one_line(&String::from_utf8_lossy(body));
    if cleaned.is_empty() {
        "it gave no reason".to_owned()
    } else {
        cleaned
    }
}

/// [`Error::Refused`] for an answer with `status`: the service's own words
/// when it gave them, else what its body says.
pub fn refusal(status: u16, body: &[u8]) -> Error {
    Error::Refused {
        status,
        detail: refusal_message(body).unwrap_or_else(|| error_detail(body)),
    }
}

fn one_line(text: &str) -> String {
    let joined = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut out: String = joined.chars().take(MAX_DETAIL).collect();
    if joined.chars().count() > MAX_DETAIL {
        out.push('…');
    }
    out
}
