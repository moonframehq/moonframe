//! The models that run here, as dictation has them: who may fetch and delete
//! them, and the language they are told.

use {super::*, local::Store};

fn rig(dir: &Path) -> (Rig, Vec<std::path::PathBuf>) {
    let store = Store::new(dir.into());
    let french = local::tests::stand_in(&store, "fr-de");
    let settings = json!({
        "recorders": ["editor"],
        "managers": ["settings"],
        "prefer": ["tiny"],
        "engines": {
            "parakeet": { "kind": "parakeet" },
            "tiny": { "kind": "tinyasr", "languages": ["fr", "de"] },
        },
    });
    let place = Place { store };
    let rig = Rig::placed(speech_sound(), None, settings, Vec::new(), place);
    (rig, french)
}

#[test]
fn a_take_in_a_language_it_does_not_hear_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rig, _) = rig(dir.path());
    for engine in [json!("tiny"), Value::Null] {
        let start = json!({ "start": true, "engine": engine.clone(), "language": "ja" });
        rig.tell("editor", start);
        let answer = rig.answer("editor", "start");
        assert_eq!(answer["ok"], false, "{answer}");
        if engine == "tiny" {
            assert_eq!(answer["error"], "`tiny` does not hear `ja`");
        }
        lock(&rig.sent).clear();
    }
    rig.tell("editor", json!({ "start": true, "language": "de-DE" }));
    assert_eq!(rig.answer("editor", "start")["engine"], "tiny");
}

#[test]
fn only_a_manager_deletes_a_model_and_a_problem_is_published() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rig, french) = rig(dir.path());
    let remove = |language: &str| json!({ "remove": { "listen": "tiny", "language": language } });
    rig.tell("editor", remove("fr"));
    assert!(french.iter().all(|file| file.exists()));

    rig.tell("settings", remove("ja"));
    assert!(rig.state()["problem"].as_str().unwrap().contains("`ja`"));
    rig.tell("settings", json!({ "download": { "listen": "nobody" } }));
    assert!(rig.state()["problem"].as_str().unwrap().contains("nobody"));

    rig.tell("settings", remove("fr"));
    assert!(!french.iter().any(|file| file.exists()));
    assert!(rig.state()["problem"].is_null());
    assert_eq!(rig.state()["available"], false);
}

/// Nothing is fetched: the model is there already.
#[test]
fn a_model_asked_for_that_is_there_is_no_problem() {
    let dir = tempfile::tempdir().unwrap();
    let (mut rig, _) = rig(dir.path());
    rig.tell("editor", json!({ "download": { "listen": "nobody" } }));
    assert!(rig.state()["problem"].is_null(), "not the editor's to ask");
    let asked = json!({ "download": { "listen": "tiny", "language": "fr" } });
    rig.tell("settings", asked);
    assert!(rig.state()["problem"].is_null());
    assert_eq!(rig.state()["available"], true);
}
