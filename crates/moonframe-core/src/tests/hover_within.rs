//! `.row:hover .pencil`: what changes inside a hovered ancestor.

use super::*;

const STYLE: &str = r#"return style {
  rules = {
    [".pencil"] = { opacity = 0 },
    [".speaker:hover .pencil"] = { opacity = 1 },
    ["row:hover  .pencil"] = { color = "accent" },
  },
}"#;

const VIEW: &str = "return mod { view = function()
  return ui.row { class = 'speaker', ui.text 'Ada', ui.icon { 'pencil', class = 'pencil' } }
end }";

#[test]
fn a_hovered_ancestor_changes_what_is_inside_it() {
    let dir = app(&[("names", VIEW)]);
    write(dir.path(), "style.luau", STYLE);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.style_error().is_none(),
        "{:?}",
        workspace.style_error()
    );
    let sheet = workspace.stylesheet();
    let look = |class: &str| crate::Look {
        class: vec![class.to_owned()],
        ..crate::Look::default()
    };
    let local = Rules::default();

    // The pencil rests hidden, and shows while a speaker around it is
    // hovered; a hovered row tints it.
    let pencil = sheet.resolve(Part::Icon, &look("pencil"), false, &local);
    assert_eq!(pencil.base.opacity, Some(0.0));
    assert_eq!(pencil.group, None);
    assert_eq!(pencil.within_hover.len(), 2, "{:?}", pencil.within_hover);
    assert_eq!(
        pencil
            .within_hover
            .iter()
            .map(|(at, _)| at.as_str())
            .collect::<Vec<_>>(),
        vec!["row", ".speaker"],
        "element ancestors stay ordered before class ancestors"
    );
    let shown = |name: &str| {
        pencil
            .within_hover
            .iter()
            .find(|(at, _)| at == name)
            .map(|(_, style)| style.clone())
            .unwrap_or_default()
    };
    assert_eq!(shown(".speaker").opacity, Some(1.0));
    assert!(shown("row").color.is_some());
    assert!(pencil.hover.opacity.is_none(), "its own hover is untouched");

    // The ancestors answer to the names the rules give them.
    let speaker = sheet.resolve(Part::Row, &look("speaker"), false, &local);
    assert_eq!(speaker.group.as_deref(), Some(".speaker"));
    assert!(speaker.within_hover.is_empty());
    let other = sheet.resolve(Part::Text, &look("name"), false, &local);
    assert_eq!((other.group, other.within_hover.len()), (None, 0));

    // A disabled element shows nothing on hover.
    let disabled = sheet.resolve_in(
        Part::Icon,
        &look("pencil"),
        crate::States {
            disabled: true,
            ..crate::States::default()
        },
        &local,
    );
    assert!(disabled.within_hover.is_empty());
}

#[test]
fn a_mods_own_styles_can_name_a_hovered_ancestor() {
    let mods = "return mod {
      styles = { ['.speaker:hover .pencil'] = { opacity = 1 } },
      view = function() return ui.text 'x' end,
    }";
    let dir = app(&[("names", mods)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
}

#[test]
fn a_hovered_ancestor_selector_is_checked() {
    for (selector, expected) in [
        (
            ".speaker .pencil",
            "before a space comes a hovered ancestor",
        ),
        (
            ".speaker:selected .pencil",
            "before a space comes a hovered ancestor",
        ),
        (".a:hover .b:hover", "with no state"),
        (
            ".a:hover .b:hover .c",
            "before a space comes a hovered ancestor",
        ),
        (".a:hover .b .c", "before a space comes a hovered ancestor"),
        (".a:hover pencil", "`pencil` is not an element"),
    ] {
        let dir = app(&[]);
        write(
            dir.path(),
            "style.luau",
            &format!("return style {{ rules = {{ ['{selector}'] = {{ opacity = 1 }} }} }}"),
        );
        let workspace = Workspace::open(dir.path(), false);
        let error = workspace.style_error().map(ToString::to_string);
        assert!(
            error
                .as_deref()
                .is_some_and(|error| error.contains(expected)),
            "{selector}: {error:?}"
        );
    }
}

#[test]
fn hovered_ancestor_rules_layer_across_sources_and_classes() {
    let mod_source = r#"return mod {
      styles = {
        [".speaker:hover icon"] = { opacity = 0.5 },
        [".speaker:hover .pencil"] = { opacity = 1, color = "muted" },
        ["row:hover .pencil"] = { background = "card" },
      },
      view = function() return ui.icon { "pencil", class = "pencil" } end,
    }"#;
    let sheet_source = r#"return style {
      rules = {
        [".speaker:hover .pencil"] = { color = "accent" },
      },
    }"#;
    let dir = app(&[("names", mod_source)]);
    write(dir.path(), "style.luau", sheet_source);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.style_error().is_none(),
        "{:?}",
        workspace.style_error()
    );
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    let sheet = workspace.stylesheet();
    let local = workspace.slot("names").expect("mod slot").rules();
    let look = crate::Look {
        class: vec!["pencil".to_owned()],
        ..crate::Look::default()
    };
    let resolved = sheet.resolve(Part::Icon, &look, false, local);
    assert_eq!(
        resolved.within_hover.len(),
        2,
        "shared ancestors merge rather than duplicate: {:?}",
        resolved.within_hover
    );
    let at = |name: &str| {
        resolved
            .within_hover
            .iter()
            .find(|(ancestor, _)| ancestor == name)
            .map(|(_, style)| style.clone())
            .expect("ancestor present")
    };
    let speaker = at(".speaker");
    assert_eq!(speaker.opacity, Some(1.0));
    assert_eq!(
        speaker.color.map(|color| color.paint),
        Some(Paint::Token(Token::Accent)),
        "stylesheet outranks mod on the same ancestor"
    );
    assert!(at("row").background.is_some());
}

