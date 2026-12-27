//! Components a window has not needed yet. An app has hundreds of them and
//! shows a fraction, so at launch the others wait as text: what one brings
//! to a window that does not `use` it is its `styles`, and those load as a
//! view first draws a class they are for.

use {
    super::Library,
    std::{
        collections::{BTreeSet, HashMap},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// Which components wait, by the classes they style. Two are always equal:
/// it says how far a stylesheet's components are loaded, not what it is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Later(Option<Arc<Waiting>>);

impl PartialEq for Later {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Default)]
struct Waiting {
    classes: HashMap<String, Class>,
    /// Whether `drawn` has any, to look without the lock.
    any: AtomicBool,
    drawn: Mutex<BTreeSet<String>>,
}

#[derive(Debug, Default)]
struct Class {
    asked: AtomicBool,
    components: Vec<String>,
}

impl Later {
    pub(crate) const NONE: Self = Self(None);

    /// A view draws an element with `classes`: what styles them is needed.
    pub(crate) fn draw(&self, classes: &[String]) {
        let Some(waiting) = &self.0 else {
            return;
        };
        for class in classes {
            let Some(class) = waiting.classes.get(class) else {
                continue;
            };
            if class.asked.swap(true, Ordering::Relaxed) {
                continue;
            }
            if let Ok(mut drawn) = waiting.drawn.lock() {
                drawn.extend(class.components.iter().cloned());
                waiting.any.store(true, Ordering::Release);
            }
        }
    }

    /// Which components wait for one of these classes to be drawn.
    #[cfg(test)]
    pub(crate) fn classes(&self) -> std::collections::BTreeMap<&str, &[String]> {
        let classes = self.0.iter().flat_map(|waiting| &waiting.classes);
        classes
            .map(|(name, class)| (name.as_str(), class.components.as_slice()))
            .collect()
    }

    /// The components needed since the last call.
    pub(crate) fn take(&self) -> Option<BTreeSet<String>> {
        let waiting = self.0.as_ref()?;
        if !waiting.any.swap(false, Ordering::Acquire) {
            return None;
        }
        let mut drawn = waiting.drawn.lock().ok()?;
        Some(std::mem::take(&mut *drawn))
    }
}

/// Splits `library` into the components a window that runs `sources` loads
/// at once and those that can wait: not reached by a `use` in any of them,
/// no kind of tab, and styling only classes that can be told from the text.
pub(crate) fn split<'a>(
    library: &Library,
    sources: impl Iterator<Item = &'a str>,
) -> (Vec<String>, Later) {
    let mut used = BTreeSet::new();
    let mut queue: Vec<&str> = sources.flat_map(uses).collect();
    while let Some(name) = queue.pop() {
        let Some((_, text)) = library.loaded_source(name) else {
            continue;
        };
        if used.insert(name.to_owned()) {
            queue.extend(uses(text));
        }
    }
    let mut now = Vec::new();
    let mut classes: HashMap<String, Class> = HashMap::new();
    for name in library.names() {
        let waits = (!used.contains(name))
            .then(|| library.loaded_source(name))
            .flatten()
            .filter(|(_, text)| !sets(text, "tab"))
            .and_then(|(_, text)| styled(text));
        let Some(styled) = waits else {
            now.push(name.clone());
            continue;
        };
        for class in styled {
            let class = classes.entry(class).or_default();
            class.components.push(name.clone());
        }
    }
    let waiting = Waiting {
        classes,
        ..Waiting::default()
    };
    (now, Later(Some(Arc::new(waiting))))
}

/// The names `text` passes to `use` as they stand: `use "card"`,
/// `use("card")`. One it computes is found when it runs.
fn uses(text: &str) -> impl Iterator<Item = &str> {
    words(text, "use").filter_map(|rest| {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest[1..].split(quote).next()
    })
}

/// What follows each `word` in `text` that is not part of a longer one.
fn words<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).filter_map(move |(at, _)| {
        let rest = &text[at + word.len()..];
        (!text[..at].ends_with(part) && !rest.starts_with(part)).then_some(rest)
    })
}

/// Whether what precedes `rest` ends a string, as in `["styles"]` and
/// `[ [=[styles]=] ]`: a field's name, maybe.
fn in_quotes(rest: &str) -> bool {
    rest.starts_with(['"', '\''])
        || (rest.strip_prefix(']')).is_some_and(|rest| rest.starts_with([']', '=']))
}

/// Whether `text` may set the field `key`: `key =`, or its name in quotes.
fn sets(text: &str, key: &str) -> bool {
    words(text, key).any(|rest| {
        // Past a comment it cannot read, it may.
        blank(rest)
            .is_none_or(|rest| in_quotes(rest) || rest.starts_with('=') && !rest.starts_with("=="))
    })
}

/// The classes the component `text` styles; `None` when it takes running it
/// to tell, or when it styles an element, which any view may draw.
fn styled(text: &str) -> Option<BTreeSet<String>> {
    let mut classes = BTreeSet::new();
    for rest in words(text, "styles") {
        let rest = blank(rest)?;
        if in_quotes(rest) {
            return None;
        }
        let Some(value) = rest.strip_prefix('=').filter(|rest| !rest.starts_with('=')) else {
            continue;
        };
        for selector in keys(blank(value)?.strip_prefix('{')?)? {
            // `.card`, `.card:hover`, `.card:hover .title`: what it changes
            // comes last.
            let changed = selector.split_whitespace().next_back()?;
            let class = changed.split(':').next()?.strip_prefix('.')?;
            classes.insert(class.to_owned());
        }
    }
    Some(classes)
}

