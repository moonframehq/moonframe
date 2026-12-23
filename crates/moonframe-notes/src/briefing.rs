//! Briefings (plans/commonplace.md 7.3, VAULT.md section 9): designed
//! reports an agent writes as `briefings/YYYY-MM-DD-<topic>.html`, each with
//! a `.md` companion (`type: briefing`, its sources, the prompt that made
//! it, a summary) that search, backlinks and Obsidian see.
//!
//! The HTML is not a note. The index reads its plain text into its
//! companion's body, so a search for a word of the briefing finds the
//! companion, and the companion's stamp covers both files, so a change to
//! either indexes it again. The HTML is untrusted: it is shown only by
//! `ui.html`, which runs no script and loads nothing from the network.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The folder briefings live in, owned by the agent like `wiki/`.
pub const FOLDER: &str = "briefings/";

/// The largest briefing read, as `ui.html` shows (2 MiB); a larger one is
/// left out of its companion's text.
pub const MAX_HTML: u64 = moonframe_html::MAX_HTML_BYTES as u64;

/// Most characters of a briefing's text indexed with its companion.
const MAX_PLAIN: usize = 256_000;

/// The longest topic in a briefing's file name, in bytes.
const MAX_SLUG: usize = 60;

/// Whether `path` lies under `briefings/`, outside hidden folders.
fn in_folder(path: &str) -> bool {
    path.strip_prefix(FOLDER).is_some_and(|rest| {
        !rest.is_empty()
            && !rest
                .split('/')
                .any(|part| part.is_empty() || part == ".." || part.starts_with('.'))
    })
}

/// `path` with its extension `from` made `to`. Only the lowercase
/// spellings pair, as the agent is told to write them: a pair named the
/// same way on every disk, so the HTML always finds its own companion.
fn swap_extension(path: &str, from: &str, to: &str) -> Option<String> {
    let stem = path.strip_suffix(from)?;
    (in_folder(path) && !stem.ends_with('/')).then(|| format!("{stem}{to}"))
}

/// Whether `path` is a briefing's HTML: `briefings/….html`.
pub fn is_html(path: &str) -> bool {
    swap_extension(path, ".html", ".md").is_some()
}

/// The companion `path` names when its `.html` is spelt in any case. A
/// case-insensitive disk opens `b.HTML` for `b.html`, so whatever guards a
/// briefing (a run's writes, a person's companion) goes by this, not by
/// the pairing's one spelling.
pub fn companion_of_any(path: &str) -> Option<String> {
    let at = path.len().checked_sub(".html".len())?;
    let (stem, extension) = (path.get(..at)?, path.get(at..)?);
    (in_folder(path) && extension.eq_ignore_ascii_case(".html") && !stem.ends_with('/'))
        .then(|| format!("{stem}.md"))
}

/// Whether `path` is a briefing's HTML in any spelling of `.html`.
pub fn is_html_any(path: &str) -> bool {
    companion_of_any(path).is_some()
}

/// The HTML of the briefing whose companion is `path`, when `path` is a
/// note under `briefings/`.
pub fn html_of(path: &str) -> Option<String> {
    swap_extension(path, ".md", ".html")
}

/// The companion note of the briefing `html`.
pub fn companion_of(html: &str) -> Option<String> {
    swap_extension(html, ".html", ".md")
}

/// The note the index keeps `path` under: a note itself, a briefing's HTML
/// its companion, anything else none.
pub fn indexed_path(path: &str) -> Option<String> {
    if crate::is_note(path) {
        Some(path.to_string())
    } else {
        companion_of(path)
    }
}

/// The briefing's HTML beside the companion `path` under `root`, when it is
/// there, a plain file, and no larger than [`MAX_HTML`].
pub(crate) fn html_file(root: &Path, path: &str) -> Option<PathBuf> {
    html_of(path)?;
    beside(&root.join(path))
}

/// The HTML beside the companion file `companion`, as [`html_file`].
pub(crate) fn beside(companion: &Path) -> Option<PathBuf> {
    let file = companion.with_extension("html");
    let meta = fs::symlink_metadata(&file).ok()?;
    (meta.is_file() && meta.len() <= MAX_HTML).then_some(file)
}

/// Adds the text of the briefing beside `companion` (the note `note` was
/// read from) to its body, and its HTML to its hash, so the index finds
/// the briefing's words and sees it change.
pub(crate) fn attach(note: &mut crate::Note, companion: &Path) {
    if html_of(&note.path).is_none() {
        return;
    }
    let Some(html) = beside(companion).and_then(|file| fs::read_to_string(file).ok()) else {
        return;
    };
    let text = plain_text(&html);
    if !text.is_empty() {
        if !note.body.is_empty() {
            note.body.push_str("\n\n");
        }
        note.body.push_str(&text);
    }
    note.hash = crate::digest(&format!("{}\0{html}", note.hash));
}

