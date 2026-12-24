//! Plain text from a feed's HTML, for titles, excerpts and builds without
//! `ui.html`, and the feed a web page links to.

/// The words of `html`: no tags, scripts or styles, entities decoded, runs of
/// space one space, and blocks on lines of their own.
pub(crate) fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        push_words(&mut out, &rest[..at]);
        let tag = &rest[at..];
        if let Some(comment) = tag.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        // `a < b` is no tag.
        if !tag[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        {
            out.push('<');
            rest = &tag[1..];
            continue;
        }
        let Some(end) = tag.find('>') else {
            rest = "";
            break;
        };
        let name = tag[1..end]
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        rest = &tag[end + 1..];
        if matches!(name.as_str(), "script" | "style") && !tag.starts_with("</") {
            rest = after_closing(rest, &name);
        } else if BLOCKS.contains(&name.as_str()) {
            while out.ends_with(' ') {
                out.pop();
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    push_words(&mut out, rest);
    out.truncate(out.trim_end().len());
    out
}

const BLOCKS: &[&str] = &[
    // keep-sorted start
    "article",
    "blockquote",
    "br",
    "dd",
    "div",
    "dt",
    "figcaption",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
    // keep-sorted end
];

fn after_closing<'a>(html: &'a str, name: &str) -> &'a str {
    let closing = format!("</{name}");
    let mut from = 0;
    while let Some(at) = html[from..].find("</") {
        let at = from + at;
        let found = html.as_bytes().get(at..at + closing.len());
        if found.is_some_and(|found| found.eq_ignore_ascii_case(closing.as_bytes())) {
            return html[at..].find('>').map_or("", |end| &html[at + end + 1..]);
        }
        from = at + 2;
    }
    ""
}

fn push_words(out: &mut String, text: &str) {
    for c in decode(text).chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
    }
}

/// `text` with its entities decoded: the numeric ones, and those feeds use.
pub(crate) fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // The longest name here is short: a stray `&` costs a short look.
        let end = rest.bytes().take(12).position(|b| b == b';');
        match end.and_then(|end| Some((entity(&rest[1..end])?, end))) {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            },
            None => {
                out.push('&');
                rest = &rest[1..];
            },
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| !c.is_control() || c.is_whitespace());
    }
    Some(match name {
        // keep-sorted start
        "amp" => '&',
        "apos" => '\'',
        "copy" => '©',
        "eacute" => 'é',
        "gt" => '>',
        "hellip" => '…',
        "laquo" => '«',
        "ldquo" => '“',
        "lsquo" => '‘',
        "lt" => '<',
        "mdash" => '—',
        "middot" => '·',
        "nbsp" => ' ',
        "ndash" => '–',
        "quot" => '"',
        "raquo" => '»',
        "rdquo" => '”',
        "rsquo" => '’',
        // keep-sorted end
        _ => return None,
    })
}

/// The first `most` characters of `text`, on one line, cut with `…`.
pub(crate) fn line(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text.split_whitespace() {
        if count > 0 {
            out.push(' ');
            count += 1;
        }
        for c in word.chars() {
            if count >= most {
                out.truncate(out.trim_end().len());
                out.push('…');
                return out;
            }
            out.push(c);
            count += 1;
        }
    }
    out
}

/// The address of the feed a page names in a `<link rel="alternate">`, as it
/// is written there.
pub(crate) fn feed_link(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let is_link = rest.as_bytes().get(..5).is_some_and(|name| {
            name[..4].eq_ignore_ascii_case(b"link") && !name[4].is_ascii_alphanumeric()
        });
        if !is_link {
            continue;
        }
        let tag = &rest[4..rest.find('>').unwrap_or(rest.len())];
        let kind = attribute(tag, "type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let rel = attribute(tag, "rel").unwrap_or_default();
        let alternate = rel
            .split_whitespace()
            .any(|rel| rel.eq_ignore_ascii_case("alternate"));
        let feed = [
            "application/rss+xml",
            "application/atom+xml",
            "application/feed+json",
        ]
        .iter()
        .any(|known| kind.starts_with(known));
        if alternate
            && feed
            && let Some(href) = attribute(tag, "href")
        {
            return Some(href);
        }
    }
    None
}

/// The value of the attribute `name` in the inside of a tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let (key, after) = rest.split_at(end);
        let after = after.trim_start();
        let Some(value) = after.strip_prefix('=') else {
            rest = after;
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split_once(quote)?,
            _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(decode(value.trim()));
        }
        rest = after;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_reads_as_its_words() {
        assert_eq!(
            plain("<p>One &amp; two</p>\n<style>p { }</style><p>a < b<br>c&nbsp;&#8217;d</p>"),
            "One & two\na < b\nc ’d"
        );
        assert_eq!(plain("<SCRIPT>if (a</b) {}</script >after"), "after");
        assert_eq!(plain("cut <a href="), "cut");
        assert_eq!(plain("<!-- <p>no</p> -->yes"), "yes");
        assert_eq!(decode("AT&T &bogus; &#0; é&"), "AT&T &bogus; &#0; é&");
    }

    #[test]
    fn a_line_is_cut_at_characters() {
        assert_eq!(line("été  à\nla mer", 5), "été à…");
        assert_eq!(line("short", 5), "short");
    }

    #[test]
    fn a_page_names_its_feed() {
        let page = r#"<head><LINK rel=stylesheet href=/a.css>
            <link rel="alternate" type="text/html" href="/fr">
            <link href='/feed?a=1&amp;b=2' type="application/rss+xml" rel="home alternate"/>"#;
        assert_eq!(feed_link(page).as_deref(), Some("/feed?a=1&b=2"));
        assert_eq!(feed_link("<link rel=alternate"), None);
    }
}
