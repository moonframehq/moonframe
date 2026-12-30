//! Exercise the public Luau API in an ordinary window and drive the editor
//! through its rendered controls. The same persisted state backs both paths.
use {
    super::*,
    crate::{Acting, Input, ViewAct, ViewTree},
};

const TABLES: &str = r#"
local tables = {
    { key = "deals", label = "Deals",
      fields = {
        { key = "name", label = "Deal" },
        { key = "customer", label = "Customer", ref = "customers", required = true },
        { key = "amount", label = "Value", kind = "number", required = true },
        { key = "stage", label = "Stage", options = { "Open", "Won" } },
        { key = "paid", label = "Paid", kind = "check" },
      },
      rows = {
        { id = "print", name = "Handbook", customer = "oak", amount = 300, stage = "Open", paid = false },
        { id = "logo", name = "Logo", customer = "pine", amount = 50, stage = "Won", paid = true },
        { id = "book", name = "Book", customer = "oak", amount = 15, stage = "Won", paid = false },
      } },
    { key = "customers", label = "Customers",
      fields = { { key = "name", label = "Company" }, { key = "city", label = "City" } },
      rows = {
        { id = "oak", name = "Oak", city = "Paris" },
        { id = "pine", name = "Pine", city = "Lyon" },
      } },
}
"#;

fn window(source: &str) -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(
        user.path(),
        "mods/window-1/main.luau",
        &format!("{TABLES}\n{source}"),
    );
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

fn model(body: &str) {
    let user = window(&format!(
        r#"
        local store = use "record-db-store"
        local api = store {{}}
        return mod {{
            init = function()
                local db = assert(api.open(nil, tables))
                {body}
                return db
            end,
            view = function(state) return ui.text(tostring(state.count)) end,
        }}
    "#
    ));
    let ws = open(user.path(), &Memory::default());
    assert!(
        ws.slot("window-1#shown")
            .unwrap()
            .state_field("count")
            .is_some()
    );
}

#[test]
fn joins_use_keys_and_recompute_filters_order_and_grouped_totals() {
    model(
        r#"
        local spec = { from = "deals", join = { "customer" }, sort = "amount",
            descending = true, group_by = "customer.city", sum = { "amount" } }
        local all = assert(api.query(db, spec))
        assert(all.count == 3 and all.totals.amount == 365)
        assert(all.groups[1].value == "Paris" and all.groups[1].count == 2 and all.groups[1].totals.amount == 315)
        assert(all.rows[1].customer == "oak" and all.rows[1]["customer.name"] == "Oak")
        assert(all.rows[2].name == "Logo" and all.rows[3].name == "Book")
        all.rows[1].amount = 77
        assert(api.get(db, "deals", "print").amount == 300)
        assert(api.update(db, "customers", "oak", { name = "Pine", city = "London" }))
        spec.where = { { key = "customer.city", op = "contains", value = "LON" },
            { key = "amount", op = "ge", value = 20 }, { key = "paid", value = false } }
        local result = assert(api.query(db, spec))
        assert(result.count == 1 and result.totals.amount == 300 and result.rows[1]["customer.name"] == "Pine")
        spec.where = nil
        spec.sort = "customer.city"
        spec.descending = false
        assert(api.query(db, spec).rows[3].customer == "pine")
        assert(not api.query(db, { from = "deals", sum = { "stage" } }))
        assert(not api.query(db, { from = "deals", join = { "name" } }))
        assert(not api.query(db, { from = "deals", sort = "customer.city" }))
        assert(not api.query(db, { from = "deals", where = { { key = "amount", value = "300" } } }))
    "#,
    );
}

