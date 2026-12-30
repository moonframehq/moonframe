//! The source an agent can copy as its entire window. Use the real Simple
//! layers with no providers, and confine the copies like received windows.
use {
    super::*,
    crate::{
        Acting, AppLayer, Input, Roots,
        entries::Entries,
        view_access::{ViewAct, ViewTree},
    },
    std::collections::BTreeSet,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn templates() -> PathBuf {
    root().join("apps/simple/templates")
}

fn files() -> BTreeSet<String> {
    fs::read_dir(templates())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|file| file.ends_with(".luau"))
        .collect()
}

#[test]
fn every_recipe_resolves_to_a_shipped_standalone_file() {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"
local recipes = use "app-recipes"
local template = use "recipe-templates"
local suggest = use "chat-recipes"
return mod {
    init = function()
        assert(template { id = "../escape" } == nil)
        local files = {}
        for _, row in recipes { query = "" } do
            local file = template { id = row.id }
            assert(file and string.match(file, "^[%w%-]+%.luau$"), row.id)
            local guide = suggest { brief = "Local window", prompt = row.prompt }
            local first = string.match(guide, "\n%- ([^\n]+)")
            assert(first and string.find(first, row.title .. " (" .. file .. ")", 1, true), row.id)
            for _, name in row.components do
                assert(string.find(first, name, 1, true), row.id .. " missing " .. name)
            end
            if row.plugin then
                assert(string.find(guide, "bundled/" .. row.plugin, 1, true), row.id)
            end
            files[file] = true
        end
        return files
    end,
    view = function() return ui.text "Ready" end,
}"#,
    );
    let ws = Workspace::open(
        Roots::new([root().join("app"), user.path().to_owned()]),
        false,
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let Ok(Data::Map(used)) = ws.slot(SHELL).unwrap().state().unwrap() else {
        panic!("no template map")
    };
    assert_eq!(files(), used.keys().cloned().collect());
}

const SHOWN: &str = "received:starter#shown";

fn open(file: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let received = user.path().join("copy");
    write(
        &received,
        "main.luau",
        &fs::read_to_string(templates().join(file)).unwrap(),
    );
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "received:starter", id = "shown" } end }"#,
    );
    let roots = Roots::profile(
        root().join("app"),
        [
            root().join("examples/projects"),
            root().join("examples/plugins/project-editor"),
        ],
        Some(AppLayer {
            path: root().join("apps/simple"),
            keep: vec![],
        }),
        None,
        user.path().to_owned(),
    );
    let entries = Entries::default();
    entries.add_received("starter", received).unwrap();
    let mut ws = Workspace::open_for_window(
        entries.apply(roots),
        false,
        Some(Box::<Memory>::default()),
        Default::default(),
    );
    sound(&mut ws, file);
    (user, ws)
}

fn sound(ws: &mut Workspace, file: &str) {
    assert!(ws.problems().is_empty(), "{file}: {:?}", ws.problems());
    // A later selection may be the first one to save data. Verify that
    // state still serializes, even when a middle row was edited first.
    if let Some(Err(error)) = ws.slot(SHOWN).unwrap().state() {
        panic!("{file}: {error}");
    }
    assert!(ws.slot(SHOWN).unwrap().view().is_some(), "{file}");
    assert_eq!(broken(ws, SHOWN), "", "{file}");
    // Ignore startup requests from the profile’s own mods.
    let sent = ws.take_outbox();
    assert!(
        !sent
            .iter()
            .any(|(_, owner, _)| owner.starts_with("received:")),
        "{file}: {sent:?}"
    );
    let requests = ws.take_requests();
    assert!(
        !requests
            .iter()
            .any(|(owner, _)| owner.starts_with("received:")),
        "{file}: {requests:?}"
    );
}

fn tree(ws: &Workspace, name: &str) -> ViewTree {
    ws.view_tree(name, &|_| true, &|_, _| None).unwrap()
}

