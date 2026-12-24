//! A feed's bytes to what is kept of it. `feed-rs` reads RSS, Atom and JSON
//! Feed; what it gives is cut to size here.

use {
    crate::text::{decode, line, plain},
    feed_rs::model::{Entry, Link, Text},
};

/// Entries kept of one fetch, the newest.
pub(crate) const MOST: usize = 50;
/// The longest article kept as HTML, in bytes; a longer one is its text.
const HTML: usize = 256 * 1024;
const TITLE: usize = 160;
const EXCERPT: usize = 200;
const NAME: usize = 80;
const LINK: usize = 2048;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Feed {
    pub(crate) title: String,
    pub(crate) site: Option<String>,
    pub(crate) items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub(crate) guid: String,
    pub(crate) title: String,
    pub(crate) author: Option<String>,
    pub(crate) link: Option<String>,
    /// Unix seconds, when the feed says.
    pub(crate) time: Option<i64>,
    pub(crate) excerpt: String,
    pub(crate) html: String,
}

/// Reads the feed at `url`. A parser's panic on a strange one is an error of
/// that feed's.
pub(crate) fn feed(bytes: &[u8], url: &str) -> Result<Feed, String> {
    std::panic::catch_unwind(|| {
        feed_rs::parser::Builder::new()
            .base_uri(Some(url))
            .build()
            .parse(bytes)
    })
    .map_err(|_| "the feed cannot be read".to_owned())?
    .map(|feed| kept(feed, url))
    .map_err(|error| error.to_string())
}

fn kept(feed: feed_rs::model::Feed, url: &str) -> Feed {
    let site = web(&feed.links);
    let title = feed.title.as_ref().map(words).unwrap_or_default();
    let mut items: Vec<Item> = feed.entries.into_iter().map(item).collect();
    // Newest first; those without a date keep the feed's order, at the top.
    items.sort_by_key(|item| std::cmp::Reverse(item.time.unwrap_or(i64::MAX)));
    items.truncate(MOST);
    Feed {
        title: if title.is_empty() {
            host(site.as_deref().unwrap_or(url))
        } else {
            title
        },
        site,
        items,
    }
}

fn item(entry: Entry) -> Item {
    let html = entry
        .content
        .and_then(|content| content.body)
        .filter(|body| !body.trim().is_empty())
        .or_else(|| {
            entry
                .summary
                .as_ref()
                .map(|summary| summary.content.clone())
        })
        .unwrap_or_default();
    let text = plain(&html);
    let excerpt = line(&text, EXCERPT);
    let title = entry.title.as_ref().map(words).unwrap_or_default();
    Item {
        guid: entry.id,
        title: if title.is_empty() {
            line(&text, NAME)
        } else {
            title
        },
        author: entry
            .authors
            .first()
            .map(|author| line(&decode(&author.name), NAME))
            .filter(|name| !name.is_empty()),
        link: web(&entry.links),
        time: entry
            .published
            .or(entry.updated)
            .map(|time| time.timestamp()),
        excerpt,
        html: if html.len() > HTML {
            escaped(&line(&text, HTML / 8))
        } else {
            html
        },
    }
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    format!("<p>{text}</p>")
}

fn words(text: &Text) -> String {
    let words = if text.content_type.subty() == "html" {
        plain(&text.content)
    } else {
        decode(&text.content)
    };
    line(&words, TITLE)
}

/// The page among `links`: the alternate one, on the web.
fn web(links: &[Link]) -> Option<String> {
    let page = |link: &&Link| matches!(link.rel.as_deref(), None | Some("alternate"));
    links
        .iter()
        .find(|link| page(link) && is_web(&link.href))
        .map(|link| link.href.clone())
}

/// Whether `address` may be opened in a browser.
pub(crate) fn is_web(address: &str) -> bool {
    address.len() <= LINK
        && url::Url::parse(address)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

/// The site `address` is on, without a sign-in, path or query: in a feed's own
/// address any of them may be its key, and a feed may give that as its page.
pub(crate) fn origin(address: &str) -> Option<String> {
    let origin = url::Url::parse(address).ok()?.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// The host of `address`, as a person reads it.
pub(crate) fn host(address: &str) -> String {
    url::Url::parse(address)
        .ok()
        .and_then(|url| Some(url.host_str()?.trim_start_matches("www.").to_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const URL: &str = "https://www.example.com/feed.xml";

    #[test]
    fn rss_and_atom_read_the_same() {
        let rss = br#"<?xml version="1.0"?><rss version="2.0"
            xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
            <title>Field &amp;amp; Notes</title><link>https://example.com</link>
            <item><title>Old</title><guid>1</guid><link>javascript:alert(1)</link>
              <pubDate>Mon, 21 Dec 2026 10:00:00 GMT</pubDate><description>Short</description></item>
            <item><title>New</title><guid>2</guid><link>https://example.com/2</link>
              <pubDate>Tue, 22 Dec 2026 10:00:00 GMT</pubDate><description>Short</description>
              <content:encoded><![CDATA[<p>Whole <b>text</b></p>]]></content:encoded></item>
            </channel></rss>"#;
        let read = feed(rss, URL).unwrap();
        assert_eq!(read.title, "Field & Notes");
        assert_eq!(read.items[0].title, "New", "newest first");
        assert_eq!(read.items[0].excerpt, "Whole text");
        assert_eq!(read.items[0].html, "<p>Whole <b>text</b></p>");
        assert_eq!(read.items[1].link, None, "not a web address");

        let atom = br#"<feed xmlns="http://www.w3.org/2005/Atom"><id>a</id>
            <link rel="self" href="https://example.com/feed"/>
            <link href="https://example.com/"/>
            <entry><id>x</id><title type="html">A &lt;i&gt;b&lt;/i&gt;</title>
            <updated>2026-12-22T10:00:00Z</updated><author><name>Ada</name></author>
            <summary>S</summary></entry></feed>"#;
        let read = feed(atom, URL).unwrap();
        assert_eq!(
            read.title, "example.com",
            "one without a title goes by its host"
        );
        assert_eq!(read.site.as_deref(), Some("https://example.com/"));
        assert_eq!(read.items[0].title, "A b");
        assert_eq!(read.items[0].author.as_deref(), Some("Ada"));
    }

    #[test]
    fn a_long_feed_keeps_its_newest_and_a_page_is_no_feed() {
        let items: String = (0..MOST + 5)
            .map(|n| format!("<item><guid>{n}</guid><title>{n}</title></item>"))
            .collect();
        let rss = format!("<rss version=\"2.0\"><channel><title>T</title>{items}</channel></rss>");
        let read = feed(rss.as_bytes(), URL).unwrap();
        assert_eq!(read.items.len(), MOST);
        assert_eq!(read.items[0].guid, "0", "without dates, the feed's order");
        assert!(feed(b"<html><body>Hi</body></html>", URL).is_err());
        assert!(feed(b"", URL).is_err());
    }
}
