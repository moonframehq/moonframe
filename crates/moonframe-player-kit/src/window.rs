//! Which windows an app can show: one main view. Tabs and panes that Simple
//! draws around a window have nobody to draw them here.

use crate::luau::{Token, tokens};

/// Something in the window's `main.luau` an app cannot show.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub line: usize,
    pub message: String,
    pub fix: String,
}

const IN_VIEW: &str = "move it into the window's main view, where `app-workspace` draws tabs and \
                       panes of its own";
const WRITTEN: &str = "write `return mod { tab = { props = { … } }, view = … }` with its tables in \
                       place, so the layout can be read";

/// What Simple would lay out around the window whose `main.luau` this is.
pub fn layout_problems(main: &str) -> Vec<Finding> {
    let all = match tokens(main) {
        Ok(all) => all,
        Err(error) => {
            return vec![Finding {
                line: error.0,
                message: error.to_string(),
                fix: "close it".to_owned(),
            }];
        },
    };
    let mut found = Vec::new();
    let Some(definition) = definition(&all) else {
        found.push(unreadable(
            all.last().map_or(1, |token| token.line),
            "the window",
        ));
        return found;
    };
    let fields = fields(definition, &mut found);
    if !fields.iter().any(|field| field.key == "view") {
        found.push(Finding {
            line: definition.first().map_or(1, |token| token.line),
            message: "the window has no main view".to_owned(),
            fix: "give it a `view`".to_owned(),
        });
    }
    for tab in named(&fields, "tab") {
        for table in tables(tab, &mut found) {
            let fields = self::fields(table, &mut found);
            for props in named(&fields, "props") {
                for table in tables(props, &mut found) {
                    place(table, &mut found);
                }
            }
        }
    }
    found
}

/// What `tab.props` asks of Simple's shell.
fn place(props: &[Token], found: &mut Vec<Finding>) {
    let fields = fields(props, found);
    for field in &fields {
        let finding = |message: &str| Finding {
            line: field.line,
            message: message.to_owned(),
            fix: IN_VIEW.to_owned(),
        };
        let word = match field.value {
            [only] => only.name(),
            _ => None,
        };
        match (field.key, word) {
            ("window", Some("true")) | ("window" | "panes" | "tabs", Some("nil")) => {},
            ("window", Some("false")) => {
                found.push(finding("the window hides its main view"));
            },
            ("window", _) => found.push(unreadable(field.line, "`window`")),
            ("panes" | "tabs", _) => match field.value {
                [open, close] if open.is("{") && close.is("}") => {},
                [open, ..] if open.is("{") => found.push(finding(if field.key == "tabs" {
                    "the window lists tabs beside its main view"
                } else {
                    "the window lists panes beside its main view"
                })),
                _ => found.push(unreadable(field.line, &format!("`{}`", field.key))),
            },
            _ => {},
        }
    }
}

fn unreadable(line: usize, what: &str) -> Finding {
    Finding {
        line,
        message: format!("{what} is laid out by code, which cannot be checked"),
        fix: WRITTEN.to_owned(),
    }
}

/// The table `main.luau` ends by returning: `return mod { … }`, its type
/// arguments and parentheses aside.
fn definition(all: &[Token]) -> Option<&[Token]> {
    let at = all
        .windows(2)
        .rposition(|two| two[0].name() == Some("return") && two[1].name() == Some("mod"))?;
    let rest = &all[at + 2..];
    let open = rest.iter().position(|token| token.is("{"))?;
    let plain = rest[..open].iter().all(|token| {
        token.is("<") || token.is(">") || token.is("(") || token.name() == Some("any")
    });
    plain.then(|| table(&rest[open..])).flatten()
}

/// The table `tokens` start with, braces included.
fn table(tokens: &[Token]) -> Option<&[Token]> {
    if !tokens.first()?.is("{") {
        return None;
    }
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate() {
        if token.is("{") {
            depth += 1;
        } else if token.is("}") {
            depth -= 1;
            if depth == 0 {
                return Some(&tokens[..=at]);
            }
        }
    }
    None
}

struct Field<'a> {
    key: &'a str,
    line: usize,
    value: &'a [Token],
}

fn named<'a>(fields: &'a [Field<'a>], key: &'a str) -> impl Iterator<Item = &'a Field<'a>> {
    fields.iter().filter(move |field| field.key == key)
}

