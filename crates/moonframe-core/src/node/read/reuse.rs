//! A checked row belongs to the last good view of one module. Keep only
//! its Luau identity and coordinates. The actual node lives in that view.
use {
    crate::{
        Error, List, Node,
        module::visit_lists_mut,
        node::read::{MAX_NODES, immutable},
    },
    mlua::{Table, Value},
    std::collections::{BTreeMap, HashMap},
};

const MAX_ROWS: usize = 128;

struct Stamp {
    // Keeps the pointer unique until the next view finishes comparing it.
    _table: Table,
    index: usize,
    nodes: usize,
}

#[derive(Default)]
struct Window {
    depth: usize,
    rows: HashMap<usize, Stamp>,
}

#[derive(Default)]
pub(crate) struct CheckedRows {
    windows: BTreeMap<String, Window>,
    count: usize,
}

impl CheckedRows {
    /// A later scroll can rebuild the same index with another value. Only
    /// rows continuously present since the full draw retain their proof.
    pub(crate) fn scrolled(&mut self, list: &List) {
        if let Some(window) = self.windows.get_mut(&list.id) {
            let range = list.start..list.start + list.rows.len();
            window.rows.retain(|_, stamp| range.contains(&stamp.index));
        }
    }
}

#[derive(Default)]
pub(super) struct Pass<'a> {
    previous: BTreeMap<String, (&'a mut List, Window)>,
    pending: BTreeMap<String, Batch<'a>>,
    count: usize,
}

impl<'a> Pass<'a> {
    pub(super) fn new(previous: Option<(&'a mut Node, CheckedRows)>) -> Self {
        let mut pass = Self::default();
        if let Some((view, mut known)) = previous
            && !known.windows.is_empty()
        {
            visit_lists_mut(view, &mut |list| {
                if let Some((id, window)) = known.windows.remove_entry(&list.id) {
                    pass.previous.insert(id, (list, window));
                }
                known.windows.is_empty().then_some(())
            });
        }
        pass
    }

    pub(super) fn begin(&mut self, id: &str, depth: usize) -> Batch<'a> {
        Batch {
            previous: self
                .previous
                .remove(id)
                .filter(|(_, window)| window.depth == depth),
            next: Window {
                depth,
                ..Window::default()
            },
            transfers: Vec::new(),
            limit: MAX_ROWS.saturating_sub(self.count),
        }
    }

    pub(super) fn finish(&mut self, id: &str, batch: Batch<'a>) {
        if !batch.next.rows.is_empty() {
            self.count += batch.next.rows.len();
            self.pending.insert(id.to_owned(), batch);
        }
    }

    /// A late field error or a duplicate sibling key can replace an entire
    /// subtree with a problem. Only commit batches still in the final tree.
    /// Resolve every destination before changing any part of the old view.
    pub(super) fn commit(mut self, view: &mut Node) -> Result<CheckedRows, Error> {
        let mut checked = CheckedRows::default();
        if self.pending.is_empty() {
            return Ok(checked);
        }
        let mut ready = Vec::new();
        let error = visit_lists_mut(view, &mut |list| {
            let (id, batch) = self.pending.remove_entry(&list.id)?;
            if let Some((old, _)) = batch.previous
                && !batch.transfers.is_empty()
            {
                let range = list.start..list.start + list.rows.len();
                if !batch.transfers.iter().all(|(_, to)| range.contains(to)) {
                    return Some(Error::new(format!("invalid row transfer for list `{id}`")));
                }
                ready.push((old, list, batch.transfers));
            }
            checked.count += batch.next.rows.len();
            checked.windows.insert(id, batch.next);
            None
        });
        if let Some(error) = error {
            return Err(error);
        }
        for (old, new, transfers) in ready {
            for (from, to) in transfers {
                // Source checked in hit, destination above. Both lists are
                // exclusively borrowed and neither changes length.
                std::mem::swap(&mut old.rows[from], &mut new.rows[to - new.start]);
            }
        }
        Ok(checked)
    }
}

pub(super) struct Batch<'a> {
    previous: Option<(&'a mut List, Window)>,
    next: Window,
    // Old window offset and new absolute index, in callback order.
    transfers: Vec<(usize, usize)>,
    limit: usize,
}