#[test]
fn rules_and_hovered_ancestors_are_capped() {
    use crate::style::{MAX_RULES, MAX_WITHIN_PER_BASE};

    let within_table = |count: usize| {
        let entries = (0..count)
            .map(|index| format!("['.a{index}:hover .pencil'] = {{ opacity = 1 }}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{{ {entries} }}")
    };

    // Exactly at the per-base hovered-ancestor cap succeeds.
    let at_cap = format!(
        "return mod {{ styles = {}, view = function() return ui.text 'ok' end }}",
        within_table(MAX_WITHIN_PER_BASE)
    );
    let dir = app(&[("names", &at_cap)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // One past the per-base hovered-ancestor cap is refused for a mod.
    let over_within = format!(
        "return mod {{ styles = {}, view = function() return ui.text 'no' end }}",
        within_table(MAX_WITHIN_PER_BASE + 1)
    );
    let dir = app(&[("names", &over_within)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().iter().any(|(_, error)| {
            let text = error.to_string();
            text.contains(&MAX_WITHIN_PER_BASE.to_string()) && text.contains("hovered-ancestor")
        }),
        "{:?}",
        workspace.problems()
    );

    // The same cap applies to app stylesheets.
    let dir = app(&[]);
    write(
        dir.path(),
        "style.luau",
        &format!(
            "return style {{ rules = {} }}",
            within_table(MAX_WITHIN_PER_BASE + 1)
        ),
    );
    let workspace = Workspace::open(dir.path(), false);
    let error = workspace.style_error().map(ToString::to_string);
    assert!(
        error.as_deref().is_some_and(|text| {
            text.contains(&MAX_WITHIN_PER_BASE.to_string()) && text.contains("hovered-ancestor")
        }),
        "{error:?}"
    );

    // Total rules in a single mod styles table are also capped.
    let over_rules = (0..=MAX_RULES)
        .map(|index| format!("['.c{index}'] = {{ opacity = 1 }}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mod_source = format!(
        "return mod {{ styles = {{ {over_rules} }}, view = function() return ui.text 'no' end }}"
    );
    let dir = app(&[("names", &mod_source)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace
            .problems()
            .iter()
            .any(|(_, error)| error.to_string().contains(&MAX_RULES.to_string())),
        "{:?}",
        workspace.problems()
    );
}

#[test]
fn many_hovered_ancestors_resolve_without_quadratic_work() {
    let mut local = Rules::default();
    let mut sheet = crate::Stylesheet::default();
    let count = 2_000usize;
    let mod_style = crate::Style {
        opacity: Some(0.5),
        ..crate::Style::default()
    };
    let sheet_style = crate::Style {
        opacity: Some(1.0),
        ..crate::Style::default()
    };
    for index in 0..count {
        local.insert(
            format!(".a{index}:hover .pencil")
                .parse()
                .expect("valid selector"),
            mod_style.clone(),
        );
    }
    // Half overlap with `local`, half are new, exercising both fast-path and
    // indexed multi-layer merge in `resolve_in`.
    for index in (count / 2)..(count + count / 2) {
        sheet.rules.insert(
            format!(".a{index}:hover .pencil")
                .parse()
                .expect("valid selector"),
            sheet_style.clone(),
        );
    }

    let look = crate::Look {
        class: vec!["pencil".to_owned()],
        ..crate::Look::default()
    };

    let single = crate::Stylesheet::default().resolve(Part::Icon, &look, false, &local);
    assert_eq!(single.within_hover.len(), count);

    let merged = sheet.resolve(Part::Icon, &look, false, &local);
    assert_eq!(merged.within_hover.len(), count + count / 2);
    let by_name: std::collections::HashMap<&str, &crate::Style> = merged
        .within_hover
        .iter()
        .map(|(name, style)| (name.as_str(), style))
        .collect();
    assert_eq!(by_name.len(), count + count / 2, "no duplicate ancestors");
    assert_eq!(by_name[".a0"].opacity, Some(0.5));
    assert_eq!(
        by_name[&format!(".a{}", count / 2).as_str()].opacity,
        Some(1.0),
        "stylesheet layers over mod"
    );
    assert_eq!(
        by_name[&format!(".a{}", count + count / 2 - 1).as_str()].opacity,
        Some(1.0)
    );
}
