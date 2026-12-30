//! Exercise the component as a generated window, with no data provider.
use {
    super::*,
    crate::{Acting, Input, ViewAct, ViewTree},
};

const WINDOW: &str = "window-1#shown";
const BOARD: &str = "window-1#shown/data-dashboard#orders";
const SOURCE: &str = r#"
local dashboard = use "data-dashboard"
local rows = {
    { id = "Oak", team = "Blue", region = "West", sales = 45, units = 2 },
    { id = "Pine", team = "Red", region = "East", sales = 10, units = 4 },
    { id = "Elm", team = "Blue", region = "East", sales = 12, units = 3 },
    { id = "Fir", team = "Red", region = "West", sales = 5, units = 1 },
}
return mod {
    init = function() return {} end,
    update = function(state, msg) state.source = msg end,
    view = function(state)
        local mode = state.source
        local current = rows
        if mode == "fresh" then
            current = { { id = "Ash", team = "Blue", region = "East", sales = -22, units = 7 } }
        elseif mode == "blanks" then
            current = { { id = "Ash", team = "Blue", region = "East", units = 7 } }
        elseif mode == "empty" or mode == "loading" or mode == "error" then
            current = {}
        end
        return dashboard {
            id = "orders", title = "Sales", source = "Weekly report",
            fields = { "id", "region", "team", "sales", "units" }, rows = current,
            group_by = "region", split_by = "team", measure = "sales",
            updated = if mode == "fresh" then "15:30" else "12:30",
            loading = mode == "loading" or mode == "pending",
            stale = mode == "stale",
            error = if mode == "stale" or mode == "error" then "Offline" else nil,
        }
    end,
}
"#;

fn window(source: &str) -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(user.path(), "mods/window-1/main.luau", source);
    user
}

fn open(user: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        user.to_owned(),
    );
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(BOARD, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(BOARD, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    ws.dispatch(&owner, &action);
}

fn search(ws: &mut Workspace, query: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox" && node.name == "Filter rows")
        .unwrap();
    let Ok(Acting::Fill {
        owner,
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        BOARD,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(query.to_owned()),
    )
    else {
        panic!("missing search action")
    };
    ws.send(&owner, &owner, Input::message(&msg, &text));
}

#[test]
fn charts_table_and_literal_search_share_filters() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "region · East · 22");
    let east = tree(&ws).lines();
    assert!(
        east.contains("2 of 4 rows") && east.contains("team · Blue · 12"),
        "{east}"
    );
    click(&mut ws, "team · Blue · 12");
    let elm = tree(&ws).lines();
    assert!(
        elm.contains("1 of 4 rows") && elm.contains("Elm East Blue 12 3"),
        "{elm}"
    );
    click(&mut ws, "Clear all");
    click(&mut ws, "Oak West Blue 45 2");
    search(&mut ws, "fIR");
    let fir = tree(&ws).lines();
    assert!(
        fir.contains("Fir West Red 5 1") && !fir.contains("Oak"),
        "{fir}"
    );
    search(&mut ws, "[");
    assert!(tree(&ws).lines().contains("No matching rows"));
    click(&mut ws, "Clear all");
    assert!(tree(&ws).lines().contains("4 of 4 rows"));
}

#[test]
fn pick_fields_and_aggregate() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Show Sum");
    click(&mut ws, "Average");
    click(&mut ws, "Value sales");
    click(&mut ws, "units");
    click(&mut ws, "Group region");
    click(&mut ws, "team");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Average of units") && text.contains("team · Blue · 2.5"),
        "{text}"
    );
}

#[test]
fn new_props_replace_the_snapshot_and_keep_filters() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "region · East · 22");
    for (mode, expected) in [
        ("pending", &["Refreshing…", "Pine East Red 10 4"][..]),
        ("stale", &[
            "Stale",
            "Showing last snapshot · Offline",
            "2 of 4 rows",
        ]),
        ("blanks", &[
            "Sum of sales",
            "0 numeric values",
            "region · East · —",
        ]),
        ("error", &["Source unavailable", "Offline"]),
        ("loading", &["Loading rows…"]),
        ("empty", &["No source rows"]),
        ("fresh", &[
            "Updated 15:30",
            "region = East",
            "Ash East Blue -22 7",
            "region · East · -22",
        ]),
    ] {
        ws.send(WINDOW, WINDOW, mode.into());
        let text = tree(&ws).lines();
        for phrase in expected {
            assert!(text.contains(phrase), "{mode} missing {phrase} in {text}");
        }
    }
    let text = tree(&ws).lines();
    assert!(
        !text.contains("Pine") && !text.contains("Offline"),
        "{text}"
    );
    assert!(
        ws.slot(BOARD)
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .get("rows")
            .is_none()
    );
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != BOARD));
}