/// Reads the HTML beside the companion `path`, when there is one.
pub fn read_html(root: &Path, path: &str) -> Option<String> {
    fs::read_to_string(html_file(root, path)?).ok()
}

/// The text of a briefing, as the index keeps it.
pub fn plain_text(html: &str) -> String {
    moonframe_html::html_to_plain_text(html, MAX_PLAIN)
}

/// `topic` as a file name's part: lowercase words of letters and digits,
/// joined by `-`.
pub fn slug(topic: &str) -> String {
    let mut out = String::new();
    for word in topic
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let word = word.to_lowercase();
        if !out.is_empty() && out.len() + 1 + word.len() > MAX_SLUG {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&word);
    }
    if out.len() > MAX_SLUG {
        let mut end = MAX_SLUG;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    if out.is_empty() {
        "briefing".to_string()
    } else {
        out
    }
}

/// Where the briefing on `topic` made on `day` goes, without its extension:
/// `briefings/<day>-<slug>`, with `-2`, `-3`… when one of that name exists.
pub fn base_path(root: &Path, day: &str, topic: &str) -> String {
    let first = format!("{FOLDER}{day}-{}", slug(topic));
    let taken = |base: &str| {
        root.join(format!("{base}.html")).exists() || root.join(format!("{base}.md")).exists()
    };
    let mut base = first.clone();
    let mut n = 2;
    while taken(&base) {
        base = format!("{first}-{n}");
        n += 1;
    }
    base
}

/// What a run left wrong with the briefing file `path` it wrote: an HTML
/// with no companion, a companion with no HTML, or one not `type: briefing`
/// (checked from either file, since a run may change only one).
pub fn problems(root: &Path, path: &str, text: &str) -> Vec<String> {
    if is_html_any(path) && !is_html(path) {
        return vec![format!("{path} is not named `.html`: a briefing's HTML is")];
    }
    if let Some(companion) = companion_of(path) {
        let file = root.join(&companion);
        if !file.is_file() {
            return vec![format!("{path} has no companion note {companion}")];
        }
        return match fs::read_to_string(&file) {
            Ok(text) if !is_briefing(&text) => {
                vec![format!("{companion} is not marked `type: briefing`")]
            },
            _ => Vec::new(),
        };
    }
    let Some(html) = html_of(path) else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if !root.join(&html).is_file() {
        problems.push(format!("{path} has no briefing {html} beside it"));
    }
    if !is_briefing(text) {
        problems.push(format!("{path} is not marked `type: briefing`"));
    }
    problems
}

/// Whether the note `text` says `type: briefing`.
fn is_briefing(text: &str) -> bool {
    crate::parse::properties(text)
        .get("type")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|kind| kind.trim() == "briefing")
}

