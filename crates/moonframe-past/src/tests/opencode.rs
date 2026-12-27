//! OpenCode 2 keeps its chats beside those OpenCode 1 left in the same database.

use super::*;

const OLD: &str = "
    CREATE TABLE session (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                          time_updated INTEGER, time_archived INTEGER);
    CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
    CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
    INSERT INTO session VALUES ('copied', NULL, '/work/shop', 'Old name', 10, NULL),
                               ('left', NULL, '/work/shop', 'Never opened again', 20, NULL),
                               ('put-away', NULL, '/work/shop', 'Put away', 25, NULL);
    INSERT INTO message VALUES ('m1', 'left', 1, '{\"role\":\"user\"}');
    INSERT INTO part VALUES ('p1', 'm1', 'left', 1, '{\"type\":\"text\",\"text\":\"An old question\"}'),
                            ('p2', 'm1', 'left', 1, '{\"type\":\"text\",\"text\":\"A note\",\"synthetic\":true}');";

const NEW: &str = "
    CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, title TEXT,
                             time_updated INTEGER, time_archived INTEGER);
    CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
    CREATE TABLE session_part (message_id TEXT, ordinal INTEGER, type TEXT, data TEXT);
    INSERT INTO session_v2 VALUES ('copied', NULL, '/work/shop', 'New name', 30, NULL),
                                  ('child', 'copied', '/work/shop', 'Look around', 31, NULL),
                                  ('put-away', NULL, '/work/shop', 'Put away', 32, 33),
                                  ('unnamed', NULL, '/work/shop', NULL, 40, NULL);
    INSERT INTO session_message VALUES
      ('n1', 'unnamed', 'system', 0, '{\"text\":\"You are helpful\"}'),
      ('n2', 'unnamed', 'user', 1, '{\"text\":\"Always use tabs\",\"files\":[]}'),
      ('n3', 'unnamed', 'synthetic', 2, '{\"text\":\"A file changed\"}'),
      ('n4', 'unnamed', 'assistant', 3, '{\"content\":[{\"type\":\"reasoning\",\"text\":\"Hm\"},
         {\"type\":\"text\",\"text\":\"Tabs it is.\"},{\"type\":\"tool\",\"name\":\"edit\"},
         {\"type\":\"text\",\"text\":\"Done.\"}]}'),
      ('n5', 'unnamed', 'user', 4, '{\"text\":\"And the tests?\"}'),
      ('n6', 'unnamed', 'assistant', 5, '{\"content\":[]}');
    INSERT INTO session_part VALUES
      ('n6', 0, 'reasoning', '{\"type\":\"reasoning\",\"text\":\"Hm\"}'),
      ('n6', 1, 'text', '{\"type\":\"text\",\"text\":\"They pass.\"}');";

fn home(tables: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".local/share/opencode");
    fs::create_dir_all(&folder).unwrap();
    let database = rusqlite::Connection::open(folder.join("opencode.db")).unwrap();
    database.execute_batch(&tables.concat()).unwrap();
    dir
}

fn read(home: &Path, session: &str) -> Vec<(bool, String)> {
    let ask = json!({ "read": { "app": "opencode", "session": session } });
    let page = list(home).read(&ask).unwrap();
    let said = page["messages"].as_array().unwrap();
    said.iter()
        .map(|one| {
            let text = one["text"].as_str().unwrap().to_owned();
            (one["user"] == true, text)
        })
        .collect()
}

#[test]
fn both_versions_chats_are_listed_once() {
    let home = home(&[OLD, NEW]);
    let found = asked(home.path(), json!({}));
    assert_eq!(column(&found, "session"), ["unnamed", "copied", "left"]);
    assert_eq!(column(&found, "title"), [
        "Always use tabs",
        "New name",
        "Never opened again"
    ]);
    assert_eq!(found["rows"][0]["reply"], "They pass.");
}

#[test]
fn a_database_of_one_version_is_enough() {
    let found = asked(home(&[NEW]).path(), json!({}));
    assert_eq!(column(&found, "session"), ["unnamed", "copied"]);
    let found = asked(home(&[OLD]).path(), json!({}));
    assert_eq!(column(&found, "session"), ["put-away", "left", "copied"]);
}

#[test]
fn what_was_said_leaves_out_tools_thoughts_and_notes() {
    let home = home(&[OLD, NEW]);
    let told = |user: bool, text: &str| (user, text.to_owned());
    assert_eq!(read(home.path(), "unnamed"), [
        told(true, "Always use tabs"),
        told(false, "Tabs it is."),
        told(false, "Done."),
        told(true, "And the tests?"),
        told(false, "They pass."),
    ]);
    assert_eq!(read(home.path(), "left"), [told(true, "An old question")]);
}
