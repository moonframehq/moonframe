//! A feed's bytes to what is kept of it. `feed-rs` reads RSS, Atom and JSON
//! Feed; what it gives is cut to size here.

use {
    crate::text::{as_html, decode, line, plain, whole_links},
    feed_rs::model::{Entry, FeedType, Link, Text},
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
    .map_err(|_| UNREADABLE.to_owned())?
    .map(|feed| kept(feed, url))
    .map_err(|error| {
        // Its words may quote the feed, and every mod reads why one failed.
        tracing::debug!("a feed cannot be read: {error}");
        UNREADABLE.to_owned()
    })
}

const UNREADABLE: &str = "What the server sent is not a feed";

fn time(entry: &Entry) -> Option<i64> {
    let time = entry.published.or(entry.updated)?;
    Some(time.timestamp())
}

fn kept(feed: feed_rs::model::Feed, url: &str) -> Feed {
    let reading = Reading {
        rss: !matches!(feed.feed_type, FeedType::Atom | FeedType::JSON),
        // Without what may be a key in the feed's own address.
        base: url::Url::parse(url).ok().map(|mut base| {
            base.set_query(None);
            base.set_fragment(None);
            let _ = base.set_username("");
            let _ = base.set_password(None);
            base
        }),
    };
    let site = web(&feed.links);
    let title = feed
        .title
        .as_ref()
        .map(|title| reading.words(title))
        .unwrap_or_default();
    let mut entries = feed.entries;
    // An id is kept whole, as it tells an entry apart: one past all reason goes.
    entries.retain(|entry| entry.id.len() <= LINK);
    // Newest first; those without a date keep the feed's order, at the top.
    // Cut before any is read, so a feed of a million costs no more.
    entries.sort_by_key(|entry| std::cmp::Reverse(time(entry).unwrap_or(i64::MAX)));
    entries.truncate(MOST);
    let items = entries
        .into_iter()
        .map(|entry| item(entry, &reading))
        .collect();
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

/// How a feed's texts are written, and where its relative links start.
struct Reading {
    /// RSS says nothing of a text's kind: a description is HTML, and a title
    /// may hold entities. Atom and JSON Feed say which are plain, to the letter.
    rss: bool,
    base: Option<url::Url>,
}

impl Reading {
    fn html(&self, body: &str, plain: bool) -> String {
        if plain && !self.rss {
            as_html(body)
        } else {
            body.to_owned()
        }
    }

    fn words(&self, text: &Text) -> String {
        let words = if text.content_type.subty() != "plain" {
            plain(&text.content)
        } else if self.rss {
            decode(&text.content)
        } else {
            text.content.clone()
        };
        line(&words, TITLE)
    }
}

fn item(entry: Entry, reading: &Reading) -> Item {
    let time = time(&entry);
    let html = entry
        .content
        .as_ref()
        .and_then(|content| {
            let body = content.body.as_deref()?;
            Some(reading.html(body, content.content_type.subty() == "plain"))
        })
        .filter(|body| !body.trim().is_empty())
        .or_else(|| {
            let summary = entry.summary.as_ref()?;
            Some(reading.html(&summary.content, summary.content_type.subty() == "plain"))
        })
        .unwrap_or_default();
    // An entry may set a base of its own.
    let base = reading.base.as_ref().map(|base| {
        let own = entry.base.as_deref().filter(|own| own.len() <= LINK);
        own.and_then(|own| base.join(own).ok())
            .unwrap_or_else(|| base.clone())
    });
    let html = match &base {
        // A longer one is shown as its text, below.
        Some(base) if html.len() <= HTML => whole_links(&html, base, LINK, HTML / 4),
        _ => html,
    };
    let text = plain(&html);
    let excerpt = line(&text, EXCERPT);
    let title = entry
        .title
        .as_ref()
        .map(|title| reading.words(title))
        .unwrap_or_default();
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
        time,
        excerpt,
        html: if html.len() > HTML {
            as_html(&line(&text, HTML / 8))
        } else {
            html
        },
    }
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
    fn plain_bodies_keep_their_words_and_links_go_somewhere() {
        let json = br#"{ "version": "https://jsonfeed.org/version/1.1", "title": "A &amp; B",
            "items": [{ "id": "1", "content_text": "Use <name> &amp; go\n\nThen" },
                      { "id": "2", "content_html": "<a href=\"/s\">s</a>" }] }"#;
        let read = feed(json, "https://ada:pw@a.example/f.json?key=1").unwrap();
        assert_eq!(read.title, "A &amp; B");
        assert_eq!(read.items[0].excerpt, "Use <name> &amp; go Then");
        assert_eq!(
            read.items[0].html,
            "<p>Use &lt;name&gt; &amp;amp; go</p><p>Then</p>"
        );
        assert_eq!(read.items[1].html, r#"<a href="https://a.example/s">s</a>"#);

        let atom = br#"<feed xmlns="http://www.w3.org/2005/Atom"><id>a</id><title>T</title>
            <entry><id>x</id><title type="text">x &lt;T&gt;</title>
            <content type="html" xml:base="/blog/">&lt;a href="next"&gt;n&lt;/a&gt;</content></entry></feed>"#;
        let read = feed(atom, URL).unwrap();
        assert_eq!(read.items[0].title, "x <T>");
        assert_eq!(
            read.items[0].html,
            r#"<a href="https://www.example.com/blog/next">n</a>"#
        );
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
        let secret = feed(b"<rss version=\"2.0\"><channel><a href=secret></b>", URL);
        assert!(!format!("{secret:?}").contains("secret"));
        assert!(feed(b"<html><body>Hi</body></html>", URL).is_err());
        assert!(feed(b"", URL).is_err());
    }
}