/// The keys of the table whose text follows its `{`; `None` unless each is
/// written out as `["key"]` or `key` before a table.
fn keys(mut text: &str) -> Option<Vec<&str>> {
    let mut keys = Vec::new();
    loop {
        text = blank(text)?;
        if text.starts_with('}') {
            return Some(keys);
        }
        let key;
        if let Some(rest) = text.strip_prefix('[') {
            let rest = blank(rest)?;
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let end = rest[1..].find(quote)? + 1;
            key = &rest[1..end];
            if key.contains('\\') {
                return None;
            }
            text = blank(&rest[end + 1..])?.strip_prefix(']')?;
        } else {
            let end = text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')?;
            key = &text[..end];
            text = &text[end..];
        }
        text = blank(blank(text)?.strip_prefix('=')?)?.strip_prefix('{')?;
        keys.push(key);
        text = blank(past_table(text)?)?;
        text = match text.strip_prefix([',', ';']) {
            Some(rest) => rest,
            None if text.starts_with('}') => text,
            None => return None,
        };
    }
}

/// `text` past its space and line comments; `None` at a block comment.
fn blank(mut text: &str) -> Option<&str> {
    loop {
        text = text.trim_start();
        let Some(comment) = text.strip_prefix("--") else {
            return Some(text);
        };
        if comment.starts_with('[') {
            return None;
        }
        text = comment.split_once('\n')?.1;
    }
}

/// What follows the `}` of the table whose text follows its `{`.
fn past_table(mut text: &str) -> Option<&str> {
    let mut depth = 1;
    loop {
        let at = text.find(['{', '}', '"', '\'', '`', '[', '-'])?;
        let found = text[at..].chars().next()?;
        let rest = &text[at + 1..];
        text = match found {
            '{' => {
                depth += 1;
                rest
            },
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest);
                }
                rest
            },
            '-' if rest.starts_with('-') => blank(&text[at..])?,
            '[' if rest.starts_with(['[', '=']) => return None,
            '"' | '\'' | '`' => {
                let end = rest.find(found)?;
                if rest[..end].contains('\\') {
                    return None;
                }
                &rest[end + 1..]
            },
            _ => rest,
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{sets, styled, uses};

    fn classes(text: &str) -> Option<Vec<String>> {
        styled(text).map(|classes| classes.into_iter().collect())
    }

    #[test]
    fn a_table_written_out_names_the_classes_it_changes() {
        let text = r#"
return component {
	title = "Card",
	styles = {
		-- Its { frame }.
		[".card"] = { radius = 8, border = { color = "border" } },
		['.card:hover'] = { background = "a}b" }, -- }
		[".card:hover .card-title"] = { opacity = 1 - 0.5 };
	},
	build = function(props) return ui.row {} end,
}"#;
        assert_eq!(classes(text).unwrap(), ["card", "card-title"]);
        assert_eq!(classes("return component { build = f }").unwrap(), [""; 0]);
        assert_eq!(classes("styles = {}").unwrap(), [""; 0]);
        assert_eq!(
            classes("styles -- card rules\n = -- all\n { ['.notice'] = { radius = 8 } }").unwrap(),
            ["notice"]
        );
        // Mentioned, not set.
        assert_eq!(
            classes("-- its styles\nif a.styles == b then").unwrap(),
            [""; 0]
        );
    }

    #[test]
    fn what_only_running_it_tells_does_not_wait() {
        for text in [
            "styles = shared",
            "styles --[[ rules ]] = { ['.a'] = {} }",
            "styles = merge({ ['.a'] = {} })",
            "styles = { ['.a' .. tone] = {} }",
            "styles = { [key] = {} }",
            "styles = { ['.a'] = base }",
            "styles = { row = {} }",
            "styles = { ['row:hover'] = {} }",
            "styles = { ['.a'] = { x = [[ } ]] } }",
            "styles = { --[[ ]] ['.a'] = {} }",
            "definition['styles'] = {}",
            "{ [ [[styles]] ] = { ['.a'] = {} } }",
            "{ [ [=[styles]=] ] = { ['.a'] = {} } }",
            "styles = { ['.a'] = {}",
        ] {
            assert_eq!(classes(text), None, "{text}");
        }
    }

    #[test]
    fn a_use_is_found_however_it_is_called() {
        let text = "local a = use \"a-b\"\nlocal b = use('c')\nlocal reuse = reuse 'd' use(name)";
        assert_eq!(uses(text).collect::<Vec<_>>(), ["a-b", "c"]);
        assert!(sets("tab = {", "tab") && sets("t[\"tab\"]", "tab"));
        assert!(sets("tab -- left\n = {", "tab") && sets("tab --[[ left ]] = {", "tab"));
        assert!(sets("[ [[tab]] ] = {", "tab") && sets("[ [=[tab]=] ] = {", "tab"));
        assert!(!sets("tabs = {", "tab") && !sets("if tab == 1", "tab"));
    }
}