/// The named fields of `table`, braces included. A key written by code could
/// be any of them.
fn fields<'a>(table: &'a [Token], found: &mut Vec<Finding>) -> Vec<Field<'a>> {
    let mut fields = Vec::new();
    let mut depth = 0_usize;
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    for (at, token) in table.iter().enumerate() {
        if ["{", "(", "["].iter().any(|open| token.is(open)) {
            depth += 1;
            if depth == 1 {
                starts.push(at + 1);
            }
        } else if ["}", ")", "]"].iter().any(|close| token.is(close)) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                ends.push(at);
            }
        } else if depth == 1 && (token.is(",") || token.is(";")) {
            ends.push(at);
            starts.push(at + 1);
        }
    }
    for (start, end) in starts.into_iter().zip(ends) {
        let field = &table[start..end];
        let (key, value) = match field {
            [key, equals, value @ ..] if equals.is("=") => (key.name(), value),
            [open, key, close, equals, value @ ..]
                if open.is("[") && close.is("]") && equals.is("=") =>
            {
                (key.text(), value)
            },
            [open, ..] if open.is("[") => (None, field),
            // A positional value, or a statement inside a function.
            _ => continue,
        };
        match key {
            Some(key) => fields.push(Field {
                key,
                line: field[0].line,
                value,
            }),
            None => found.push(unreadable(field[0].line, "a field of the window")),
        }
    }
    fields
}

/// The tables `field` may be: one in place, or those of an `if` expression.
fn tables<'a>(field: &Field<'a>, found: &mut Vec<Finding>) -> Vec<&'a [Token]> {
    let mut tables = Vec::new();
    let mut rest = field.value;
    loop {
        match rest {
            [only] if matches!(only.name(), Some("nil" | "false")) => return tables,
            [only, or, ..]
                if matches!(only.name(), Some("nil" | "false"))
                    && matches!(or.name(), Some("else" | "elseif")) =>
            {
                rest = &rest[1..];
            },
            [word, ..] if matches!(word.name(), Some("if" | "elseif")) => {
                let Some(then) = rest.iter().position(|token| token.name() == Some("then")) else {
                    break;
                };
                rest = &rest[then + 1..];
            },
            [word, ..] if word.name() == Some("else") && !tables.is_empty() => rest = &rest[1..],
            _ => {
                let Some(table) = table(rest) else {
                    break;
                };
                rest = &rest[table.len()..];
                tables.push(table);
                if rest.is_empty() {
                    return tables;
                }
            },
        }
    }
    found.push(unreadable(field.line, &format!("`{}`", field.key)));
    tables
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn messages(source: &str) -> Vec<(usize, String)> {
        let found = layout_problems(source);
        found
            .into_iter()
            .map(|finding| (finding.line, finding.message))
            .collect()
    }

    fn props(props: &str) -> Vec<(usize, String)> {
        messages(&format!(
            "return mod {{\ntab = {{ title = \"A\", props = {props} }},\nview = function() local a, b = 1, 2; return ui.row {{}} end }}"
        ))
    }

    #[test]
    fn one_main_view_is_what_an_app_shows() {
        for fine in [
            "{ chat = \"left\", width = 340 }",
            "{ window = true, tabs = {}, panes = nil }",
            "if STEP == 3 then { chat = \"bottom\" } else { chat = \"right\" }",
            "nil",
        ] {
            assert_eq!(props(fine), [], "{fine}");
        }
        // Tabs inside the view are the window's own.
        let inside = r#"return mod<<any>> { ["view"] = function() return workspace { root = { tabs = { a }, panes = { b }, window = false } } end }"#;
        assert_eq!(messages(inside), []);
    }

    #[test]
    fn tabs_panes_and_a_hidden_view_are_refused() {
        for (layout, says) in [
            ("{ window = false }", "hides its main view"),
            ("{ tabs = { { id = \"a\" } } }", "lists tabs"),
            ("{ [\"panes\"] = { { id = \"a\" } } }", "lists panes"),
            (
                "if A then { chat = \"left\" } else { tabs = { a } }",
                "lists tabs",
            ),
            ("PROPS", "by code"),
            ("if A then { chat = \"left\" } else PROPS", "by code"),
            ("{ tabs = TABS }", "by code"),
            ("{ window = A == 1 }", "by code"),
            ("{ [KEY] = true }", "by code"),
        ] {
            let found = props(layout);
            assert!(
                matches!(found.as_slice(), [(2, message)] if message.contains(says)),
                "{layout}: {found:?}"
            );
        }
    }

    #[test]
    fn a_window_whose_layout_is_out_of_sight_is_refused() {
        for source in [
            "",
            "local w = mod {}\nreturn w",
            "return mod(make())",
            "return mod { tab = {} }",
            "return mod { view = ",
            "\"",
        ] {
            assert_eq!(layout_problems(source).len(), 1, "{source}");
        }
    }

    #[test]
    fn the_examples_simple_ships_fit_in_an_app() {
        let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/simple/examples");
        for example in ["hours", "leads", "run"] {
            let main = format!("{examples}/{example}/window/main.luau");
            let main = std::fs::read_to_string(main).unwrap();
            assert_eq!(layout_problems(&main), [], "{example}");
        }
    }
}
