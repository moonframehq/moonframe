use {super::*, futures::channel::mpsc::UnboundedReceiver};

fn open(file: Option<&Path>) -> (Drawing, UnboundedReceiver<Told>) {
    let (sender, told) = futures::channel::mpsc::unbounded();
    let drawing = Drawing::open(file.map(Path::to_owned), "plan".to_owned(), sender);
    (drawing, told)
}

fn ids(drawing: &Drawing) -> Vec<String> {
    let document = drawing.document();
    let elements = document["elements"].as_array().unwrap();
    elements.iter().filter_map(id).map(str::to_owned).collect()
}

#[test]
fn a_drawing_is_kept_in_its_order_without_what_was_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(dir.path(), "window", "plan");
    let (mut drawing, mut told) = open(Some(&file));
    assert!(drawing.take(
        r#"{"elements":[{"id":"b","index":"a2"},{"id":"a","index":"a1"},{"id":"pic","index":"a3","fileId":"f1"}],
            "files":{"f1":{"dataURL":"x"},"f2":{"dataURL":"y"}},"look":{"gridSize":20},"given":{"a":{"id":"a"}}}"#
    ));
    assert!(drawing.take(r#"{"elements":[{"id":"b","index":"a2","isDeleted":true}]}"#));
    drawing.save();
    assert!(told.try_recv().is_err(), "a save that works says nothing");

    let (drawing, _told) = open(Some(&file));
    assert_eq!(ids(&drawing), ["a", "pic"]);
    let document = drawing.document();
    assert_eq!(document["type"], "excalidraw");
    assert_eq!(document["files"], json!({ "f1": { "dataURL": "x" } }));
    assert_eq!(document["appState"]["gridSize"], 20);
    let scene = String::from_utf8(drawing.scene()).unwrap();
    assert!(
        scene.contains(r#"\"given\":{\"a\":{\"id\":\"a\"}}"#),
        "{scene}"
    );
}

#[test]
fn elements_that_are_gone_leave_the_others_in_place() {
    let (mut drawing, _told) = open(None);
    drawing.take(
        r#"{"elements":[{"id":"a","index":"a1"},{"id":"b","index":"a2"},{"id":"c","index":"a3"}]}"#,
    );
    drawing.take(r#"{"gone":["a"]}"#);
    drawing.take(r#"{"elements":[{"id":"c","index":"a1","x":5}]}"#);
    assert_eq!(ids(&drawing), ["c", "b"]);
}

#[test]
fn only_a_change_is_saved_and_the_rest_is_told() {
    let (mut drawing, mut told) = open(None);
    assert!(!drawing.take(r#"{"ready":true}"#));
    assert!(!drawing.take(r#"{"outline":"0 elements","link":"https://acme.example"}"#));
    assert!(!drawing.take("not a report"));
    assert_eq!(told.try_recv().unwrap(), Told::Ready);
    assert_eq!(
        told.try_recv().unwrap(),
        Told::Outline("0 elements".to_owned())
    );
    assert_eq!(
        told.try_recv().unwrap(),
        Told::Link("https://acme.example".to_owned())
    );
}

#[test]
fn a_file_that_cannot_be_read_is_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.excalidraw");
    fs::write(&file, "half a dra").unwrap();
    let (mut drawing, mut told) = open(Some(&file));
    assert!(matches!(told.try_recv().unwrap(), Told::Saved(Err(_))));
    drawing.take(r#"{"elements":[{"id":"a"}]}"#);
    drawing.save();
    assert_eq!(fs::read_to_string(&file).unwrap(), "half a dra");
}

#[test]
fn a_drawing_opens_once_and_saves_as_it_closes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.excalidraw");
    let (sender, _told) = futures::channel::mpsc::unbounded();
    let store = Store::open(Some(file.clone()), "plan", sender.clone()).unwrap();
    assert!(Store::open(Some(file.clone()), "plan", sender.clone()).is_err());
    store.report(r#"{"elements":[{"id":"a"}]}"#.to_owned());
    flush();
    assert!(fs::read_to_string(&file).unwrap().contains(r#""id":"a""#));
    drop(store);
    assert!(Store::open(Some(file), "plan", sender).is_ok());
}
