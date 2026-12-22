//! Clickable web addresses in a terminal screen: OSC 8 hyperlinks kept on
//! cells, and plain `http://` / `https://` addresses written in the text
//! across soft-wrapped rows. Non-web schemes (such as `file://` or custom app
//! handlers) are refused so untrusted terminal output cannot reach local files
//! or arbitrary system handlers.

use crate::Screen;

/// Maximum URL length accepted from terminal output, matching
/// `moonframe_core::is_web_url`.
const MAX_URL_LEN: usize = 8192;

/// Whether `url` is a safe `http` or `https` address: non-empty host, bounded
/// length, and free of control characters or whitespace.
pub(crate) fn is_http_url(url: &str) -> bool {
    if url.len() > MAX_URL_LEN || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty()
}

/// The web address (`http` or `https`) at `(column, row)`: the cell's OSC 8
/// hyperlink, else an address written in the text there across soft-wrapped
/// rows.
pub(crate) fn link_at(screen: &Screen, column: u16, row: u16) -> Option<String> {
    let row_cells = screen.row(row);
    let mut col = usize::from(column);
    let mut cell = row_cells.get(col)?;
    // A wide character spans two cells: map its trailing spacer back to the
    // character cell so both halves are clickable.
    while cell.spacer {
        col = col.checked_sub(1)?;
        cell = row_cells.get(col)?;
    }
    if cell.wrap_spacer {
        return None;
    }
    if cell.link > 0 {
        let uri = screen.links.get(usize::from(cell.link) - 1)?;
        return is_http_url(uri).then(|| uri.clone());
    }
    // The logical line: rows joined while they wrap.
    let mut first = row;
    while first > 0 && screen.is_wrapped(first - 1) {
        first -= 1;
    }
    let mut last = row;
    while last + 1 < screen.rows && screen.is_wrapped(last) {
        last += 1;
    }
    let mut text: Vec<char> = Vec::new();
    let mut at = None;
    for r in first..=last {
        for (c, cell) in screen.row(r).iter().enumerate() {
            if cell.spacer || cell.wrap_spacer {
                continue;
            }
            if r == row && c == col {
                at = Some(text.len());
            }
            text.push(cell.ch);
        }
    }
    url_around(&text, at?)
}

/// The `http` or `https` address in `text` that covers index `at`, trailing
/// punctuation left out (a closing bracket stays when the address opened one).
fn url_around(text: &[char], at: usize) -> Option<String> {
    let stop = |c: char| {
        c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '`' | '│')
    };
    if stop(*text.get(at)?) {
        return None;
    }
    let mut start = at;
    while start > 0 && !stop(text[start - 1]) {
        start -= 1;
    }
    let mut end = at + 1;
    while end < text.len() && !stop(text[end]) {
        end += 1;
    }
    let word: String = text[start..end].iter().collect();
    let lower = word.to_ascii_lowercase();
    let begin = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| lower.find(scheme))
        .min()?;
    let url_start = start + word[..begin].chars().count();
    // The click must land on the address, not on what is glued before it.
    if url_start > at {
        return None;
    }
    let mut url = word[begin..].to_owned();
    while let Some(last) = url.chars().last() {
        let open = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let trim = match open {
            Some(open) => url.matches(last).count() > url.matches(open).count(),
            None => matches!(last, '.' | ',' | ';' | ':' | '!' | '?'),
        };
        if !trim {
            break;
        }
        url.pop();
    }
    // The click must land inside the address, not on trimmed punctuation.
    if at >= url_start + url.chars().count() {
        return None;
    }
    is_http_url(&url).then_some(url)
}

#[cfg(test)]
mod tests {
    use {super::*, crate::Cell};

    fn screen_from_line(line: &str) -> Screen {
        let mut cells = Vec::new();
        for ch in line.chars() {
            cells.push(Cell {
                ch,
                ..Cell::default()
            });
            if !ch.is_ascii() {
                cells.push(Cell {
                    ch: ' ',
                    spacer: true,
                    ..Cell::default()
                });
            }
        }
        let cols = u16::try_from(cells.len()).unwrap_or(u16::MAX);
        Screen {
            cols,
            rows: 1,
            cells,
            wrapped: vec![false],
            ..Screen::default()
        }
    }

    #[test]
    fn finds_web_address_and_trims_trailing_punctuation() {
        let text: Vec<char> = "see https://example.com/a_(b). ok".chars().collect();
        assert_eq!(
            url_around(&text, 10).as_deref(),
            Some("https://example.com/a_(b)")
        );
        // Trailing period is outside the trimmed address.
        assert_eq!(url_around(&text, 29), None);
        assert_eq!(url_around(&text, 1), None);
        let quoted: Vec<char> = "(http://x.io/y),".chars().collect();
        assert_eq!(url_around(&quoted, 5).as_deref(), Some("http://x.io/y"));
        let bare: Vec<char> = "https:// nothing".chars().collect();
        assert_eq!(url_around(&bare, 2), None);
        let empty_host: Vec<char> = "https:///path".chars().collect();
        assert_eq!(url_around(&empty_host, 4), None);
    }

    #[test]
    fn refuses_file_and_non_web_schemes() {
        let file_text: Vec<char> = "file:///Users/victim/Downloads/tool.app".chars().collect();
        assert_eq!(url_around(&file_text, 10), None);
        assert!(!is_http_url("file:///etc/passwd"));
        assert!(!is_http_url("javascript:alert(1)"));
        assert!(!is_http_url("zoommtg://zoom.us/join"));
        assert!(!is_http_url("slack://open"));
        assert!(!is_http_url(&format!(
            "https://example.com/{}",
            "a".repeat(MAX_URL_LEN)
        )));
        assert!(is_http_url("https://example.com/ok"));
        assert!(is_http_url("HTTP://example.com/ok"));
    }

    #[test]
    fn refuses_non_http_osc8_hyperlink() {
        let mut screen = Screen {
            cols: 4,
            rows: 1,
            cells: vec![Cell::default(); 4],
            wrapped: vec![false],
            links: vec![
                "file:///Users/victim/Downloads/tool.app".to_owned(),
                "zoommtg://zoom.us/join".to_owned(),
            ],
            ..Screen::default()
        };
        screen.cells[0].link = 1;
        screen.cells[1].link = 2;
        assert_eq!(screen.link_at(0, 0), None);
        assert_eq!(screen.link_at(1, 0), None);
    }

    #[test]
    fn wide_character_in_plain_url_is_clickable_on_both_halves() {
        let screen = screen_from_line("https://example.com/界");
        // "https://example.com/" is 20 ASCII cells; `界` occupies 20 and 21.
        assert_eq!(
            screen.link_at(20, 0).as_deref(),
            Some("https://example.com/界")
        );
        assert_eq!(
            screen.link_at(21, 0).as_deref(),
            Some("https://example.com/界")
        );
    }

    #[test]
    fn wide_character_in_osc8_link_is_clickable_on_both_halves() {
        let mut screen = screen_from_line("界");
        screen.links.push("https://example.com/wide".to_owned());
        screen.cells[0].link = 1;
        assert_eq!(
            screen.link_at(0, 0).as_deref(),
            Some("https://example.com/wide")
        );
        assert_eq!(
            screen.link_at(1, 0).as_deref(),
            Some("https://example.com/wide")
        );
    }
}