#[test]
fn writes_validate_before_commit_and_deletes_restrict_incoming_links() {
    model(
        r#"
        local before = db.count
        for _, values in { { name = "Bad", amount = 10 }, { name = "Bad", customer = "missing", amount = 2 } } do
            assert(not api.insert(db, "deals", values))
        end
        assert(db.count == before)
        for _, patch in { { id = "edited" }, { paid = "true" }, { amount = 0/0 }, { amount = math.huge },
                { customer = "missing" }, { stage = "Wrong" }, { hidden = 1 }, { name = " " } } do
            assert(not api.update(db, "deals", "print", patch))
        end
        assert(not api.update(db, "deals", "print", { amount = 1 }, { "customer" }))
        assert(api.get(db, "deals", "print").amount == 300)
        assert(not api.delete(db, "customers", "pine"))
        tables[1].fields[2].required = false
        db = assert(api.open(db, tables))
        assert(api.update(db, "deals", "logo", {}, { "customer" }))
        assert(api.delete(db, "customers", "pine"))
        local left = { from = "deals", join = { "customer" }, group_by = "paid" }
        local result = assert(api.query(db, left))
        assert(result.count == 3 and result.rows[2]["customer.name"] == nil)
        assert(result.groups[1].value == false and result.groups[1].count == 2)
        left.inner = true
        assert(api.query(db, left).count == 2)
        local a = assert(api.insert(db, "customers", { name = "Same" }))
        assert(api.delete(db, "customers", a.id))
        local b = assert(api.insert(db, "customers", { name = "Same" }))
        assert(a.id ~= b.id and not api.get(db, "customers", a.id))
        tables[2].rows[2].id = "oak"
        assert(not api.open(nil, tables))
        tables[2].rows[2].id = "birch"
        assert(not api.open(nil, tables))
        assert(not api.open(db, { tables[1] }))
    "#,
    );
}

#[test]
fn limits_leave_headroom_to_persist_and_keep_the_last_valid_row() {
    model(
        r#"
        local long = string.rep("x", 4096)
        assert(not api.update(db, "customers", "oak", { city = long .. "y" }))
        for i = 1, 127 do assert(api.insert(db, "customers", { name = "Test", city = long })) end
        assert(not api.insert(db, "customers", { name = "Test", city = long }))
        assert(api.get(db, "customers", "oak").city == "Paris")
        while db.count < 500 do assert(api.insert(db, "customers", { name = "A" })) end
        assert(not api.insert(db, "customers", { name = "B" }))
        assert(api.delete(db, "deals", "book"))
        assert(api.insert(db, "customers", { name = "C" }))
    "#,
    );
}

const EDITOR: &str = "window-1#shown/record-database#studio";
const WINDOW: &str = r#"
local database = use "record-database"
return mod {
    init = function(previous) return previous or {} end,
    update = function(state, msg)
        if msg == "toggle" then state.hidden = not state.hidden end
    end,
    view = function(state)
        if state.hidden then return ui.text "Hidden" end
        return database { id = "studio", tables = tables, title = "Studio" }
    end,
}
"#;

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(EDITOR, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.local_message
                && (node.name == label || node.name.starts_with(&format!("{label} ")))
        })
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(EDITOR, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    ws.dispatch(&owner, &action);
}

fn fill(ws: &mut Workspace, label: &str, value: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox" && node.name == label)
        .unwrap_or_else(|| panic!("no input {label} in {}", tree.lines()));
    let Ok(Acting::Fill {
        owner,
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        EDITOR,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("{label} takes no text")
    };
    ws.send(&owner, &owner, Input::message(&msg, &text));
}

fn state(ws: &Workspace) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(EDITOR).unwrap().state().unwrap().unwrap()
}

