use super::*;

/// The examples Simple ships.
fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/examples")
}

fn example(folder: &Path, id: &str, order: i64) {
    let folder = folder.join(id);
    fs::create_dir_all(folder.join("window")).unwrap();
    fs::write(folder.join("window/main.luau"), "return mod {}").unwrap();
    let about = json!({
        "order": order, "title": id, "kind": "Map", "icon": "map", "reply": "Done.",
        "next": { "label": "Mine", "prompt": "Do mine.", "placeholder": "Or say" },
        "shown": 1,
        "steps": [{ "ask": "Do it", "answer": "Done." }, { "ask": "More", "answer": "Here." }],
    });
    fs::write(folder.join(ABOUT), about.to_string()).unwrap();
}

fn unread(examples: &Examples) -> Vec<String> {
    let shared = examples.shared();
    let list = shared["list"].as_array().unwrap();
    let unread: Vec<String> = list
        .iter()
        .filter(|example| example["unread"] == true)
        .map(|example| example["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(shared["unread"], json!(unread.len()));
    unread
}

#[test]
fn an_example_shown_is_read_and_its_window_joins_the_app_confined() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("examples");
    example(&folder, "b", 1);
    example(&folder, "a", 2);
    // What is no example, or a broken one, takes none of the others along.
    fs::create_dir_all(folder.join("notes")).unwrap();
    fs::create_dir_all(folder.join("broken")).unwrap();
    fs::write(folder.join("broken").join(ABOUT), "{").unwrap();
    let store = dir.path().join("state/simple.examples.json");
    let entries = Entries::default();
    let restore = || Examples::restore(&folder, Some(store.clone()), Some(entries.clone()));

    let mut examples = restore();
    assert_eq!(unread(&examples), ["b", "a"]);
    assert!(entries.snapshot().is_empty(), "none loads before it shows");
    examples
        .handle("show_example", &json!({ "show_example": "b" }))
        .unwrap();
    let names: Vec<String> = entries.snapshot().into_keys().collect();
    assert_eq!(names, ["received:example-b"]);
    assert_eq!(unread(&examples), ["a"]);
    let list = examples.shared()["list"].clone();
    // As much as was said when the window was as it is.
    assert_eq!(
        list[0]["messages"],
        json!([{ "who": "user", "text": "Do it" }, { "who": "agent", "text": "Done." }])
    );
    assert!(list[1].get("messages").is_none());
    // A second window that opens another takes nothing from the first.
    let mut both = restore();
    for id in ["b", "a"] {
        both.handle("show_example", &json!({ "show_example": id }))
            .unwrap();
    }
    let shared = both.shared();
    for example in shared["list"].as_array().unwrap() {
        assert!(example["messages"].is_array(), "{example}");
    }
    assert_eq!(
        (&list[0]["following"], &list[1]["following"]),
        (&json!("a"), &json!("b"))
    );
    for unknown in ["../b", "broken", "notes", ""] {
        let message = json!({ "show_example": unknown });
        assert!(
            examples.handle("show_example", &message).is_err(),
            "{unknown}"
        );
    }

    // The next launch remembers, and one a new version brings is unread.
    examples
        .handle("hide_examples", &json!({ "hide_examples": true }))
        .unwrap();
    example(&folder, "c", 3);
    let mut examples = restore();
    assert_eq!(unread(&examples), ["a", "c"]);
    assert_eq!(examples.shared()["hidden"], true);
    examples
        .handle("read_examples", &json!({ "read_examples": true }))
        .unwrap();
    assert!(unread(&examples).is_empty());
    assert!(unread(&restore()).is_empty());
}

#[test]
fn an_app_without_examples_shares_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut examples = Examples::restore(&dir.path().join("examples"), None, None);
    assert_eq!(examples.shared(), Value::Null);
    assert!(
        examples
            .handle("show_example", &json!({ "show_example": "trip" }))
            .is_err()
    );
}

#[test]
fn every_example_simple_ships_is_whole() {
    let folder = shipped();
    let folders = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .count();
    let examples = Examples::restore(&folder, None, None);
    // Each is read: a broken one would be left out with only a warning.
    assert_eq!(examples.all.len(), folders);
    for Example { id, folder, about } in &examples.all {
        assert!((1..=about.steps.len()).contains(&about.shown), "{id}");
        for key in ["label", "prompt", "placeholder"] {
            assert!(about.next[key].is_string(), "{id}: {key}");
        }
        if let Some(own) = &about.own {
            let in_app = folder.join("../../mods").join(own).join("main.luau");
            let in_plugin = fs::read_dir(folder.join("../../../../examples/plugins"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    entry
                        .path()
                        .join("mods")
                        .join(own)
                        .join("main.luau")
                        .is_file()
                });
            assert!(in_app.is_file() || in_plugin, "{id}");
            assert!(!folder.join("window").exists(), "{id}");
            continue;
        }
        // The window is the one those words are about.
        let window = fs::read_to_string(folder.join("window/main.luau")).unwrap();
        if about.steps.len() > 1 {
            assert!(
                window.contains(&format!("local STEP = {}\n", about.shown)),
                "{id}"
            );
        }
    }
    // The provider in the app's folder finds them there, bundled or not.
    let provider = folder.join("../providers/chat");
    assert!(super::folder(&provider).join("trip").join(ABOUT).is_file());
}
