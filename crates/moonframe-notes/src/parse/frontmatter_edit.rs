//! Lossless frontmatter editing: mutates one YAML property at a time while
//! keeping all untouched keys, comments, blank lines, and quoting byte-for-byte
//! intact. Refuses malformed YAML rather than silently clobbering it.

use {
    super::{
        frontmatter::{Fenced, find, read},
        inline::{Mask, WikiSpan, wikilinks},
    },
    crate::{Error, text},
    serde_json::Value,
    yaml_rust2::YamlLoader,
};

/// Extracts wikilinks from frontmatter tagged with the top-level YAML key
/// (`property`) they belong to, keeping byte offsets relative to `source`.
pub(crate) fn property_links(fenced: &Fenced<'_>) -> Vec<(String, WikiSpan)> {
    let mut out = Vec::new();
    let mut current_key: Option<String> = None;
    let mut offset = fenced.yaml_start;
    for line in fenced.yaml.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\n', '\r']);
        let trimmed = stripped.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if !stripped.starts_with([' ', '\t']) && !is_list_item(stripped) {
                current_key = parse_top_key(stripped).map(|(key, _)| key.to_string());
            }
            if let Some(key) = &current_key {
                let mut found = wikilinks(stripped, &Mask::default());
                for span in &mut found {
                    span.span.start += offset;
                    span.span.end += offset;
                    span.target_span.start += offset;
                    span.target_span.end += offset;
                    out.push((key.clone(), span.clone()));
                }
            }
        }
        offset += line.len();
    }
    out
}

/// Wikilink target names held inside a JSON property value (scalar or array).
pub fn property_link_targets(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match value {
        Value::String(s) => {
            for link in wikilinks(s, &Mask::default()) {
                if !link.target.is_empty() {
                    out.push(link.target);
                }
            }
        },
        Value::Array(items) => {
            for item in items {
                if let Some(s) = item.as_str() {
                    for link in wikilinks(s, &Mask::default()) {
                        if !link.target.is_empty() {
                            out.push(link.target);
                        }
                    }
                }
            }
        },
        _ => {},
    }
    out
}

/// Sets `key` to `value` in `source`'s frontmatter, preserving all other keys
/// and comments byte-for-byte. Creates frontmatter if absent; refuses invalid YAML.
pub fn set_property(source: &str, key: &str, value: &Value) -> Result<String, Error> {
    let out = splice_property(source, key, value)?;
    check_written(source, &out, key, true)?;
    Ok(out)
}

/// Refuses an edit of `key` that leaves frontmatter YAML cannot read, holds
/// `key` or not as `kept` says, or reads any other property differently
/// (a line moved into a neighbour's block scalar, say), so nothing the edit
/// did not mean to change reaches the disk.
fn check_written(before: &str, out: &str, key: &str, kept: bool) -> Result<(), Error> {
    let fenced =
        find(out).ok_or_else(|| Error::Invalid("edited frontmatter is not fenced".to_string()))?;
    validate_yaml(fenced.yaml)?;
    let mut after = read(fenced.yaml);
    if after.contains_key(key) != kept {
        return Err(Error::Invalid(format!(
            "could not {} `{key}` in the frontmatter",
            if kept {
                "set"
            } else {
                "remove"
            }
        )));
    }
    let mut was = find(before)
        .map(|fenced| read(fenced.yaml))
        .unwrap_or_default();
    was.remove(key);
    after.remove(key);
    if was != after {
        return Err(Error::Invalid(format!(
            "editing `{key}` would change other properties"
        )));
    }
    Ok(())
}

fn splice_property(source: &str, key: &str, value: &Value) -> Result<String, Error> {
    validate_key(key)?;
    let nl = newline_of(source);
    let rendered = format_entry(key, value, nl);
    match find(source) {
        Some(fenced) => {
            validate_yaml(fenced.yaml)?;
            if let Some((start, end)) = key_span(fenced.yaml, key) {
                let abs_start = fenced.yaml_start + start;
                let abs_end = fenced.yaml_start + end;
                let mut out = String::with_capacity(source.len() + rendered.len());
                out.push_str(&source[..abs_start]);
                out.push_str(&rendered);
                out.push_str(&source[abs_end..]);
                Ok(out)
            } else {
                let insert_at = fenced.yaml_start + fenced.yaml.len();
                let mut out = String::with_capacity(source.len() + rendered.len() + 2);
                out.push_str(&source[..insert_at]);
                if !fenced.yaml.is_empty() && !fenced.yaml.ends_with('\n') {
                    out.push_str(nl);
                }
                out.push_str(&rendered);
                out.push_str(&source[insert_at..]);
                Ok(out)
            }
        },
        None => Ok(format!("---{nl}{rendered}---{nl}{source}")),
    }
}