#[test]
fn a_picker_changes_the_join_and_referenced_customers_cannot_be_deleted() {
    let user = window(WINDOW);
    let mut ws = open(user.path(), &Memory::default());
    let text = tree(&ws).lines();
    assert!(
        text.contains("Handbook Oak 300") && text.contains("Value total 365"),
        "{text}"
    );
    click(&mut ws, "Handbook");
    click(&mut ws, "Open Customer");
    click(&mut ws, "Delete…");
    click(&mut ws, "Delete record");
    let text = tree(&ws).lines();
    assert!(text.contains("Still linked from Deals"), "{text}");
    click(&mut ws, "Deals · Customer (2)");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Value total 315") && !text.contains("Logo"),
        "{text}"
    );
    click(&mut ws, "Handbook");
    click(&mut ws, "Choose Customer");
    fill(&mut ws, "Search…", "Pin");
    click(&mut ws, "Pine");
    fill(&mut ws, "Value", "bad number");
    click(&mut ws, "Save");
    assert!(tree(&ws).lines().contains("Enter a number"));
    fill(&mut ws, "Value", "425.50");
    click(&mut ws, "Paid");
    click(&mut ws, "Save");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Handbook Pine 425.5 Open Yes") && text.contains("Value total 490.5"),
        "{text}"
    );
    click(&mut ws, "Customers");
    click(&mut ws, "Pine");
    fill(&mut ws, "Company", "Pine & Co");
    click(&mut ws, "Save");
    click(&mut ws, "Deals");
    fill(&mut ws, "Search Deals", "& co");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Value total 475.5") && text.contains("Logo Pine & Co"),
        "{text}"
    );
    click(&mut ws, "Value");
    let sorted = tree(&ws).lines();
    assert!(
        sorted.find("Logo").unwrap() < sorted.find("Handbook").unwrap(),
        "{sorted}"
    );
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != EDITOR));
}

#[test]
fn drafts_links_and_deletions_survive_remount_reload_and_restart() {
    let user = window(WINDOW);
    let memory = Memory::default();
    let mut ws = open(user.path(), &memory);
    click(&mut ws, "Customers");
    click(&mut ws, "New");
    fill(&mut ws, "Company", &"x".repeat(4097));
    click(&mut ws, "Save");
    assert!(tree(&ws).lines().contains("4096 bytes"));
    fill(&mut ws, "Company", "Cedar");
    click(&mut ws, "Save");
    click(&mut ws, "Cedar");
    click(&mut ws, "Deals · Customer (0)");
    click(&mut ws, "New");
    click(&mut ws, "Save");
    assert!(tree(&ws).lines().contains("Deal is required"));
    fill(&mut ws, "Deal", "Catalog");
    let toggle = |ws: &mut Workspace| ws.send("window-1#shown", "window-1#shown", "toggle".into());
    toggle(&mut ws);
    assert!(ws.slot(EDITOR).is_none());
    toggle(&mut ws);
    assert!(tree(&ws).lines().contains("Catalog"));
    fill(&mut ws, "Value", "30");
    click(&mut ws, "Save");
    assert!(tree(&ws).lines().contains("Catalog Cedar 30"));
    click(&mut ws, "Clear filters");
    click(&mut ws, "Logo");
    click(&mut ws, "Delete…");
    click(&mut ws, "Delete record");
    let before = state(&ws);
    ws.flush();
    drop(ws);

    let mut ws = open(user.path(), &memory);
    assert_eq!(before.get("db"), state(&ws).get("db"));
    let text = tree(&ws).lines();
    assert!(
        text.contains("Catalog Cedar 30") && !text.contains("Logo"),
        "{text}"
    );
    let broken = TABLES.replace("ref = \"customers\"", "ref = \"removed\"");
    write(
        user.path(),
        "mods/window-1/main.luau",
        &format!("{broken}\n{WINDOW}"),
    );
    ws.reload();
    let text = tree(&ws).lines();
    assert!(text.contains("saved database is unchanged"), "{text}");
    write(
        user.path(),
        "mods/window-1/main.luau",
        &format!("{TABLES}\n{WINDOW}"),
    );
    ws.reload();
    assert_eq!(before.get("db"), state(&ws).get("db"));
}