fn act(ws: &mut Workspace, name: &str, label: &str, action: ViewAct) {
    let view = tree(ws, name);
    let node = view
        .nodes
        .iter()
        .find(|node| {
            (if matches!(action, ViewAct::Fill(_)) {
                node.role == "textbox"
            } else {
                node.local_message
            }) && node.name.starts_with(label)
        })
        .unwrap_or_else(|| panic!("no {label} in {}", view.lines()));
    match ws
        .view_act(name, &|_| true, &node.reference, &action)
        .unwrap()
    {
        Acting::Send { owner, action } => {
            ws.dispatch(&owner, &action);
        },
        Acting::Fill {
            owner,
            change: Some(change),
            text,
            ..
        } => ws.send(&owner, &owner, Input::message(&change, &text)),
        _ => panic!("no action on {label}"),
    }
    sound(ws, label);
}

#[test]
fn every_starter_draws_confined_without_providers() {
    for file in files() {
        let (_user, ws) = open(&file);
        let view = tree(&ws, SHOWN);
        assert!(!view.nodes.is_empty(), "{file}");
    }
}

#[test]
fn sample_windows_show_the_supplied_content_without_an_account() {
    for (file, child, expected) in [
        ("albums.luau", "media-library#music", "Harbor bell"),
        (
            "channels.luau",
            "messaging-workspace#team",
            "Which cover should we print?",
        ),
        ("cinema.luau", "media-library#cinema", "Last crossing"),
        (
            "direct.luau",
            "messaging-workspace#contacts",
            "Do you still have the gallery keys?",
        ),
        ("knowledge.luau", "knowledge-base#notebook", "Coast survey"),
        ("mail.luau", "mail-workspace#mail", "Proofs for the opening"),
        ("shelf.luau", "desktop-shelf#field", "Dawn sound walk"),
        ("places.luau", "map-explorer#paris", "Louvre"),
    ] {
        let (_user, ws) = open(file);
        let name = format!("{SHOWN}/{child}");
        assert_eq!(broken(&ws, &name), "", "{file}");
        let text = tree(&ws, &name).lines();
        assert!(text.contains(expected), "{file}: {text}");
    }
}

#[test]
fn inspecting_a_hidden_layer_preserves_live_form_data_across_undo() {
    let (_user, mut ws) = open("inspector.luau");
    let inspector = format!("{SHOWN}/ui-inspector#workshop");
    let text = |ws: &Workspace| tree(ws, &inspector).lines();
    assert!(text(&ws).contains("Needs at least 320 pt"), "{}", text(&ws));
    act(&mut ws, &inspector, "Minimum width · 240", ViewAct::Click);
    assert!(text(&ws).contains("Inspect Venue"), "{}", text(&ws));
    act(&mut ws, &inspector, "Use", ViewAct::Click);
    assert!(text(&ws).contains("Pier 12"), "{}", text(&ws));
    act(&mut ws, &inspector, "Add seat", ViewAct::Click);
    act(&mut ws, &inspector, "Undo", ViewAct::Click);
    let after = text(&ws);
    assert!(
        after.contains("1 reserved") && after.contains("Needs at least 320 pt"),
        "{after}"
    );
    act(&mut ws, &inspector, "Redo", ViewAct::Click);
    assert!(text(&ws).contains("Pier 12"), "{}", text(&ws));
}

#[test]
fn local_launcher_filters_and_calculates_without_running_an_app() {
    let (_user, mut ws) = open("launcher.luau");
    let fill = |ws: &mut Workspace, query: &str| {
        act(ws, SHOWN, "Filter actions", ViewAct::Fill(query.into()));
        tree(ws, SHOWN).lines()
    };
    let filtered = fill(&mut ws, "shw shrt");
    assert!(
        filtered.contains("Show shortcuts") && !filtered.contains("Compact rows"),
        "{filtered}"
    );
    act(&mut ws, SHOWN, "Show shortcuts", ViewAct::Click);
    assert!(fill(&mut ws, "42 * 8").contains("336"));
}