/// `html` with each `[[Target]]` and `[[Target|text]]` in its text (not in
/// a tag, a comment, a style or a script) made a `note:` link, so a
/// briefing may cite notes the way pages do.
pub fn link_wikilinks(html: &str) -> String {
    // Past the renderer's limits it shows as plain text: nothing to link.
    if !html.contains("[[") || moonframe_html::check_html_limits(html).is_err() {
        return html.to_string();
    }
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html;
    while !rest.is_empty() {
        if rest.starts_with('<') {
            let skip_to = if rest.starts_with("<!--") {
                rest.find("-->").map(|end| end + 3)
            } else if let Some(close) = ["style", "script"]
                .into_iter()
                .find(|name| starts_with_tag(&rest[1..], name))
            {
                find_ignore_case(rest, &format!("</{close}"))
                    .map(|at| rest[at..].find('>').map_or(rest.len(), |end| at + end + 1))
            } else {
                rest.find('>').map(|end| end + 1)
            };
            let end = skip_to.unwrap_or(rest.len());
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        let next = rest.find('<').unwrap_or(rest.len());
        link_text(&rest[..next], &mut out);
        rest = &rest[next..];
    }
    out
}

/// Whether `text` starts with the tag name `name`, in any case.
fn starts_with_tag(text: &str, name: &str) -> bool {
    text.as_bytes()
        .get(..name.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
}

/// Where `needle` (ASCII) first is in `haystack`, in any case.
fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The longest `[[...]]` made a link, in bytes: a note's path and a label.
const MAX_LINK: usize = 512;

/// One run of text between tags, its wikilinks made links. Each `]]` is
/// looked for no further than [`MAX_LINK`] bytes, so a text of many
/// unclosed `[[` stays linear.
fn link_text(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let mut window = after.len().min(MAX_LINK);
        while !after.is_char_boundary(window) {
            window -= 1;
        }
        let inner = after[..window]
            .find("]]")
            .map(|end| &after[..end])
            .filter(|inner| !inner.contains(['[', '\n']));
        let Some(inner) = inner else {
            out.push_str(&rest[..start + 2]);
            rest = after;
            continue;
        };
        let (target, shown) = inner.split_once('|').unwrap_or((inner, inner));
        let target = target.trim();
        if target.is_empty() {
            out.push_str(&rest[..start + 2]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..start]);
        out.push_str("<a href=\"note:");
        out.push_str(&target.replace('"', "&quot;"));
        out.push_str("\">");
        out.push_str(shown.trim());
        out.push_str("</a>");
        rest = &after[inner.len() + 2..];
    }
    out.push_str(rest);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn pairs_briefings_with_their_companions() {
        assert_eq!(
            html_of("briefings/2026-12-22-sleep.md").as_deref(),
            Some("briefings/2026-12-22-sleep.html")
        );
        assert_eq!(
            companion_of("briefings/2026-12-22-sleep.html").as_deref(),
            Some("briefings/2026-12-22-sleep.md")
        );
        assert!(is_html("briefings/2026/x.html"));
        // Other spellings are not a pair: `x.MD` is a note like any other.
        assert!(!is_html("briefings/x.HTML"));
        assert!(html_of("briefings/x.MD").is_none());
        // What guards a briefing still knows it, as the disk may.
        assert!(is_html_any("briefings/x.HTML"));
        assert_eq!(
            companion_of_any("briefings/x.Html").as_deref(),
            Some("briefings/x.md")
        );
        assert!(!is_html_any("notes/x.HTML"));
        assert_eq!(
            indexed_path("briefings/x.MD").as_deref(),
            Some("briefings/x.MD")
        );
        assert!(!is_html("notes/x.html"));
        assert!(!is_html("briefings/.hidden/x.html"));
        assert!(!is_html("briefings/../notes/x.html"));
        assert!(html_of("notes/x.md").is_none());
        assert_eq!(indexed_path("notes/x.md").as_deref(), Some("notes/x.md"));
        assert_eq!(
            indexed_path("briefings/x.html").as_deref(),
            Some("briefings/x.md")
        );
        assert!(indexed_path("raw/assets/a.png").is_none());
    }

    #[test]
    fn slugs_and_unique_paths() {
        assert_eq!(
            slug("Sleep & memory: what we know"),
            "sleep-memory-what-we-know"
        );
        assert_eq!(slug("  ??  "), "briefing");
        assert!(slug(&"word ".repeat(40)).len() <= MAX_SLUG);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(
            base_path(root, "2026-12-22", "Sleep"),
            "briefings/2026-12-22-sleep"
        );
        fs::create_dir_all(root.join("briefings")).unwrap();
        fs::write(root.join("briefings/2026-12-22-sleep.html"), "<p>x</p>").unwrap();
        assert_eq!(
            base_path(root, "2026-12-22", "Sleep"),
            "briefings/2026-12-22-sleep-2"
        );
    }

    #[test]
    fn wikilinks_in_text_become_note_links() {
        let html = "<style>a::before{content:'[[x]]'}</style><p title=\"[[no]]\">See [[Sleep]] and [[wiki/Memory|memory]].</p><!-- [[hidden]] -->";
        let linked = link_wikilinks(html);
        assert!(linked.contains(
            "See <a href=\"note:Sleep\">Sleep</a> and <a href=\"note:wiki/Memory\">memory</a>."
        ));
        assert!(linked.contains("content:'[[x]]'"));
        assert!(linked.contains("title=\"[[no]]\""));
        assert!(linked.contains("<!-- [[hidden]] -->"));
        assert_eq!(link_wikilinks("<p>a [[b</p>"), "<p>a [[b</p>");
        assert!(
            link_wikilinks("<STYLE>[[x]]</Style><p>[[y]]</p>")
                .contains("<STYLE>[[x]]</Style><p><a href=\"note:y\">y</a></p>")
        );
        // Many unclosed links, many styles: linear, done at once.
        let hostile = format!(
            "<p>{}</p>{}",
            "[[[".repeat(300_000),
            "<style>a{}</style>".repeat(20_000)
        );
        let started = std::time::Instant::now();
        let _ = link_wikilinks(&hostile);
        assert!(started.elapsed().as_secs() < 2);
    }

    #[test]
    fn finds_what_a_run_left_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("briefings")).unwrap();
        fs::write(root.join("briefings/a.html"), "<p>a</p>").unwrap();
        assert_eq!(problems(root, "briefings/a.html", "").len(), 1);
        let companion = "---\ntype: briefing\n---\nSummary.\n";
        fs::write(root.join("briefings/a.md"), companion).unwrap();
        assert!(problems(root, "briefings/a.html", "").is_empty());
        assert!(problems(root, "briefings/a.md", companion).is_empty());
        assert_eq!(problems(root, "briefings/a.md", "no frontmatter").len(), 1);
        assert_eq!(problems(root, "briefings/b.md", "x").len(), 2);
        assert!(problems(root, "wiki/a.md", "x").is_empty());
        // An HTML-only change still finds an unmarked companion.
        fs::write(root.join("briefings/a.md"), "no frontmatter").unwrap();
        assert_eq!(problems(root, "briefings/a.html", ""), vec![
            "briefings/a.md is not marked `type: briefing`".to_string()
        ]);
    }
}