/// Removes `key` from `source`'s frontmatter if present. Refuses invalid YAML.
pub fn remove_property(source: &str, key: &str) -> Result<String, Error> {
    validate_key(key)?;
    let Some(fenced) = find(source) else {
        return Ok(source.to_string());
    };
    validate_yaml(fenced.yaml)?;
    let Some((start, end)) = key_span(fenced.yaml, key) else {
        return Ok(source.to_string());
    };
    let abs_start = fenced.yaml_start + start;
    let abs_end = fenced.yaml_start + end;
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..abs_start]);
    out.push_str(&source[abs_end..]);
    check_written(source, &out, key, false)?;
    Ok(out)
}

/// Adds `"[[target]]"` to frontmatter property `key` (creating a list when adding
/// a second entry, or always a list for `tagged` / `related`). Deduplicates by link key.
pub fn add_link_entry(source: &str, key: &str, target: &str) -> Result<String, Error> {
    validate_key(key)?;
    let clean = strip_brackets(target);
    if clean.is_empty() {
        return Err(Error::Invalid("empty link target".to_string()));
    }
    let formatted = format!("[[{clean}]]");
    let wanted = text::key(clean);
    let current = find(source)
        .map(|fenced| {
            validate_yaml(fenced.yaml)?;
            Ok::<_, Error>(read(fenced.yaml).get(key).cloned())
        })
        .transpose()?
        .flatten();

    let next_value = match current {
        None => {
            if key == "tagged" || key == "related" {
                Value::Array(vec![Value::String(formatted)])
            } else {
                Value::String(formatted)
            }
        },
        Some(Value::String(existing)) => {
            if existing_targets(&existing)
                .iter()
                .any(|t| text::key(t) == wanted)
            {
                return Ok(source.to_string());
            }
            Value::Array(vec![Value::String(existing), Value::String(formatted)])
        },
        Some(Value::Array(mut items)) => {
            let present = items.iter().any(|item| {
                item.as_str()
                    .is_some_and(|s| existing_targets(s).iter().any(|t| text::key(t) == wanted))
            });
            if present {
                return Ok(source.to_string());
            }
            items.push(Value::String(formatted));
            Value::Array(items)
        },
        Some(_) => {
            return Err(Error::Invalid(format!(
                "frontmatter property {key:?} is not a link or list of links"
            )));
        },
    };
    set_property(source, key, &next_value)
}

/// Removes `target` from frontmatter property `key`. Removes the key when empty.
pub fn remove_link_entry(source: &str, key: &str, target: &str) -> Result<String, Error> {
    validate_key(key)?;
    let wanted = text::key(strip_brackets(target));
    let Some(fenced) = find(source) else {
        return Ok(source.to_string());
    };
    validate_yaml(fenced.yaml)?;
    let props = read(fenced.yaml);
    let Some(current) = props.get(key) else {
        return Ok(source.to_string());
    };
    match current {
        Value::String(existing) => {
            if existing_targets(existing)
                .iter()
                .any(|t| text::key(t) == wanted)
            {
                remove_property(source, key)
            } else {
                Ok(source.to_string())
            }
        },
        Value::Array(items) => {
            let kept: Vec<Value> = items
                .iter()
                .filter(|item| {
                    !item
                        .as_str()
                        .is_some_and(|s| existing_targets(s).iter().any(|t| text::key(t) == wanted))
                })
                .cloned()
                .collect();
            if kept.len() == items.len() {
                Ok(source.to_string())
            } else if kept.is_empty() {
                remove_property(source, key)
            } else {
                set_property(source, key, &Value::Array(kept))
            }
        },
        _ => Ok(source.to_string()),
    }
}

fn existing_targets(value: &str) -> Vec<String> {
    let links = wikilinks(value, &Mask::default());
    if links.is_empty() {
        vec![value.trim().to_string()]
    } else {
        links.into_iter().map(|link| link.target).collect()
    }
}

fn strip_brackets(target: &str) -> &str {
    let trimmed = target.trim();
    trimmed
        .strip_prefix("[[")
        .and_then(|s| s.strip_suffix("]]"))
        .unwrap_or(trimmed)
        .trim()
}

fn validate_key(key: &str) -> Result<(), Error> {
    let valid = !key.is_empty()
        && key.len() <= 64
        && !key.starts_with([' ', '\t', '-', '#'])
        && !key.chars().any(|c| matches!(c, ':' | '\n' | '\r'));
    if !valid {
        return Err(Error::Invalid(format!("invalid frontmatter key {key:?}")));
    }
    Ok(())
}

