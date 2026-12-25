//! A chat answer's line that is only a link to a virtual machine shows its
//! screen (`chat-markdown` with `machine-screen`); code never does.

use super::*;

/// How many machine screens the answer `text` draws, failing on a problem.
/// Its id has a dot, which an instance id may not: the card's must not.
fn screens(text: &str) -> usize {
    screens_of(Some("answer.1"), text)
}

/// The same for an answer with `id`, or none.
fn screens_of(id: Option<&str>, text: &str) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let components = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    for name in ["chat-markdown", "machine-screen"] {
        write(
            dir.path(),
            &format!("components/{name}.luau"),
            &fs::read_to_string(components.join(format!("{name}.luau"))).unwrap(),
        );
    }
    write(
        dir.path(),
        "main.luau",
        &format!(
            "local markdown = use \"chat-markdown\"\nreturn mod {{ view = function() return markdown {{ id = {id}, text = {text:?} }} end }}",
            id = id.map_or("nil".to_owned(), |id| format!("{id:?}"))
        ),
    );
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let slot = workspace.slot(SHELL).unwrap();
    assert_eq!(slot.error().map(ToString::to_string), None);
    // Each screen is an instance of the component, drawn apart.
    format!("{:?}", slot.view())
        .matches("Component(\"machine-screen\")")
        .count()
}

#[test]
fn a_link_alone_on_its_line_is_a_live_screen() {
    assert_eq!(
        screens("Here it is:\n\n[Ubuntu](machine:vm.ubuntu)\n\nDone."),
        1
    );
    assert_eq!(screens("[a](machine:default)\n[b](machine:mac-2)"), 2);
}

#[test]
fn a_link_in_code_or_in_a_sentence_stays_text() {
    assert_eq!(screens("No machine here."), 0);
    assert_eq!(screens("See [it](machine:default) here."), 0);
    assert_eq!(screens("```md\n[a](machine:default)\n```"), 0);
    // A fence closes only on a line of its marks.
    assert_eq!(screens("```\n``` not closed\n[a](machine:default)\n```"), 0);
    assert_eq!(screens("Code:\n\n    [a](machine:default)"), 0);
    // A name that would read as an option is no machine.
    assert_eq!(screens("[a](machine:-x)"), 0);
}

#[test]
fn an_answer_without_an_id_keeps_the_link() {
    // Answers without ids of their own would share one screen.
    assert_eq!(screens_of(None, "[a](machine:default)"), 0);
}