#[test]
fn the_picker_reaches_the_last_of_hundreds_of_customers() {
    let more = r#"
        for i = 1, 495 do
            table.insert(tables[2].rows, { id = `contact-{i}`, name = `Customer {i}` })
        end
    "#;
    let user = window(&format!("{more}\n{WINDOW}"));
    let mut ws = open(user.path(), &Memory::default());
    click(&mut ws, "Handbook");
    click(&mut ws, "Choose Customer");
    fill(&mut ws, "Search…", "contact-495");
    click(&mut ws, "Customer 495");
    click(&mut ws, "Save");
    let text = tree(&ws).lines();
    assert!(text.contains("Handbook Customer 495"), "{text}");
    click(&mut ws, "New");
    fill(&mut ws, "Deal", "Over limit");
    fill(&mut ws, "Value", "1");
    click(&mut ws, "Choose Customer");
    fill(&mut ws, "Search…", "Oak");
    click(&mut ws, "Oak");
    click(&mut ws, "Save");
    assert!(tree(&ws).lines().contains("limit is 500 rows"));
}

#[test]
fn report_and_editor_in_the_guide_share_a_single_database() {
    let guide = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/database.md"),
    )
    .unwrap();
    let mut snippets = guide
        .split("```luau\n")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0);
    let first = snippets.next().unwrap();
    let definitions = first.split_once("return mod").unwrap().0;
    let report = snippets.next().unwrap();
    let user = window(&format!("{definitions}\n{report}"));
    let mut ws = open(user.path(), &Memory::default());
    let view = |ws: &Workspace| {
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        ws.view_tree("window-1#shown", &|_| true, &|_, _| None)
            .unwrap()
            .lines()
    };
    assert!(view(&ws).contains("Won €1330 across 2 jobs"));
    let send = |ws: &mut Workspace, msg| ws.send("window-1#shown", "window-1#shown", msg);
    send(&mut ws, Data::map([("select", "db-1".into())]));
    send(
        &mut ws,
        Data::map([
            ("seq", Data::Integer(1)),
            ("edit", "amount".into()),
            ("value", "500".into()),
        ]),
    );
    send(
        &mut ws,
        Data::map([("seq", Data::Integer(1)), ("save", true.into())]),
    );
    let drawn = view(&ws);
    assert!(
        drawn.contains("Won €1350 across 2 jobs") && drawn.contains("Menus Oak Studio 500"),
        "{drawn}"
    );
}

#[test]
#[ignore = "manual timing for linked table queries, sort and live filters"]
fn database_view_cost() {
    let user = window(&format!(
        r#"
        tables[1].rows = {{}}
        for n = 1, 400 do
            tables[1].rows[n] = {{ name = `Project {{n}}`, customer = if n % 2 == 0 then "oak" else "pine", amount = n }}
        end
        {WINDOW}
    "#
    ));
    let mut ws = open(user.path(), &Memory::default());
    for len in [crate::ListWindow::FIRST.len, 20] {
        ws.set_list_window(EDITOR, "db-deals", crate::ListWindow { start: 0, len });
        let mut filters = Vec::new();
        let mut sorts = Vec::new();
        for _ in 0..12 {
            let sort = Data::map([("sort", "cell-amount".into())]);
            let start = std::time::Instant::now();
            ws.send(EDITOR, EDITOR, sort);
            sorts.push(start.elapsed());
            for search in ["o", "oa", "oak", ""] {
                let msg = Data::map([("search", true.into()), ("value", search.into())]);
                let start = std::time::Instant::now();
                ws.send(EDITOR, EDITOR, msg);
                filters.push(start.elapsed());
            }
        }
        assert!(tree(&ws).lines().contains("Value total 80200"));
        filters.sort();
        sorts.sort();
        println!(
            "400 linked deals, {len} rows drawn, median sort {:?}, filter {:?}",
            sorts[sorts.len() / 2],
            filters[filters.len() / 2]
        );
    }
}
