//! Mail as plain text.

/// The most of a message shown or told, in characters.
const LONGEST: usize = 40_000;

/// The start of `text` with its blank lines run together, and whether some
/// was left out.
pub(crate) fn tidy(text: &str) -> (String, bool) {
    let (mut out, mut blank, mut count) = (String::new(), 0, 0);
    for line in text.lines() {
        let line = line.trim_end();
        blank = if line.trim().is_empty() {
            blank + 1
        } else {
            0
        };
        if blank > 1 || (blank == 1 && out.is_empty()) {
            continue;
        }
        for char in line
            .chars()
            .filter(|char| !char.is_control() || *char == '\t')
        {
            if count == LONGEST {
                return (out, true);
            }
            out.push(char);
            count += 1;
        }
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    (out, false)
}

/// The words of an HTML message that came with no text of its own.
pub(crate) fn of_html(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at].replace(['\n', '\r'], " "));
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let Some(end) = rest.find('>') else {
            rest = "";
            break;
        };
        let tag = rest[1..end].to_ascii_lowercase();
        rest = &rest[end + 1..];
        let name = tag
            .split(|char: char| char.is_whitespace() || char == '/')
            .find(|part| !part.is_empty())
            .unwrap_or("");
        match name {
            // Nothing in these is for reading.
            "script" | "style" | "title" if !tag.starts_with('/') => {
                let close = format!("</{name}");
                let from = rest.to_ascii_lowercase().find(&close);
                rest = from.map_or("", |from| &rest[from..]);
            },
            "br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "table" => out.push('\n'),
            "td" => out.push(' '),
            _ => {},
        }
    }
    out.push_str(rest);
    let mut lines = String::new();
    for line in entities(&out).lines() {
        lines.push_str(&line.split_whitespace().collect::<Vec<_>>().join(" "));
        lines.push('\n');
    }
    lines
}

fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| Some((end, entity(&rest[1..end])?)));
        let (end, char) = named.unwrap_or((0, '&'));
        out.push(char);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "apos" => '\'',
        "euro" => '€',
        "gt" => '>',
        "lt" => '<',
        "nbsp" => ' ',
        "quot" => '"',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        },
    })
}

/// `84k`, for a column.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes}b"),
        1_000..1_000_000 => format!("{}k", (bytes + 500) / 1_000),
        _ => format!("{:.1}M", bytes as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_reads_as_its_words() {
        let html = "<html><head><title>No</title><style>p{a:b}</style></head><!-- <b>no</b> -->\
                    <body><p>Bonjour,\nAda</p><p>549&nbsp;&#8364; &amp; more &unknown;</p>a<br/>b</body>";
        let (text, cut) = tidy(&of_html(html));
        assert_eq!(text, "Bonjour, Ada\n\n549 € & more &unknown;\na\nb");
        assert!(!cut);
        // Broken ones end, too.
        for html in ["<", "a <b", "<style>", "<!-- ", "&", "é&é;<é>é"] {
            of_html(html);
        }
    }

    #[test]
    fn a_long_message_is_cut() {
        let (text, cut) = tidy(&"é\n".repeat(LONGEST + 1));
        assert!(cut);
        assert_eq!(text.chars().filter(|char| *char == 'é').count(), LONGEST);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([size(12), size(84_200), size(2_340_000)], [
            "12b", "84k", "2.3M"
        ]);
    }
}