#[test]
fn the_desktop_passes_the_selected_recording_between_panes() {
    let (_user, mut ws) = open("desktop.luau");
    for label in ["Gulls", "Use on cover", "Send proof to notes"] {
        act(&mut ws, SHOWN, label, ViewAct::Click);
    }
    let text = tree(&ws, SHOWN).lines();
    assert!(text.contains("Estuary / Dusk / Gulls"), "{text}");
}

#[test]
fn offline_transfers_skip_paused_rows_and_change_groups() {
    let (_user, mut ws) = open("torrents.luau");
    for label in ["Downloading", "Pause Lunar survey", "Simulate 10 seconds"] {
        act(&mut ws, SHOWN, label, ViewAct::Click);
    }
    assert!(
        tree(&ws, SHOWN)
            .lines()
            .contains("No transfers in this group")
    );
    act(&mut ws, SHOWN, "Seeding", ViewAct::Click);
    assert!(tree(&ws, SHOWN).lines().contains("City bus schedules"));
    act(&mut ws, SHOWN, "Paused", ViewAct::Click);
    assert!(tree(&ws, SHOWN).lines().contains("210 / 1024 MB"));
}

#[test]
fn drafts_belong_to_one_thread_and_local_posts_show_in_it() {
    let (_user, mut ws) = open("conversations.luau");
    act(
        &mut ws,
        SHOWN,
        "Write a message",
        ViewAct::Fill("Pick navy".into()),
    );
    act(&mut ws, SHOWN, "Lena", ViewAct::Click);
    assert!(!tree(&ws, SHOWN).lines().contains("Pick navy"));
    act(&mut ws, SHOWN, "#studio", ViewAct::Click);
    act(&mut ws, SHOWN, "Post locally", ViewAct::Click);
    assert!(tree(&ws, SHOWN).lines().contains("Pick navy"));
}

#[test]
fn changing_a_task_in_the_inspector_updates_the_list() {
    let (_user, mut ws) = open("tasks.luau");
    let records = format!("{SHOWN}/record-views#tasks");
    act(&mut ws, &records, "Write launch post", ViewAct::Click);
    act(
        &mut ws,
        &records,
        "Task",
        ViewAct::Fill("Publish launch post".into()),
    );
    act(&mut ws, &records, "List", ViewAct::Click);
    assert!(tree(&ws, &records).lines().contains("Publish launch post"));
}

#[test]
fn linked_projects_can_change_clients() {
    let (_user, mut ws) = open("records.luau");
    let db = format!("{SHOWN}/record-database#studio");
    for label in ["Portfolio", "Choose Client", "Sun Press", "Save"] {
        act(&mut ws, &db, label, ViewAct::Click);
    }
    let text = tree(&ws, &db).lines();
    assert!(text.contains("Portfolio Sun Press 2400"), "{text}");
}

#[test]
fn chart_selection_filters_the_campaign_rows() {
    let (_user, mut ws) = open("dashboard.luau");
    let dashboard = format!("{SHOWN}/data-dashboard#acquisition");
    act(&mut ws, &dashboard, "month · Jun", ViewAct::Click);
    let text = tree(&ws, &dashboard).lines();
    assert!(
        text.contains("3 of 9 rows") && text.contains("Jun Search"),
        "{text}"
    );
}

#[test]
fn the_workbench_can_split_and_reveal_a_lazy_tab() {
    let (_user, mut ws) = open("workbench.luau");
    act(&mut ws, SHOWN, "Split console", ViewAct::Click);
    act(&mut ws, SHOWN, "Agent handoff", ViewAct::Click);
    let text = tree(&ws, SHOWN).lines();
    assert!(
        text.contains("Hide split") && text.contains("Check the greeting"),
        "{text}"
    );
}

