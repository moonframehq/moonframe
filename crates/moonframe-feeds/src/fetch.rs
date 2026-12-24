//! Fetching feeds. An address comes from whoever wrote it or a page that
//! links to it, so every connection, after a redirect too, is made only to
//! the public internet: the address checked is the one connected to.

use {
    crate::{parse, text},
    std::{fmt, net::IpAddr, time::Duration},
    ureq::{
        Agent, ResponseExt as _,
        config::Config,
        http::Uri,
        unversioned::{
            resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
            transport::{DefaultConnector, NextTimeout},
        },
    },
    url::Url,
};

const TIMEOUT: Duration = Duration::from_secs(20);
/// The largest feed or page read.
const BYTES: u64 = 8 * 1024 * 1024;
const ACCEPT: &str = "application/rss+xml, application/atom+xml, application/feed+json, \
                      application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.5, */*;q=0.1";

/// What a server gave last time, for it to say nothing changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Validators {
    pub(crate) etag: Option<String>,
    pub(crate) modified: Option<String>,
}

pub(crate) enum Answer {
    Same,
    New(parse::Feed, Validators),
}

#[derive(Clone)]
pub(crate) struct Fetcher(Agent);

impl Fetcher {
    pub(crate) fn new() -> Self {
        Self::reaching(moonframe_core::public_address)
    }

    /// One that reaches the addresses `public` says are: tests serve feeds
    /// from this machine.
    pub(crate) fn reaching(public: fn(IpAddr) -> bool) -> Self {
        let config = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .max_redirects(5)
            .http_status_as_error(false)
            .user_agent("Moonframe feeds")
            // A proxy would look names up itself, past the check.
            .proxy(None)
            .build();
        Self(Agent::with_parts(
            config,
            DefaultConnector::default(),
            Public(public),
        ))
    }

    /// Asks a feed already followed for what is new.
    pub(crate) fn again(&self, url: &str, known: &Validators) -> Result<Answer, String> {
        match self.get(url, known)? {
            None => Ok(Answer::Same),
            Some(got) => Ok(Answer::New(
                parse::feed(&got.bytes, &got.url)?,
                got.validators,
            )),
        }
    }

    /// The feed at `address`, or the one the page there links to, with its
    /// own address.
    pub(crate) fn find(&self, address: &str) -> Result<(String, parse::Feed, Validators), String> {
        let first = self.first(address)?;
        let problem = match parse::feed(&first.bytes, &first.url) {
            Ok(feed) => return Ok((first.url, feed, first.validators)),
            Err(problem) => problem,
        };
        let page = String::from_utf8_lossy(&first.bytes);
        let Some(link) = text::feed_link(&page) else {
            tracing::debug!("no feed: {problem}");
            return Err("There is no feed at this address".to_owned());
        };
        let link = Url::parse(&first.url)
            .and_then(|base| base.join(&link))
            .map_err(|_| "The page links to a feed with a broken address".to_owned())?;
        let got = self.first(link.as_str())?;
        let feed = parse::feed(&got.bytes, &got.url)?;
        Ok((got.url, feed, got.validators))
    }

    fn first(&self, url: &str) -> Result<Got, String> {
        self.get(url, &Validators::default())?
            .ok_or_else(|| "The server sent nothing".to_owned())
    }

    fn get(&self, url: &str, known: &Validators) -> Result<Option<Got>, String> {
        let mut request = self.0.get(url).header("Accept", ACCEPT);
        if let Some(etag) = &known.etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(modified) = &known.modified {
            request = request.header("If-Modified-Since", modified);
        }
        let mut response = request.call().map_err(told)?;
        let status = response.status();
        if status == 304 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(format!("The server answered {status}"));
        }
        let header = |name: &str| {
            let value = response.headers().get(name)?.to_str().ok()?;
            (value.len() <= 1024).then(|| value.to_owned())
        };
        let validators = Validators {
            etag: header("etag"),
            modified: header("last-modified"),
        };
        let url = response.get_uri().to_string();
        if !parse::is_web(&url) {
            return Err("The server cannot be reached".to_owned());
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(BYTES)
            .read_to_vec()
            .map_err(told)?;
        Ok(Some(Got {
            url,
            bytes,
            validators,
        }))
    }
}

struct Got {
    /// Where it came from, after redirects.
    url: String,
    bytes: Vec<u8>,
    validators: Validators,
}

fn told(error: ureq::Error) -> String {
    match error {
        ureq::Error::Other(refused) if refused.is::<Refused>() => refused.to_string(),
        ureq::Error::HostNotFound => "No server has this address, or you are offline".to_owned(),
        ureq::Error::Timeout(_) => "The server took too long".to_owned(),
        ureq::Error::BodyExceedsLimit(_) => "The feed is too large".to_owned(),
        // Its words may hold the address, and every mod reads them.
        _ => "The server cannot be reached".to_owned(),
    }
}

/// The address the user typed as one to fetch: `example.com` over https, and
/// `feed:` as browsers hand it.
pub(crate) fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let typed = typed
        .strip_prefix("feed://")
        .or_else(|| typed.strip_prefix("feed:"))
        .unwrap_or(typed);
    let full = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    if typed.is_empty() || !parse::is_web(&full) {
        return Err("This is not a web address".to_owned());
    }
    Url::parse(&full)
        .map(String::from)
        .map_err(|_| "This is not a web address".to_owned())
}

#[derive(Clone, Copy, Debug)]
struct Public(fn(IpAddr) -> bool);

#[derive(Debug)]
struct Refused;

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Feeds are read from the internet only, not from this machine or its network")
    }
}

impl std::error::Error for Refused {}

impl Resolver for Public {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = DefaultResolver::default()
            .resolve(uri, config, timeout)
            .map_err(|error| match error {
                // The system's words for a name nobody has.
                ureq::Error::Io(_) => ureq::Error::HostNotFound,
                error => error,
            })?;
        if found.iter().all(|address| (self.0)(address.ip())) {
            Ok(found)
        } else {
            Err(ureq::Error::Other(Box::new(Refused)))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        assert_eq!(address(" example.com ").unwrap(), "https://example.com/");
        assert_eq!(address("feed://a.org/x").unwrap(), "https://a.org/x");
        assert_eq!(address("feed:http://a.org/x").unwrap(), "http://a.org/x");
        for bad in ["", "file:///etc/passwd", "javascript:alert(1)", "two words"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_error_never_tells_the_address() {
        let uri = "https://a.example/private?token=1".to_owned();
        assert_eq!(
            told(ureq::Error::BadUri(uri)),
            "The server cannot be reached"
        );
    }

    #[test]
    fn this_machine_is_not_reached() {
        let refused = |url: &str| {
            let error = Fetcher::new().find(url).err().unwrap();
            assert!(error.contains("internet only"), "{url}: {error}");
        };
        refused("http://127.0.0.1:9/feed");
        refused("http://[::1]:9/feed");
        refused("http://localhost:9/feed");
        refused("http://169.254.169.254/latest");
    }
}
