//! Two windows Simple ships, as the apps exported from them open: one thing
//! is edited in light mode, the app is closed, and it opens again in dark.

use super::*;

const SHOWN: &str = "received:app#shown";

struct App {
    dir: tempfile::TempDir,
    disk: Disk,
}

impl App {
    fn new(example: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let window = dir.path().join("window");
        fs::create_dir_all(&window).unwrap();
        let shipped = repository().join(format!("apps/simple/examples/{example}/window/main.luau"));
        fs::copy(shipped, window.join("main.luau")).unwrap();
        Self {
            dir,
            disk: Disk::default(),
        }
    }

    fn open(&self, dark: bool) -> Workspace {
        let roots = roots(&self.dir.path().join("window"));
        let store = Box::new(self.disk.clone());
        let mut ws = Workspace::open_for_window(roots, dark, Some(store), BTreeMap::new());
        ws.set_window(WindowState {
            size: Some(SIZE),
            ..WindowState::default()
        });
        sound(&mut ws);
        // The mounted copy alone runs: never the mod it is one of.
        assert!(ws.slot("received:app").unwrap().view().is_none());
        ws
    }
}

fn sound(ws: &mut Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.take_outbox().is_empty());
    assert!(ws.take_requests().is_empty());
}

fn text(ws: &Workspace) -> String {
    ws.view_tree(SHOWN, &|_| true, &|_, _| None)
        .unwrap()
        .lines()
}

fn reference(ws: &Workspace, role: &str, name: &str) -> String {
    let tree = ws.view_tree(SHOWN, &|_| true, &|_, _| None).unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == role && node.name.contains(name));
    node.unwrap_or_else(|| panic!("no {role} {name} in {}", tree.lines()))
        .reference
        .clone()
}

fn press(ws: &mut Workspace, role: &str, name: &str) {
    let at = reference(ws, role, name);
    act(ws, SHOWN, &at, &ViewAct::Click, "");
    sound(ws);
}

fn fill(ws: &mut Workspace, name: &str, value: &str) {
    let at = reference(ws, "textbox", name);
    act(ws, SHOWN, &at, &ViewAct::Fill(value.into()), value);
    sound(ws);
}

#[test]
fn a_renamed_deal_is_there_after_the_app_opens_again() {
    let app = App::new("leads");
    let mut ws = app.open(false);
    press(&mut ws, "button", "Finch Coffee");
    fill(&mut ws, "Company", "New Company");
    ws.flush();
    drop(ws);
    let ws = app.open(true);
    let shown = text(&ws);
    assert!(
        shown.contains("New Company") && !shown.contains("Finch Coffee"),
        "{shown}"
    );
}

#[test]
fn changed_hours_reach_the_report_after_the_app_opens_again() {
    let app = App::new("hours");
    let mut ws = app.open(false);
    press(&mut ws, "button", "Sketches");
    fill(&mut ws, "Hours", "6");
    press(&mut ws, "button", "Save");
    ws.flush();
    drop(ws);
    let mut ws = app.open(true);
    press(&mut ws, "button", "Report");
    let report = text(&ws);
    assert!(report.contains("Client · Finch Coffee · 8"), "{report}");
}