#[test]
fn inferred_schema_counts_numeric_ids_and_handles_false_and_blank_categories() {
    let dir = window(
        r#"
local dashboard = use "data-dashboard"
return mod {
    view = function()
        return dashboard {
            id = "orders",
            rows = { { id = 10, paid = false }, { id = 20, paid = true }, { id = 30 } },
        }
    end,
}
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    assert!(tree(&ws).lines().contains("Show Count"));
    click(&mut ws, "paid · false · 1");
    let text = tree(&ws).lines();
    assert!(
        text.contains("1 of 3 rows") && text.contains("10 false"),
        "{text}"
    );
    click(&mut ws, "paid = false");
    click(&mut ws, "paid · (blank) · 1");
    let text = tree(&ws).lines();
    assert!(
        text.contains("1 of 3 rows") && text.contains("30 (blank)"),
        "{text}"
    );
    click(&mut ws, "Clear all");
    click(&mut ws, "Compare id");
    click(&mut ws, "paid");
    assert!(tree(&ws).lines().contains("Group id"));
}

#[test]
fn a_single_text_field_needs_no_configuration() {
    let dir = window(
        r#"
local dashboard = use "data-dashboard"
return mod { view = function()
    return dashboard { id = "orders", rows = { { status = "Open" }, { status = "Open" }, { status = "Closed" } } }
end }
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "status · Open · 2");
    let text = tree(&ws).lines();
    assert!(
        text.contains("2 of 3 rows") && !text.contains("Compare "),
        "{text}"
    );
    click(&mut ws, "Move By status later");
    click(&mut ws, "Undo layout");
    click(&mut ws, "status · Open · 2");
    assert!(tree(&ws).lines().contains("3 of 3 rows"));
}

#[test]
fn move_resize_undo_and_reopen() {
    let dir = window(SOURCE);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    let drag = |ws: &mut Workspace, phase: &str, board: &str, other: bool| {
        ws.send(
            BOARD,
            BOARD,
            Data::map([
                ("target", "summary".into()),
                ("phase", phase.into()),
                ("other_window", other.into()),
                (
                    "carry",
                    Data::map([("card", "rows".into()), ("dashboard", board.into())]),
                ),
            ]),
        );
    };
    let rows_first = |ws: &Workspace| {
        let text = tree(ws).lines();
        text.find("Click a row").unwrap() < text.find("Distinct region").unwrap()
    };
    drag(&mut ws, "over", "orders", false);
    drag(&mut ws, "leave", "orders", false);
    drag(&mut ws, "drop", "different", false);
    drag(&mut ws, "drop", "orders", true);
    assert!(!rows_first(&ws));
    drag(&mut ws, "drop", "orders", false);
    assert!(rows_first(&ws));
    click(&mut ws, "Move Rows later");
    assert!(!rows_first(&ws));
    click(&mut ws, "Undo layout");
    assert!(rows_first(&ws));
    click(&mut ws, "Half width · Rows");
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    assert!(rows_first(&ws));
    let measure = |ws: &mut Workspace, width| {
        ws.send(
            BOARD,
            BOARD,
            Data::map([("measured", true.into()), ("width", Data::Integer(width))]),
        );
    };
    measure(&mut ws, 420);
    assert!(!tree(&ws).lines().contains("Full width · Rows"));
    measure(&mut ws, 920);
    click(&mut ws, "Full width · Rows");
    assert!(tree(&ws).lines().contains("Half width · Rows"));
}

#[test]
fn csv_and_transforms_preserve_typed_keys_and_original_rows() {
    let dir = window(
        r#"
local data: any = use "dashboard-data" {}
local dashboard = use "data-dashboard"
local rows, problem, fields = data.csv([=[id,team,notes,price
001,East,"two, ""quoted""
lines",2.75
002,East,ok,-1.5
003,West,ok,]=])
assert(rows and not problem and fields[4] == "price")
assert(data.csv('code\n""')[1].code == "")
assert(rows[1].id == "001" and rows[1].notes == 'two, "quoted"\nlines')
local selected = data.filter(rows, { team = "East" }, "QUOTED", { "notes" })
assert(#selected == 1 and selected[1] == rows[1])
assert(#data.filter(rows, nil, "East", { "price" }) == 0)
assert(data.sum(rows, "price") == 1.25)
local groups = data.group(rows, "team", "price", "avg")
assert(groups[1].value == 0.625 and groups[2].value == nil)
assert(data.group(rows, "team", "price", "min")[1].value == -1.5)
assert(data.group(rows, "team", "price", "max")[1].value == 2.75)
assert(rows[1].price == "2.75" and rows[3].price == "")
local mixed = { { k = false }, { k = "false" }, {}, { k = "" }, { k = 0 } }
local buckets = data.group(mixed, "k")
assert(#buckets == 4 and buckets[3].value == 2 and buckets[3].key == "")
assert(#data.filter(mixed, { k = false }) == 1)
assert(#data.filter(mixed, { k = "" }) == 2)
assert(data.csv("id,x\r\n1,y\r\n")[1].x == "y")
for _, bad in { "", "a,a", "a,b\n1", 'a\n"unterminated', 'a\n"x"y', 'a\nx"' } do
    local values, err = data.csv(bad)
    assert(not values and err)
end
return mod { view = function()
    return dashboard { id = "orders", fields = fields, rows = rows, group_by = "team", measure = "price" }
end }
"#,
    );
    let ws = open(dir.path(), &Memory::default());
    let text = tree(&ws).lines();
    assert!(
        text.contains("team · East · 1.25") && text.contains("team · West · —"),
        "{text}"
    );
}

const MANY: &str = r#"
local dashboard = use "data-dashboard"
local function snapshot(n)
    local rows = {}
    for i = 1, 300 do
        rows[i] = { id = `Sale-{i}`, team = `Team-{i % 8}`, sales = 301 - i + n, region = if i % 2 == 0 then "East" else "West" }
    end
    return rows
end
return mod {
    init = function() return { n = 0 } end,
    update = function(state) state.n += 1 end,
    view = function(state)
        return dashboard {
            id = "orders", fields = { "id", "region", "team", "sales" },
            rows = snapshot(state.n), group_by = "team", split_by = "region", measure = "sales",
        }
    end,
}
"#;

#[test]
fn chart_pages_and_table_pages_do_not_truncate_totals_or_sort() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    let text = tree(&ws).lines();
    assert!(
        text.contains("45150") && !text.contains("Sale-11 "),
        "{text}"
    );
    click(&mut ws, "Next groups");
    let text = tree(&ws).lines();
    assert!(
        text.contains("team · Team-7") && text.contains("45150"),
        "{text}"
    );
    click(&mut ws, "Next rows");
    assert!(tree(&ws).lines().contains("Sale-11 West Team-3 290"));
    click(&mut ws, "sales");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Sale-300 East Team-4 1") && !text.contains("Sale-11 "),
        "{text}"
    );
    click(&mut ws, "sales");
    assert!(tree(&ws).lines().contains("Sale-1 West Team-1 300"));
    search(&mut ws, "sale-299");
    assert!(tree(&ws).lines().contains("Sale-299 West Team-3 2"));
}

#[test]
#[ignore = "manual timings for a 300-row generated window"]
fn dashboard_view_cost() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    for operation in ["filter", "sort", "refresh"] {
        let mut samples = Vec::new();
        for n in 0..24 {
            let (owner, message) = match operation {
                "filter" => (
                    BOARD,
                    Data::map([
                        ("search", true.into()),
                        ("value", ["s", "sa", "sale-2", ""][n % 4].into()),
                    ]),
                ),
                "sort" => (BOARD, Data::map([("sort", "vsales".into())])),
                _ => (WINDOW, "refresh".into()),
            };
            let started = std::time::Instant::now();
            ws.send(owner, owner, message);
            samples.push(started.elapsed());
        }
        samples.sort();
        println!(
            "{operation} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
    assert!(tree(&ws).lines().contains("300 of 300 rows"));
}
