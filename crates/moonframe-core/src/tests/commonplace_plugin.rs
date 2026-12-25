//! Simple's Commonplace plugin (`examples/plugins/commonplace`): what it asks
//! the `notes` provider for, and who may write through it.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, simple, state, tell, words},
        *,
    },
    crate::SHELL,
    serde_json::{Value, json},
};

const PLUGIN: &str = "commonplace";
const NOTES: &str = "provider:notes";

/// Simple with the plugin, the vault open and one note of it shown.
fn opened() -> Opened {
    let (user, mut ws) = simple(PLUGIN);
    let sample = include_str!("../../../../apps/moonbase/crates/moonbase/embed/sample.json");
    host(&mut ws, "notes", serde_json::from_str(sample).unwrap());
    tell(
        &mut ws,
        NOTES,
        PLUGIN,
        json!({ "view": "list", "data": { "rows": [{ "path": "notes/Trip.md", "title": "Trip" }], "total": 1, "offset": 0 } }),
    );
    tell(
        &mut ws,
        NOTES,
        PLUGIN,
        json!({ "view": "note", "data": { "path": "notes/Trip.md", "title": "Trip", "text": "By train.\n" } }),
    );
    (user, ws)
}

/// What was sent to the provider with `key`, as text.
fn asked(ws: &mut Workspace, key: &str) -> Vec<String> {
    (sent(ws, "notes").iter())
        .filter_map(|msg| msg.get(key))
        .map(|value| format!("{value:?}"))
        .collect()
}

fn edit(text: &str) -> Value {
    json!({ "edit": true, "value": text, "base": "By train.\n" })
}

#[test]
fn the_vault_shows_in_simple_and_its_first_note_opens() {
    let (_user, mut ws) = opened();
    let watched = asked(&mut ws, "watch");
    assert!(
        watched.iter().any(|watch| watch.contains("notes/Trip.md")),
        "{watched:?}"
    );
    let drawn = words(&ws, PLUGIN);
    assert!(drawn.contains("12 notes"), "{drawn}");
}

#[test]
fn an_edit_is_saved_from_the_text_it_changed() {
    let (_user, mut ws) = opened();
    ws.take_outbox();
    tell(&mut ws, PLUGIN, PLUGIN, edit("By boat.\n"));
    let saves = asked(&mut ws, "save");
    let [save] = &saves[..] else {
        panic!("{saves:?}");
    };
    for part in ["notes/Trip.md", "By boat.", "By train."] {
        assert!(save.contains(part), "{save}");
    }
    // One that failed says so, until the note is saved.
    tell(
        &mut ws,
        NOTES,
        PLUGIN,
        json!({ "reply": "save", "action": "save", "ok": false, "kept": true, "path": "notes/Trip.md", "error": "a wiki run is writing it" }),
    );
    let refused =
        |ws: &Workspace| format!("{:?}", state(ws, PLUGIN, "notice")).contains("a wiki run");
    assert!(refused(&ws));
    tell(
        &mut ws,
        NOTES,
        PLUGIN,
        json!({ "reply": "save", "action": "save", "ok": true, "path": "notes/Trip.md" }),
    );
    assert!(!refused(&ws));
}

#[test]
fn no_other_mod_writes_a_note_through_it() {
    let (_user, mut ws) = opened();
    ws.take_outbox();
    ws.send("notes", PLUGIN, data(edit("Not the person's.\n")));
    assert_eq!(asked(&mut ws, "save"), Vec::<String>::new());
}

/// Simple shows an app of its bar as an instance, whose name is the sender
/// the provider judges.
#[test]
fn what_simple_shows_may_read_and_write_the_vault() {
    let (_user, mut ws) = simple(PLUGIN);
    let sample = include_str!("../../../../apps/moonbase/crates/moonbase/embed/sample.json");
    host(&mut ws, "notes", serde_json::from_str(sample).unwrap());
    ws.take_outbox();
    ws.send(SHELL, SHELL, data(json!({ "activity": PLUGIN })));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let shown = format!("{PLUGIN}#shown");
    ws.send(NOTES, &shown, data(json!({ "view": "list", "data": { "rows": [{ "path": "notes/Trip.md", "title": "Trip" }], "total": 1, "offset": 0 } })));
    ws.send(&shown, &shown, data(edit("By boat.\n")));
    let settings =
        include_str!("../../../../examples/plugins/commonplace/providers/notes/provider.toml");
    let may = |list: &str, from: &str| {
        (settings.lines())
            .filter(|line| line.starts_with(&format!("{list} = ")))
            .any(|line| line.contains(&format!("\"{from}\"")))
    };
    let asked: Vec<_> = (ws.take_outbox().into_iter())
        .filter(|(to, ..)| to == "notes")
        .collect();
    let of = |key: &str| {
        let from = asked.iter().find(|(_, _, msg)| msg.get(key).is_some());
        from.unwrap_or_else(|| panic!("no {key}: {asked:?}"))
            .1
            .clone()
    };
    assert!(may("readers", &of("watch")), "{asked:?}");
    let writer = of("save");
    assert_eq!(writer, shown);
    assert!(may("writers", &writer) && may("editors", &writer));
}
