//! `chat-drops`: the markers a draft names its dropped files by.

use super::*;

/// What `body` returns, given `drops`, the component's functions, and
/// `files`, a list of `/tmp/<name>`.
fn run(files: &str, body: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let main = format!(
        r#"
local drops: any = use "chat-drops" {{}}
local function run(files)
{body}
end
return mod {{ view = function()
	local files = string.split("{files}", ",")
	if files[1] == "" then files = {{}} end
	return ui.text {{ "<<" .. run(files) .. ">>" }}
end }}
"#
    );
    write(dir.path(), "main.luau", &main);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let workspace = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.path().into(),
            keep: vec![],
        }),
        false,
    );
    let Some(Node::Text(text)) = workspace.slot("shell").and_then(|slot| slot.view()) else {
        panic!("no text drawn: {:?}", workspace.problems());
    };
    let text = text.text.strip_prefix("<<").unwrap();
    text.strip_suffix(">>").unwrap().to_owned()
}

/// What a drop of `paths` at `caret` in `text` writes.
fn written(files: &str, text: &str, caret: usize, paths: &str) -> String {
    let body = format!(
        r#"	local msg = {{ value = "{text}", caret = {caret}, paths = string.split("{paths}", ",") }}
	return drops.dropped(files, msg, "prompt").msg.insert .. "|" .. #files"#
    );
    run(files, &body)
}

#[test]
fn a_marker_is_set_apart_from_words_only() {
    assert_eq!(written("", "", 0, "/a/sun.png"), "[sun.png]|1");
    assert_eq!(written("", "use  now", 4, "/a/sun.png"), "[sun.png]|1");
    assert_eq!(written("", "usenow", 3, "/a/sun.png"), " [sun.png] |1");
    assert_eq!(written("", "use", 3, "/a/sun.png"), " [sun.png]|1");
    assert_eq!(written("", "é", 0, "/a/sun.png"), "[sun.png] |1");
    assert_eq!(
        written("", "", 0, "/a/sun.png,/b/moon.png"),
        "[sun.png] [moon.png]|2"
    );
    assert_eq!(written("", "", 0, r"/a/b\nc/x\ty.png"), "[x y.png]|1");
}

#[test]
fn a_name_held_twice_is_numbered_and_a_file_is_held_once() {
    assert_eq!(
        written("/a/s.png,/b/s.png", "", 0, "/c/s.png,/b/s.png,/a/s.png"),
        "[s.png 3] [s.png 2] [s.png]|3"
    );
}

#[test]
fn a_file_past_the_most_is_not_named() {
    let nine = (1..=9).map(|n| format!("/{n}")).collect::<Vec<_>>();
    assert_eq!(written(&nine.join(","), "", 0, "/x,/y,/1"), "[x] [1]|10");
}

#[test]
fn removing_a_file_takes_its_markers_and_renumbers_the_rest() {
    let removed = |index: usize, text: &str| {
        let body = format!(
            r#"	local text = drops.remove(files, {index}, "{text}")
	return text .. "|" .. table.concat(files, ",")"#
        );
        run("/a/s.png,/b/s.png,/m.png,/c/s.png", &body)
    };
    let text = "use [s.png] or [s.png 2], [s.png 3] [m.png] and [s.png]";
    assert_eq!(
        removed(1, text),
        "use or [s.png], [s.png 2] [m.png] and |/b/s.png,/m.png,/c/s.png"
    );
    assert_eq!(
        removed(2, text),
        "use [s.png] or , [s.png 2] [m.png] and [s.png]|/a/s.png,/m.png,/c/s.png"
    );
    assert_eq!(
        removed(3, text),
        "use [s.png] or [s.png 2], [s.png 3] and [s.png]|/a/s.png,/b/s.png,/c/s.png"
    );
    assert_eq!(
        removed(9, "as it was"),
        "as it was|/a/s.png,/b/s.png,/m.png,/c/s.png"
    );
}

#[test]
fn marks_count_characters() {
    let body = r#"	local shown = {}
	for _, mark in drops.marks("é [s.png] [s.png 2] [x]", files) do
		table.insert(shown, table.concat(mark, "-"))
	end
	return table.concat(shown, " ")"#;
    assert_eq!(run("/a/s.png,/b/s.png", body), "3-9 11-19");
}

#[test]
fn no_two_files_share_a_marker() {
    // The third file's own name is what the second was numbered as.
    let files = "/a/s,/b/s,/c/s 2";
    assert_eq!(
        written(files, "", 0, "/a/s,/b/s,/c/s 2"),
        "[s] [s 2] [s 2 2]|3"
    );
    let removed = |index: usize| {
        run(
            files,
            &format!(r#"	return drops.remove(files, {index}, "[s] [s 2] [s 2 2]")"#),
        )
    };
    assert_eq!(removed(1), "[s] [s 2]");
    assert_eq!(removed(2), "[s] [s 2]");
    assert_eq!(removed(3), "[s] [s 2] ");
}

#[test]
fn no_marker_is_found_inside_another() {
    assert_eq!(
        written("", "", 0, "/a.png,/a.png]x.png,/x[a.png"),
        "[a.png] [a.png)x.png] [x(a.png]|3"
    );
}