fn validate_yaml(yaml: &str) -> Result<(), Error> {
    if yaml.trim().is_empty() {
        return Ok(());
    }
    let docs = YamlLoader::load_from_str(yaml)
        .map_err(|error| Error::Invalid(format!("invalid frontmatter YAML: {error}")))?;
    match docs.first() {
        None | Some(yaml_rust2::Yaml::Hash(_) | yaml_rust2::Yaml::Null) => Ok(()),
        Some(_) => Err(Error::Invalid(
            "frontmatter YAML must be a mapping".to_string(),
        )),
    }
}

/// Byte span of top-level `key` inside `yaml`, including indented continuation lines.
fn key_span(yaml: &str, wanted: &str) -> Option<(usize, usize)> {
    let mut offset = 0;
    // Where the key's line starts, and where the last line of its value ends.
    let mut found: Option<(usize, usize)> = None;
    for line in yaml.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\n', '\r']);
        let comment = stripped.starts_with('#');
        // An unindented `- item` continues the key above it.
        let is_top = !stripped.is_empty()
            && !stripped.starts_with([' ', '\t'])
            && !comment
            && !is_list_item(stripped);
        match &mut found {
            Some((start, end)) => {
                if is_top {
                    return Some((*start, tail_end(yaml, *end, offset)));
                }
                // Comment and blank lines go with the value only if the value
                // goes on after them; else they stay, as the next key's or
                // the end's.
                if !comment && !stripped.trim().is_empty() {
                    *end = offset + line.len();
                }
            },
            None => {
                if is_top && parse_top_key(stripped).is_some_and(|(k, _)| k == wanted) {
                    found = Some((offset, offset + line.len()));
                }
            },
        }
        offset += line.len();
    }
    found.map(|(start, end)| (start, tail_end(yaml, end, yaml.len())))
}

/// Where a value's span ends given the lines between its last value line
/// (`end`) and what comes next (`next`): only blank lines there go with it,
/// so none is left to join the property above; with a comment among them
/// they all stay, around the comment.
fn tail_end(yaml: &str, end: usize, next: usize) -> usize {
    if yaml[end..next].trim().is_empty() {
        next
    } else {
        end
    }
}

/// A YAML block-sequence entry (`- value`), which YAML allows unindented under its key.
fn is_list_item(line: &str) -> bool {
    line == "-" || line.starts_with("- ") || line.starts_with("-\t")
}

fn parse_top_key(line: &str) -> Option<(&str, &str)> {
    let (key, rest) = match line.strip_prefix(['"', '\'']) {
        Some(quoted) => {
            let quote = &line[..1];
            let (key, rest) = quoted.split_once(quote)?;
            (key, rest.strip_prefix(':')?)
        },
        None => line.split_once(':')?,
    };
    let key = key.trim();
    if key.is_empty() || key.starts_with('#') {
        return None;
    }
    if rest.is_empty() || rest.starts_with([' ', '\t']) {
        Some((key, rest.trim()))
    } else {
        None
    }
}

fn format_entry(key: &str, value: &Value, nl: &str) -> String {
    match value {
        Value::Array(items) => {
            let scalars: Vec<String> = items.iter().map(format_scalar).collect();
            format!("{key}: [{}]{nl}", scalars.join(", "))
        },
        _ => format!("{key}: {}{nl}", format_scalar(value)),
    }
}

fn format_scalar(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format_yaml_string(s),
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_string()),
    }
}

fn format_yaml_string(s: &str) -> String {
    let needs_quotes = s.is_empty()
        || s.starts_with([
            ' ', '\t', '[', '{', '!', '&', '*', '#', '?', '|', '>', '%', '@', '`', '\'', '"', '-',
            ':',
        ])
        || s.ends_with([' ', '\t', ':'])
        || s.contains(": ")
        || s.contains(" #")
        || s.contains('\n')
        || s.contains('\r')
        // Flow indicators anywhere: inside `[...]` they end or nest the list.
        || s.contains([',', '[', ']', '{', '}'])
        || matches!(
            s.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off"
        )
        || s.parse::<f64>().is_ok();
    if needs_quotes {
        serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
    } else {
        s.to_string()
    }
}

