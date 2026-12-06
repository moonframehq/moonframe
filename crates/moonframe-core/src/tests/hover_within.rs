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