impl Batch<'_> {
    pub(super) fn hit(&mut self, value: &Value, index: usize, nodes: &mut usize) -> Option<Node> {
        let (list, previous) = self.previous.as_mut()?;
        let key = value.as_table()?.to_pointer() as usize;
        let stamp = previous.rows.get(&key)?;
        // Fall back to the reader to report the precise offending child.
        let after = nodes.checked_add(stamp.nodes)?;
        if after > MAX_NODES || self.next.rows.len() >= self.limit {
            return None;
        }
        let from = stamp.index.checked_sub(list.start)?;
        list.rows.get(from)?;
        let mut stamp = previous.rows.remove(&key)?;
        stamp.index = index;
        self.next.rows.insert(key, stamp);
        *nodes = after;
        // The list reader only appends rows. No row is inspected before
        // commit, and no slot escapes a failed read.
        self.transfers.push((from, index));
        Some(Node::Spacer)
    }

    pub(super) fn candidate(&self, value: &Value) -> bool {
        self.next.rows.len() < self.limit
            && value
                .as_table()
                .is_some_and(|table| !self.next.rows.contains_key(&(table.to_pointer() as usize)))
            && immutable::eligible(value)
    }

    pub(super) fn remember(&mut self, value: &Value, index: usize, nodes: usize) {
        if let Value::Table(table) = value {
            self.next.rows.insert(table.to_pointer() as usize, Stamp {
                _table: table.clone(),
                index,
                nodes,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        crate::{
            ListWindow, Node, Stylesheet,
            module::{find_list, find_list_mut},
            node::read::{
                MAX_NODES, ReadView, read_list_row, read_view,
                reuse::{MAX_ROWS, Pass},
            },
            received::Origin,
        },
        mlua::{Lua, Value},
        std::collections::BTreeMap,
    };

    fn draw(
        root: &Value,
        windows: &BTreeMap<String, ListWindow>,
        previous: Option<&mut ReadView>,
    ) -> Result<ReadView, crate::Error> {
        read_view(
            root,
            &Stylesheet::default(),
            windows,
            false,
            Origin::App,
            previous.map(|old| (&mut old.node, std::mem::take(&mut old.checked))),
        )
    }

    fn children_address(view: &ReadView, id: &str, offset: usize) -> *const Node {
        let Some(Node::Stack(stack)) =
            find_list(&view.node, id).and_then(|list| list.rows.get(offset))
        else {
            panic!("expected a stack row")
        };
        assert!(!stack.children.is_empty());
        stack.children.as_ptr()
    }

    #[test]
    fn moves_once_per_identity_across_reorders_and_window_shifts() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let root = lua
            .load(
                r#"
            local a = table.freeze({type="row", "first", "second"})
            local b = table.freeze({type="column", "third"})
            local rows = {a, b, a, a}
            return {type="list", count=4, row_height=20, row=function(i) return rows[i] end}
        "#,
            )
            .eval()?;
        let mut first = draw(&root, &BTreeMap::new(), None)?;
        let a = children_address(&first, "list", 0);
        let b = children_address(&first, "list", 1);
        let windows = BTreeMap::from([("list".into(), ListWindow { start: 1, len: 3 })]);
        let mut second = draw(&root, &windows, Some(&mut first))?;
        assert_eq!(children_address(&second, "list", 0), b);
        assert_eq!(children_address(&second, "list", 1), a);
        assert_ne!(children_address(&second, "list", 2), a);
        let fresh = draw(&root, &windows, None)?;
        assert_eq!(second.node, fresh.node);
        assert_eq!(second.total_nodes, fresh.total_nodes);
        assert_eq!(
            second.lists["list"].row_nodes,
            fresh.lists["list"].row_nodes
        );
        let third = draw(&root, &BTreeMap::new(), Some(&mut second))?;
        assert_eq!(children_address(&third, "list", 0), a);
        assert_eq!(children_address(&third, "list", 1), b);
        assert_eq!(third.node, draw(&root, &BTreeMap::new(), None)?.node);
        Ok(())
    }

    #[test]
    fn late_callback_or_parent_error_preserves_old_allocations() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let (list, parent, change): (Value, Value, mlua::Function) = lua
            .load(
                r#"
            local mode = 0
            local area = {width=1}
            local a = table.freeze({type="column", "keep"})
            local list = {type="list", count=2, row_height=20, row=function(i)
                if i == 2 then
                    if mode == 1 then error("late callback") end
                    if mode == 2 then area.width = "bad" end
                end
                return a
            end}
            return list, {type="column", scroll=true, at_end="end", area=area, list},
                function(n) mode = n end
        "#,
            )
            .eval()?;
        let windows = BTreeMap::new();
        for (mode, root) in [(1, list), (2, parent)] {
            change.call::<()>(0)?;
            let mut old = draw(&root, &windows, None)?;
            let before = old.node.clone();
            let address = children_address(&old, "list", 0);
            change.call::<()>(mode)?;
            let Err(error) = draw(&root, &windows, Some(&mut old)) else {
                panic!("expected a failed draw")
            };
            if mode == 1 {
                assert!(error.to_string().contains("late callback"));
            } else {
                assert_eq!(
                    error.detail().map(|d| d.at.as_str()),
                    Some("column.area.width")
                );
            }
            assert_eq!(old.node, before);
            assert_eq!(children_address(&old, "list", 0), address);
        }
        Ok(())
    }

    #[test]
    fn discarded_ancestor_drops_only_its_own_transfers() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let (root, discard): (Value, mlua::Function) = lua
            .load(
                r#"
            local a = table.freeze({type="column", "same table in both lists"})
            local function list(id)
                return {type="list", id=id, count=1, row_height=20, row=function() return a end}
            end
            local sibling = {type="column", key="second", list("drop")}
            return {type="row", {type="column", key="first", list("keep")}, sibling},
                function() sibling.key = "first" end
        "#,
            )
            .eval()?;
        let windows = BTreeMap::new();
        let mut old = draw(&root, &windows, None)?;
        let keep = children_address(&old, "keep", 0);
        let drop = children_address(&old, "drop", 0);
        discard.call::<()>(())?;
        let next = draw(&root, &windows, Some(&mut old))?;
        assert_eq!(children_address(&next, "keep", 0), keep);
        assert_eq!(children_address(&old, "drop", 0), drop);
        assert!(!next.checked.windows.contains_key("drop"));
        assert_eq!(next.checked.count, 1);
        let fresh = draw(&root, &windows, None)?;
        assert_eq!(next.node, fresh.node);
        assert_eq!(next.base_problems, fresh.base_problems);
        assert!(!next.base_problems.is_empty());
        Ok(())
    }

    #[test]
    fn scoped_refill_cannot_shadow_a_checked_sibling() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let root = lua
            .load(
                r#"
            local a = table.freeze({type="column", "owned"})
            local outer = {type="list", id="outer", count=2, row_height=20, row=function(i)
                if i == 1 then return "plain" end
                return {type="list", id="target", count=1, row_height=20,
                    row=function() return "nested" end}
            end}
            return {type="row", outer, {type="list", id="target", count=1,
                row_height=20, row=function() return a end}}
        "#,
            )
            .eval()?;
        let windows = BTreeMap::from([("outer".into(), ListWindow { start: 0, len: 1 })]);
        let mut old = draw(&root, &windows, None)?;
        let address = children_address(&old, "target", 0);
        let captured = &old.lists["outer"];
        let (nested, _, problems) = read_list_row(
            &captured.row,
            1,
            &captured.row_cx,
            &Stylesheet::default(),
            &windows,
            false,
            Origin::App,
            &mut old.total_nodes,
        )?;
        assert!(problems.is_empty());
        let Some(outer) = find_list_mut(&mut old.node, "outer") else {
            panic!("missing outer list")
        };
        outer.start = 1;
        outer.rows = vec![nested];
        old.checked.scrolled(outer);
        let Some(target) = find_list_mut(&mut old.node, "target") else {
            panic!("missing target list")
        };
        assert!(matches!(target.rows[0], Node::Stack(_)));
        let next = draw(&root, &windows, Some(&mut old))?;
        assert_eq!(children_address(&next, "target", 0), address);
        assert_eq!(next.node, draw(&root, &windows, None)?.node);
        Ok(())
    }

    #[test]
    fn overflow_after_a_hit_reports_the_exact_child_and_rolls_back() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let (root, fill): (Value, mlua::Function) = lua
            .load(
                r#"
            local a = table.freeze({type="row", "one", "two"})
            local b = table.freeze({type="row", "three", "four"})
            local root = {type="column",
                {type="list", count=2, row_height=20, row=function(i)
                    return if i == 1 then a else b
                end}}
            return root, function(n)
                local prefix = {type="column"}
                for i = 1, n do prefix[i] = "filler" end
                table.insert(root, 1, prefix)
            end
        "#,
            )
            .eval()?;
        let windows = BTreeMap::new();
        let mut old = draw(&root, &windows, None)?;
        let before = old.node.clone();
        // Root, prefix, list and first row cost six. Leave two for row 2.
        fill.call::<()>(MAX_NODES - 8)?;
        let Err(error) = draw(&root, &windows, Some(&mut old)) else {
            panic!("expected node overflow")
        };
        let Err(fresh) = draw(&root, &windows, None) else {
            panic!("expected node overflow")
        };
        assert_eq!(error, fresh);
        assert_eq!(
            error.detail().map(|d| d.at.as_str()),
            Some("column[2].list.row[2].row[2]")
        );
        assert_eq!(old.node, before);
        Ok(())
    }

    #[test]
    fn workspace_keeps_new_builder_and_rechecks_colors_after_reload() -> std::io::Result<()> {
        use crate::{Data, SHELL, Workspace};

        let dir = tempfile::tempdir()?;
        let style = dir.path().join("style.luau");
        std::fs::write(&style, "return style {colors={paper='#123456'}}")?;
        std::fs::write(
            dir.path().join("main.luau"),
            r#"
            local style = table.freeze({color="paper"})
            local row = table.freeze({type="row", style=style, "checked"})
            return mod {
                init=function() return "before" end,
                update=function(_, msg) return msg end,
                view=function(state)
                    return ui.list {count=100, row_height=20, row=function(i)
                        if i == 1 then return row end
                        if state == "fail" then error("late") end
                        return state
                    end}
                end,
            }
        "#,
        )?;
        let mut workspace = Workspace::open(dir.path(), false);
        let checked = |ws: &Workspace| {
            let Some(Node::Stack(stack)) =
                ws.list(SHELL, "list").and_then(|list| list.rows.first())
            else {
                panic!("expected checked row")
            };
            (stack.children.as_ptr(), stack.look.style.color)
        };
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let initial = checked(&workspace);
        assert!(initial.1.is_some());
        workspace.send(SHELL, SHELL, Data::String("after".into()));
        assert_eq!(checked(&workspace), initial);
        let len = ListWindow::FIRST.len + 1;
        assert!(workspace.set_list_window(SHELL, "list", ListWindow { start: 0, len }));
        let last = workspace
            .list(SHELL, "list")
            .and_then(|list| list.rows.get(len - 1));
        assert!(matches!(last, Some(Node::Text(text)) if text.text == "after"));
        std::fs::write(&style, "return style {colors={paper='#654321'}}")?;
        workspace.reload();
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let restyled = checked(&workspace);
        assert_ne!(initial.1, restyled.1);
        workspace.send(SHELL, SHELL, Data::String("fail".into()));
        assert!(!workspace.problems().is_empty());
        assert_eq!(checked(&workspace), restyled);
        Ok(())
    }

    #[test]
    fn hit_follows_identity_charges_nodes_and_respects_depth_and_scroll() -> Result<(), crate::Error>
    {
        let lua = Lua::new();
        let (root, a, b): (Value, Value, Value) = lua
            .load(
                r#"
            local a = table.freeze({type="row", "a", "b"})
            local b = table.freeze({type="row", "c"})
            local rows = {a, b}
            return {type="list", row_height=20, count=2, row=function(i) return rows[i] end}, a, b
        "#,
            )
            .eval()?;
        let read = || {
            read_view(
                &root,
                &Stylesheet::default(),
                &BTreeMap::new(),
                false,
                Origin::App,
                None,
            )
        };
        let mut view = read()?;
        assert_eq!(view.checked.count, 2);

        let mut pass = Pass::new(Some((&mut view.node, view.checked)));
        let mut batch = pass.begin("list", 0);
        let mut nodes = MAX_NODES - 2;
        assert!(batch.hit(&a, 1, &mut nodes).is_none());
        assert_eq!(nodes, MAX_NODES - 2);
        let mut nodes = 1;
        assert!(batch.hit(&b, 0, &mut nodes).is_some());
        assert!(batch.hit(&a, 1, &mut nodes).is_some());
        assert_eq!(nodes, view.total_nodes);

        let mut deeper = Pass::new(Some((&mut view.node, read()?.checked)));
        assert!(deeper.begin("list", 1).hit(&a, 0, &mut nodes).is_none());
        let mut scrolled = read()?;
        let Node::List(list) = &mut scrolled.node else {
            panic!()
        };
        list.start = 1;
        list.rows.remove(0);
        scrolled.checked.scrolled(list);
        let mut pass = Pass::new(Some((&mut scrolled.node, scrolled.checked)));
        let mut batch = pass.begin("list", 0);
        assert!(batch.hit(&a, 0, &mut nodes).is_none());
        assert!(batch.hit(&b, 1, &mut nodes).is_some());
        Ok(())
    }

    #[test]
    fn diagnostics_mutable_children_and_strict_views_are_reread() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let (root, advance): (Value, mlua::Function) = lua
            .load(
                r#"
            local inside = { type="text", text="before" }
            local mutable = table.freeze({type="row", inside})
            local bad = table.freeze({type="text", typo=true, __line=7})
            local good = table.freeze({type="text", text="ok", class="unknown"})
            local calls, order = 0, {bad, mutable, good}
            return {type="list", count=3, row_height=20, row=function(i)
                calls += 1
                return order[i]
            end}, function()
                inside.text="after"
                order={good, bad, mutable}
                return calls
            end
        "#,
            )
            .eval()?;
        let sheet = Stylesheet::default();
        let windows = BTreeMap::new();
        let mut first = read_view(&root, &sheet, &windows, false, Origin::App, None)?;
        assert_eq!(first.checked.count, 1);
        assert_eq!(advance.call::<i32>(())?, 3);
        let mut next = read_view(
            &root,
            &sheet,
            &windows,
            false,
            Origin::App,
            Some((&mut first.node, first.checked)),
        )?;
        assert_eq!(advance.call::<i32>(())?, 6);
        let fresh = read_view(&root, &sheet, &windows, false, Origin::App, None)?;
        assert_eq!(next.node, fresh.node);
        assert_eq!(next.total_nodes, fresh.total_nodes);
        let Some(problem) = next.lists["list"].row_problems[&1][0].detail() else {
            panic!("missing detail")
        };
        assert_eq!(problem.line, Some(7));
        assert!(problem.at.contains("row[2]"));
        let strict = read_view(
            &root,
            &sheet,
            &windows,
            true,
            Origin::App,
            Some((&mut next.node, next.checked)),
        )?;
        assert!(strict.lists["list"].row_problems.contains_key(&0));
        assert_eq!(strict.checked.count, 0);
        Ok(())
    }

    #[test]
    fn bound_is_shared_by_lists_in_one_view() -> Result<(), crate::Error> {
        let lua = Lua::new();
        let root: Value = lua
            .load(
                r#"
            local function list(id)
                return {type="list", id=id, count=64, row_height=20, row=function()
                    return table.freeze({type="spacer"})
                end}
            end
            return {type="row", list("a"), list("b"), list("c")}
        "#,
            )
            .eval()?;
        let view = read_view(
            &root,
            &Stylesheet::default(),
            &BTreeMap::new(),
            false,
            Origin::App,
            None,
        )?;
        assert!(view.total_nodes > MAX_ROWS);
        assert_eq!(view.checked.count, MAX_ROWS);
        assert!(view.base_problems.is_empty());
        Ok(())
    }
}