fn newline_of(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {super::*, serde_json::json};

    #[test]
    fn lossless_property_edits_preserve_comments_and_other_keys() {
        let doc = "---\n# keep this comment\nid: 01JTEST\ntags: [a, b]\n---\nBody.\n";
        let updated = set_property(doc, "type", &json!("project")).unwrap();
        assert!(updated.contains("# keep this comment"));
        assert!(updated.contains("tags: [a, b]"));
        assert!(updated.contains("type: project\n---"));

        let replaced = set_property(&updated, "type", &json!("topic")).unwrap();
        assert!(replaced.contains("type: topic\n---"));
        assert!(!replaced.contains("project"));

        let removed = remove_property(&replaced, "type").unwrap();
        assert_eq!(removed, doc);
    }

    #[test]
    fn flow_indicators_inside_strings_stay_quoted() {
        let doc = "---\nid: 01J\n---\nBody\n";
        let value = json!(["Topic [draft", "a{b", "plain"]);
        let updated = set_property(doc, "aliases", &value).unwrap();
        let fenced = find(&updated).unwrap();
        let props = read(fenced.yaml);
        assert_eq!(props.get("aliases"), Some(&value));
        assert_eq!(props.get("id"), Some(&json!("01J")));
    }

    #[test]
    fn a_comment_inside_a_list_stays_with_it() {
        let doc = "---\nid: 01J\ntags:\n  - a\n# keep\n  - b\n# about other\nother: x\n---\nBody\n";
        let removed = remove_property(doc, "tags").unwrap();
        assert_eq!(
            removed,
            "---\nid: 01J\n# about other\nother: x\n---\nBody\n"
        );
        let replaced = set_property(doc, "tags", &json!(["c"])).unwrap();
        assert_eq!(
            replaced,
            "---\nid: 01J\ntags: [c]\n# about other\nother: x\n---\nBody\n"
        );
        let props = read(find(&replaced).unwrap().yaml);
        assert_eq!(props.get("other"), Some(&json!("x")));

        let trailing = "---\ntags: [a]\n# about other\n\nother: x\n---\nBody\n";
        assert_eq!(
            remove_property(trailing, "tags").unwrap(),
            "---\n# about other\n\nother: x\n---\nBody\n"
        );
        assert_eq!(
            set_property(trailing, "tags", &json!(["b"])).unwrap(),
            "---\ntags: [b]\n# about other\n\nother: x\n---\nBody\n"
        );
        let kept = "---\na: |+\n  hello\nb: x\n\n---\nBody\n";
        let removed = remove_property(kept, "b").unwrap();
        assert_eq!(
            read(find(&removed).unwrap().yaml).get("a"),
            Some(&json!("hello\n"))
        );
        let scalar = "---\nnote: |\n  one\n\n  two\nother: x\n---\nBody\n";
        assert_eq!(
            remove_property(scalar, "note").unwrap(),
            "---\nother: x\n---\nBody\n"
        );
    }

    #[test]
    fn refuses_malformed_yaml() {
        let bad = "---\nkey: [unclosed\n---\nBody\n";
        assert!(set_property(bad, "type", &json!("note")).is_err());
    }

    #[test]
    fn link_entries_add_promote_dedup_and_remove() {
        let doc = "---\nid: 01J\n---\nBody\n";
        let one = add_link_entry(doc, "author", "Alice").unwrap();
        assert!(one.contains("author: \"[[Alice]]\""));

        let dup = add_link_entry(&one, "author", "alice").unwrap();
        assert_eq!(dup, one);

        let two = add_link_entry(&one, "author", "Bob").unwrap();
        assert!(two.contains("author: [\"[[Alice]]\", \"[[Bob]]\"]"));

        let back = remove_link_entry(&two, "author", "Alice").unwrap();
        assert!(back.contains("author: [\"[[Bob]]\"]"));

        let gone = remove_link_entry(&back, "author", "Bob").unwrap();
        assert!(!gone.contains("author:"));
    }

    #[test]
    fn property_links_carry_their_yaml_key() {
        let doc =
            "---\nauthor: \"[[Alice]]\"\nrelated:\n  - \"[[One]]\"\n  - \"[[Two|t]]\"\n---\nBody\n";
        let fenced = find(doc).unwrap();
        let found = property_links(&fenced);
        let pairs: Vec<_> = found
            .iter()
            .map(|(k, w)| (k.as_str(), w.target.as_str()))
            .collect();
        assert_eq!(pairs, vec![
            ("author", "Alice"),
            ("related", "One"),
            ("related", "Two")
        ]);
    }

    #[test]
    fn unindented_lists_and_quoted_keys_edit_whole() {
        let doc = "---\nrelated:\n- \"[[Alice]]\"\n- \"[[Bob]]\"\n\"type\": project\n---\nBody\n";
        let fenced = find(doc).unwrap();
        let keys: Vec<_> = property_links(&fenced)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, vec!["related", "related"]);

        let set = set_property(doc, "related", &Value::String("[[Carol]]".into())).unwrap();
        assert!(!set.contains("Alice") && set.contains("Carol"));
        assert!(validate_yaml(find(&set).unwrap().yaml).is_ok());
        let gone = remove_property(doc, "related").unwrap();
        assert!(!gone.contains("Bob") && gone.contains("project"));

        let typed = set_property(doc, "type", &Value::String("note".into())).unwrap();
        assert_eq!(typed.matches("type").count(), 1);
        assert!(!remove_property(doc, "type").unwrap().contains("type"));
    }
}