#[test]
fn local_collections_can_start_with_a_later_item() {
    for (file, picks, expected) in [
        (
            "trip.luau",
            &["Dunes", "Mark visited"][..],
            "Mark unvisited",
        ),
        (
            "library.luau",
            &["Films", "Last crossing", "Add to queue", "Queue"],
            "Last crossing",
        ),
        (
            "browser.luau",
            &["Sound", "Add to shelf", "Shelf"],
            "Pier.wav",
        ),
        ("launcher.luau", &["Show shortcuts"], "Esc clears"),
        ("scanner.luau", &["Night", "Queue frame"], "1 queued"),
        ("video.luau", &["Later"], "0s Studio tour"),
    ] {
        let (_user, mut ws) = open(file);
        for label in picks {
            act(&mut ws, SHOWN, label, ViewAct::Click);
        }
        let text = tree(&ws, SHOWN).lines();
        assert!(text.contains(expected), "{file}: {text}");
    }
}

#[test]
#[ignore = "manual timing of a chart selection and redraw in a mounted template"]
fn template_update_cost() {
    let (_user, mut ws) = open("analytics.luau");
    let choices = ["Leads", "Revenue"].map(|select| Data::map([("select", select.into())]));
    let mut samples = Vec::new();
    for choice in choices.iter().cycle().take(200) {
        let start = std::time::Instant::now();
        ws.send(SHOWN, SHOWN, choice.clone());
        samples.push(start.elapsed());
    }
    sound(&mut ws, SHOWN);
    samples.sort();
    eprintln!(
        "Chart selection median {:?}, p95 {:?}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}

#[test]
fn setup_fields_work_before_connecting_or_choosing_a_file() {
    for (file, field, value) in [
        (
            "project.luau",
            "Absolute repository path",
            "/home/user/code/site",
        ),
        ("machines.luau", "Filter by machine name", "workstation"),
        ("trip.luau", "Favorite city", "Lisbon"),
        ("timer.luau", "Deadline name", "Submit drawings"),
        ("video.luau", "Opening title", "Morning light"),
        ("library.luau", "Listening notes", "Soft transition"),
    ] {
        let (_user, mut ws) = open(file);
        act(&mut ws, SHOWN, field, ViewAct::Fill(value.to_owned()));
        let text = tree(&ws, SHOWN).lines();
        assert!(text.contains(value), "{file}: {text}");
    }
}

#[test]
fn a_preferred_desktop_and_cities_can_be_saved_offline() {
    for (file, field, value, action, expected) in [
        (
            "machines.luau",
            "Filter by machine name",
            "workstation",
            "Set preferred name",
            "Preferred · workstation",
        ),
        (
            "trip.luau",
            "Favorite city",
            "Lisbon",
            "Save city",
            "Remove",
        ),
    ] {
        let (_user, mut ws) = open(file);
        act(&mut ws, SHOWN, field, ViewAct::Fill(value.to_owned()));
        act(&mut ws, SHOWN, action, ViewAct::Click);
        let text = tree(&ws, SHOWN).lines();
        assert!(
            text.contains(expected) && text.contains(value),
            "{file}: {text}"
        );
    }
}

#[test]
fn focus_rounds_and_deadlines_are_independent() {
    let (_user, mut ws) = open("timer.luau");
    act(&mut ws, SHOWN, "15 min", ViewAct::Click);
    act(&mut ws, SHOWN, "Skip", ViewAct::Click);
    assert!(tree(&ws, SHOWN).lines().contains("Short break"));
    act(&mut ws, SHOWN, "Skip", ViewAct::Click);
    ws.send(SHOWN, SHOWN, Data::map([("start", true.into())]));
    ws.send(
        SHOWN,
        SHOWN,
        Data::map([
            ("clock", "interval".into()),
            ("left", 30.into()),
            ("ends", 100.into()),
        ]),
    );
    ws.send(
        SHOWN,
        SHOWN,
        Data::map([
            ("clock", "deadline".into()),
            ("left", 120.into()),
            ("ends", 190.into()),
        ]),
    );
    let text = tree(&ws, SHOWN).lines();
    assert!(
        text.contains("0:30") && text.contains("Due in 2 min"),
        "{text}"
    );
    ws.send(
        SHOWN,
        SHOWN,
        Data::map([("clock", "interval".into()), ("done", true.into())]),
    );
    let text = tree(&ws, SHOWN).lines();
    assert!(
        text.contains("Short break") && text.contains("Due in 2 min"),
        "{text}"
    );
}
