#![allow(clippy::unwrap_used)]

use {
    crate::{ViewLevel, node::read::*},
    mlua::Lua,
};

#[test]
fn sparse_nodes_match_explicit_defaults_and_keep_slots_and_lines() -> Result<(), Error> {
    let lua = Lua::new();
    let make = lua
        .load(
            r#"
        return function(explicit)
            local text = { type="text", text=42, class="label", size="small",
                truncate=true, __line=9, style={opacity=0.5} }
            local row = { type="row", gap="none", align="center", class={"line"},
                shrink=false, __line=7, false, text, "suffix" }
            if explicit then row.drag=false text.strike=false end
            return row
        end
    "#,
        )
        .eval::<mlua::Function>()?;
    let build = |explicit| {
        read_view(
            &make.call(explicit)?,
            &Stylesheet::default(),
            &BTreeMap::new(),
            false,
            Origin::App,
            None,
        )
    };
    let sparse = build(false)?;
    let full = build(true)?;
    assert!(sparse.base_problems.is_empty() && full.base_problems.is_empty());
    assert_eq!(sparse.total_nodes, 3);
    assert_eq!(sparse.node, full.node);
    let Node::Stack(row) = sparse.node else {
        panic!()
    };
    assert_eq!(row.look.line, Some(7));
    assert_eq!(row.slots, [2, 3]);
    let Node::Text(text) = &row.children[0] else {
        panic!()
    };
    assert_eq!(text.look.line, Some(9));
    assert_eq!(text.look.style.opacity, Some(0.5));
    assert_eq!(text.text, "42");
    Ok(())
}

#[test]
fn strict_notes_stay_after_broken_children_and_with_their_row() -> Result<(), Error> {
    let lua = Lua::new();
    let sheet = Stylesheet::read(
        &lua.load(r#"return {rules={[".known:open"]={gap=1}}}"#)
            .eval()?,
    )?;
    let tree = lua
        .load(
            r#"
        return {type="list", class="outer", count=2, row_height=20, row=function(i)
            if i==2 then return {type="row", class="known", state="open"} end
            return {type="column", class="known missing", state="absent", __line=11,
                {type="text", text="a", class={"known","other"}, truncate=1, __line=12},
                {type="row", hover=true, __line=13},
                {type="text", text="b", typo=true, __line=14},
                {type="tex"},
                "ok"}
        end}
    "#,
        )
        .eval()?;
    let view = read_view(&tree, &sheet, &BTreeMap::new(), true, Origin::App, None)?;
    let list = &view.lists["list"];
    assert_eq!(view.base_problems.len(), 1);
    assert_eq!(view.base_problems[0].detail().unwrap().at, "list.class");
    assert!(!list.row_problems.contains_key(&1));
    let details: Vec<_> = list.row_problems[&0]
        .iter()
        .map(|e| e.detail().unwrap())
        .collect();
    assert_eq!(
        details
            .iter()
            .map(|d| (d.at.as_str(), d.line))
            .collect::<Vec<_>>(),
        [
            ("list.row[1].column[1].text.truncate", Some(12)),
            ("list.row[1].column[2].row.hover", Some(13)),
            ("list.row[1].column[3].text", Some(14)),
            ("list.row[1].column[4].type", None),
            ("list.row[1].column.class", Some(11)),
            ("list.row[1].column.state", Some(11)),
            ("list.row[1].column[1].text.class", Some(12)),
        ]
    );
    assert_eq!(details[2].key.as_deref(), Some("typo"));
    assert!(details[4..].iter().all(|d| d.level == ViewLevel::Strict));
    assert_eq!(details[4].value.as_deref(), Some("missing"));
    let Node::List(rows) = view.node else {
        panic!()
    };
    let Node::Stack(row) = &rows.rows[0] else {
        panic!()
    };
    assert!(
        row.children[..4]
            .iter()
            .all(|n| matches!(n, Node::Problem(_)))
    );
    assert!(matches!(&row.children[4], Node::Text(t) if t.text=="ok"));
    Ok(())
}

#[test]
fn retained_rows_read_current_styles_and_charge_each_child() -> Result<(), Error> {
    let lua = Lua::new();
    let tree = lua
        .load(
            r#"
        local shared = {opacity=1}
        local n = 0
        return {type="list", count=3, row_height=20, row=function(i)
            n += 1
            shared.opacity = 1/n
            return {type="row", style=shared, {type="text", text=i, style=shared}}
        end}
    "#,
        )
        .eval()?;
    let sheet = Stylesheet::default();
    let windows = BTreeMap::from([("list".into(), ListWindow { start: 0, len: 1 })]);
    let view = read_view(&tree, &sheet, &windows, false, Origin::App, None)?;
    let list = &view.lists["list"];
    assert_eq!(list.row_nodes, [(0, 2)]);
    let refill = |used: &mut usize| {
        read_list_row(
            &list.row,
            1,
            &list.row_cx,
            &sheet,
            &windows,
            false,
            Origin::App,
            used,
        )
    };
    let mut used = MAX_NODES - 2;
    let (row, count, problems) = refill(&mut used)?;
    assert_eq!((count, used), (2, MAX_NODES));
    assert!(problems.is_empty());
    let Node::Stack(row) = row else {
        panic!()
    };
    let Node::Text(text) = &row.children[0] else {
        panic!()
    };
    assert_eq!(row.look.style.opacity, Some(0.5));
    assert_eq!(text.look.style.opacity, Some(0.5));
    assert_eq!(text.text, "2");
    let error = refill(&mut (MAX_NODES - 1)).unwrap_err();
    assert_eq!(error.detail().unwrap().at, "list.row[2].row[1]");
    assert!(error.to_string().contains("more than"));
    Ok(())
}

#[test]
fn scrolling_stacks_check_measure_and_honor_explicit_shrink() -> Result<(), Error> {
    let lua = Lua::new();
    let value = lua
        .load(
            r#"
        return {type="column", scroll=true, measure="size", at_end="end",
            {type="row"}, {type="column", shrink=true}, {type="column", scroll=true},
            {type="column", measure="bad", width=-1, state="!"},
            {type="row", at_end="bad"}}
    "#,
        )
        .eval()?;
    let (node, errors) = read(
        &value,
        &Stylesheet::default(),
        &BTreeMap::new(),
        false,
        Origin::App,
    )?;
    let Node::Stack(stack) = node else {
        panic!()
    };
    assert!(stack.measure.is_some() && stack.ends.is_some());
    let shrink = |i: usize| match &stack.children[i] {
        Node::Stack(s) => s.frame.shrink,
        _ => panic!(),
    };
    assert!(!shrink(0) && shrink(1) && shrink(2));
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].detail().unwrap().at, "column[4].column.width");
    assert_eq!(errors[1].detail().unwrap().at, "column[5].row.at_end");
    Ok(())
}

#[test]
fn scroll_end_rechecks_frame_tables_changed_by_a_child_row() -> Result<(), Error> {
    let lua = Lua::new();
    let value = lua
        .load(
            r#"
        local area = {width=1}
        return {type="column", scroll=true, at_end="end", area=area,
            {type="list", count=1, row_height=20, row=function()
                area.width = "bad"
                return "ok"
            end}}
    "#,
        )
        .eval()?;
    let error = read(
        &value,
        &Stylesheet::default(),
        &BTreeMap::new(),
        false,
        Origin::App,
    )
    .unwrap_err();
    assert_eq!(error.detail().unwrap().at, "column.area.width");
    Ok(())
}
