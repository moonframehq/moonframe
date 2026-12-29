//! Containers and placement: stacks, panels, splits and their panes,
//! regions, popovers, overlays, lists, mounts and instances.

use crate::node::read::*;

/// A row's `fit`, which decides what `scroll` and `wrap` would.
fn row_fit(kind: Element, fields: &Fields) -> Result<Option<RowFit>, Error> {
    let Some(fit) = fields.get::<RowFit>("fit")? else {
        return Ok(None);
    };
    let fail = |why: &str| Err(fields.cx().key("fit").fail(why));
    if kind != Element::Row {
        return fail("only a `ui.row` takes `fit`");
    }
    if fields.get::<bool>("wrap")?.unwrap_or(false)
        || Frame::from_fields(fields)?.scroll != Scroll::No
    {
        return fail("a row with `fit` neither wraps nor scrolls");
    }
    Ok(Some(fit))
}

impl Build for Stack {
    const CHILDREN: bool = true;
    const KEYS: &'static [&'static [&'static str]] = &[
        TYPE,
        FRAME,
        LOOK,
        ACTION,
        EXTRAS,
        &[
            "align",
            "justify",
            "wrap",
            "spread",
            "fit",
            "selected",
            "selection",
            "declaration",
            "drag",
            "fly",
            "key",
            "keys",
            "landed",
            "once",
            "scroll_to",
            "measure",
            "outside",
        ],
        pointer::POINTER,
        ends::ENDS,
    ];

    fn build(kind: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let measure = match fields.get::<Data>("measure")? {
            Some(msg) => Some(Action::Send {
                to: fields.get("to")?,
                msg,
            }),
            None => None,
        };
        if measure.is_some() && Frame::from_fields(fields)?.scroll == Scroll::No {
            return Err(fields
                .cx()
                .key("measure")
                .fail("`measure` reports a scrolling row or column; give it `scroll`"));
        }
        if fields.raw("carry").is_some() && fields.get::<bool>("drag")?.unwrap_or(false) {
            return Err(fields
                .cx()
                .key("carry")
                .fail("a title bar (`drag = true`) moves the window; it can't be carried too"));
        }
        let mut stack = Self {
            look: Look::from_fields(fields)?,
            direction: match kind {
                Element::Row => Direction::Row,
                _ => Direction::Column,
            },
            frame: Frame::from_fields(fields)?,
            align: fields.get("align")?.unwrap_or(Align::Stretch),
            justify: fields.get("justify")?.unwrap_or(Justify::Start),
            wrap: fields.get("wrap")?.unwrap_or(false),
            spread: fields.get("spread")?.unwrap_or(false),
            fit: row_fit(kind, fields)?,
            selected: false,
            scroll_to: fields.get("scroll_to")?,
            measure,
            outside: None,
            action: None,
            extras: Extras::default(),
            drag: false,
            key: None,
            fly: None,
            keys: crate::keys::Keys::default(),
            keys_to: None,
            pointer: None,
            children: Vec::new(),
            slots: fields.slots().to_vec(),
            ends: None,
        };
        // Fields has already validated every key. Plain layout stacks can
        // skip the action, keyboard, pointer and scroll-end readers together.
        let layout_only = fields.keys().all(|key| {
            matches!(
                key,
                "type"
                    | "class"
                    | "style"
                    | "state"
                    | "align"
                    | "justify"
                    | "gap"
                    | "padding"
                    | "grow"
                    | "shrink"
                    | "width"
                    | "height"
                    | "hug"
                    | "wrap"
            )
        });
        if !layout_only {
            stack.outside = match fields.get::<Data>("outside")? {
                Some(msg) => Some(Action::Send {
                    to: fields.get("to")?,
                    msg,
                }),
                None => None,
            };
            stack.action = Action::from_fields(fields)?;
            let declaration = ActionDeclaration::from_fields(fields)?;
            stack.extras = Extras::with_declaration(fields, declaration)?;
            stack.selected = stack.extras.selected(fields)?;
            stack.drag = fields.get("drag")?.unwrap_or(false);
            stack.key = fields.get::<PlainId>("key")?.map(|key| key.0);
            stack.fly = fly(fields)?.map(Box::new);
            stack.keys = crate::keys::Keys::from_fields(fields, true)?;
            if !stack.keys.is_empty() {
                stack.keys_to = fields.get("to")?;
            }
            if let Some(declaration) = &stack.extras.declaration {
                validate_row_action(&stack, fields, declaration)?;
            }
            let pointer = Pointer::from_fields(fields)?;
            if !pointer.is_empty() {
                stack.pointer = Some(Box::new(pointer));
            }
        }
        stack.children = tree.children(fields)?;
        if !layout_only {
            stack.ends = Ends::from_fields(fields)?;
        }
        scrolled::hold_along(
            &stack.frame,
            stack.direction,
            fields.items(),
            &mut stack.children,
        );
        Ok(stack)
    }
}

/// `fly` and the `landed` that goes with it.
fn fly(fields: &Fields) -> Result<Option<Fly>, Error> {
    let landed = fields.get::<Data>("landed")?;
    let Some(PlainId(name)) = fields.get("fly")? else {
        return match landed {
            Some(_) => Err(fields
                .cx()
                .key("landed")
                .fail("`landed` says a `fly` has arrived; give it `fly`")),
            None => Ok(None),
        };
    };
    let landed = match landed {
        Some(msg) => Some(Action::Send {
            to: fields.get("to")?,
            msg,
        }),
        None => None,
    };
    Ok(Some(Fly { name, landed }))
}

/// Luau tables may be changed after binding. Check the final click against
/// the public target without restricting ordinary rows' private messages.
fn validate_row_action(
    stack: &Stack,
    fields: &Fields,
    declaration: &ActionDeclaration,
) -> Result<(), Error> {
    let invalid = |message| fields.cx().key("declaration").fail(message);
    let (Direction::Row, Some(target)) = (stack.direction, stack.extras.semantic.as_deref()) else {
        return Err(invalid("expected a semantic row"));
    };
    if !stack.keys.is_empty() {
        return Err(invalid("bind shortcuts outside the declared row"));
    }
    if stack.drag
        || stack.extras.copy.is_some()
        || stack.extras.held
        || stack.extras.context.is_some()
        || fields.raw("pointer").is_some()
        || fields.raw("to").is_some()
    {
        return Err(invalid(
            "a declared row cannot have another click or destination",
        ));
    }
    if !declaration.enabled {
        return match stack.action {
            None => Ok(()),
            Some(_) => Err(invalid("a disabled row cannot have a click")),
        };
    }
    if let Some(Action::Send {
        to: None,
        msg: Data::Map(msg),
    }) = &stack.action
        && msg.len() == 2
        && msg.get("action").and_then(Data::as_str) == Some(target.action.as_str())
        && msg.get("id").and_then(Data::as_str) == Some(target.id.as_str())
    {
        return Ok(());
    }
    Err(invalid(
        "an enabled row must send its semantic target locally",
    ))
}

impl Build for Panel {
    const CHILDREN: bool = true;
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, FRAME, LOOK, &["title", "actions"]];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let mut panel = Self {
            look: Look::from_fields(fields)?,
            title: fields.get("title")?,
            actions: tree.list(fields, "actions")?,
            frame: Frame::from_fields(fields)?,
            children: tree.children(fields)?,
        };
        scrolled::hold_along(
            &panel.frame,
            Direction::Column,
            fields.items(),
            &mut panel.children,
        );
        Ok(panel)
    }
}

impl Build for Split {
    const CHILDREN: bool = true;
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, &["id", "divider", "resize", "to"]];

    fn build(kind: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let panes = fields
            .items()
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let cx = fields.cx().index(index + 1);
                tree.count(&cx)?;
                if kind_of(item) == Some(Element::Pane) {
                    tree.build::<Pane>(Element::Pane, item, &cx.key("pane"))
                } else {
                    Err(cx.fail("the children of a split are ui.pane"))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            direction: match kind {
                Element::Hsplit => Direction::Row,
                _ => Direction::Column,
            },
            id: fields.get("id")?,
            divider: fields.get("divider")?.unwrap_or(true),
            resize: match fields.get::<Data>("resize")? {
                Some(msg) => Some(Action::Send {
                    to: fields.get("to")?,
                    msg,
                }),
                None if fields.raw("to").is_some() => {
                    return Err(fields.cx().key("to").fail("`to` goes with `resize`"));
                },
                None => None,
            },
            panes,
        })
    }
}

/// The element type a table or [`DataProxy`] names, if it names a known one.
fn kind_of(value: &Value) -> Option<Element> {
    match value {
        Value::Table(table) => {
            let kind = table.raw_get::<String>("type").ok()?;
            Element::parse(&kind)
        },
        Value::UserData(ud) => {
            let proxy = ud.borrow::<DataProxy>().ok()?;
            match proxy.data().and_then(|data| data.get("type")) {
                Some(Data::String(kind)) => Element::parse(kind),
                _ => None,
            }
        },
        _ => None,
    }
}

impl Build for Pane {
    const CHILDREN: bool = true;
    const KEYS: &'static [&'static [&'static str]] = &[
        TYPE,
        LOOK,
        &[
            "size", "reset", "min", "max", "fixed", "visible", "lazy", "gap", "padding", "surface",
            "scroll",
        ],
        ends::REACH_END,
    ];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let size = fields.number("size", PIXELS)?;
        let fixed = fields.get("fixed")?.unwrap_or(false);
        if fixed && size.is_none() {
            return Err(fields.cx().key("fixed").fail("a fixed pane needs a `size`"));
        }
        let frame = Frame::from_fields(fields)?;
        let reach_end = ReachEnd::from_fields(fields)?.map(Box::new);
        if reach_end.is_some() && frame.scroll == Scroll::No {
            return Err(fields
                .cx()
                .key("reach_end")
                .fail("`reach_end` is a scrolling pane's end; give it `scroll`"));
        }
        if reach_end.is_none() && fields.raw("to").is_some() {
            return Err(fields.cx().key("to").fail("`to` goes with a `reach_end`"));
        }
        Ok(Self {
            look: Look::from_fields(fields)?,
            size,
            reset: fields.number("reset", PIXELS)?,
            min: fields.number("min", PIXELS)?,
            max: fields.number("max", PIXELS)?,
            fixed,
            visible: fields.get("visible")?.unwrap_or(true),
            lazy: fields.get("lazy")?.unwrap_or(false),
            frame,
            reach_end,
            children: tree.children(fields)?,
        })
    }
}

impl Build for Region {
    const KEYS: &'static [&'static [&'static str]] =
        &[TYPE, &["name", "direction", "gap", "justify"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            name: fields.need("name")?,
            direction: fields.get("direction")?.unwrap_or(Direction::Column),
            gap: fields.get("gap")?.unwrap_or(Space::Normal),
            justify: fields.get("justify")?.unwrap_or(Justify::Start),
        })
    }
}

impl Build for Popover {
    const CHILDREN: bool = true;
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "open",
        "dismiss",
        "to",
        "side",
        "align",
        "gap",
        "width",
        "keys",
        "once",
        "anchor_clicks",
        "content",
    ]];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let content = content(fields)?;
        Ok(Self {
            look: Look::from_fields(fields)?,
            open: fields.get("open")?.unwrap_or(false),
            dismiss: fields.get("dismiss")?,
            to: fields.get("to")?,
            side: fields.get("side")?.unwrap_or(Side::Top),
            align: fields.get("align")?.unwrap_or(Anchor::Start),
            gap: fields.number("gap", 0.0..=1000.0)?.unwrap_or(6.0),
            width: fields.number("width", PIXELS)?,
            keys: crate::keys::Keys::from_fields(fields, true)?,
            anchor_clicks: fields.get("anchor_clicks")?.unwrap_or(false),
            anchor: tree.children(fields)?,
            content: Box::new(tree.node(content, &fields.cx().nested("content"))?),
        })
    }
}

impl Build for Overlay {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, LOOK, &[
        "open", "dismiss", "to", "place", "backdrop", "width", "height", "keys", "once", "content",
    ]];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let content = content(fields)?;
        Ok(Self {
            look: Look::from_fields(fields)?,
            open: fields.get("open")?.unwrap_or(false),
            dismiss: fields.get("dismiss")?,
            to: fields.get("to")?,
            place: fields.get("place")?.unwrap_or(Placement::Center),
            backdrop: fields.get("backdrop")?.unwrap_or(false),
            width: fields.number("width", PIXELS)?,
            height: fields.number("height", PIXELS)?,
            keys: crate::keys::Keys::from_fields(fields, true)?,
            content: Box::new(tree.node(content, &fields.cx().nested("content"))?),
        })
    }
}

impl Build for List {
    const KEYS: &'static [&'static [&'static str]] = &[
        TYPE,
        FRAME,
        LOOK,
        &[
            "id",
            "count",
            "row_height",
            "row",
            "range",
            "to",
            "scroll_to",
        ],
        ends::ENDS,
    ];

    fn build(_: Element, fields: &Fields, tree: &mut Tree<'_>) -> Result<Self, Error> {
        let id = fields
            .get::<PlainId>("id")?
            .map_or_else(|| "list".to_owned(), |id| id.0);
        if !tree.lists.insert(id.clone()) {
            return Err(fields
                .cx()
                .key("id")
                .fail(format!("two lists with the id `{id}`; give each its own")));
        }
        let count = fields.need::<i64>("count")?;
        let count = usize::try_from(count)
            .ok()
            .filter(|count| *count <= MAX_ROWS)
            .ok_or_else(|| {
                fields
                    .cx()
                    .key("count")
                    .fail(format!("expected 0 to {MAX_ROWS} rows"))
            })?;
        let row_height = row_heights(fields, count)?;
        let row: mlua::Function = fields.need("row")?;
        let to: Option<String> = fields.get("to")?;
        if to.is_some() && fields.raw("range").is_none() && fields.raw("reach_end").is_none() {
            return Err(fields
                .cx()
                .key("to")
                .fail("`to` goes with a `range` or `reach_end`"));
        }
        // One that starts at its end shows its last rows first.
        let ends =
            row_height.measured() && matches!(fields.raw("follow"), Some(Value::Boolean(true)));
        let first = ListWindow {
            start: if ends {
                count.saturating_sub(ListWindow::FIRST.len)
            } else {
                0
            },
            ..ListWindow::FIRST
        };
        let window = tree.windows.get(&id).copied().unwrap_or(first);
        let range = window.range(count);
        let cx = fields.cx().key("row");
        let mut rows = Vec::with_capacity(range.len());
        let capture = !tree.in_list_row;
        let mut batch = if capture {
            tree.reuse.as_mut().map(|pass| pass.begin(&id, cx.depth()))
        } else {
            None
        };
        let mut row_nodes = Vec::with_capacity(if capture {
            range.len()
        } else {
            0
        });
        let mut row_problems = BTreeMap::new();
        let prev_in_list_row = tree.in_list_row;
        tree.in_list_row = true;
        let result = (|| -> Result<(), Error> {
            for index in range.clone() {
                let nodes_before = tree.nodes;
                let problems_before = tree.problems.len();
                let used_before = tree.strict.as_ref().map_or(0, |(_, used)| used.len());
                // Rows count from 1 in Lua.
                let value = row
                    .call::<Value>(index + 1)
                    .map_err(|error| Error::from(error).context(format!("row({})", index + 1)))?;
                // Always invoke the current closure. Only its immutable
                // result may skip a second conversion and validation.
                let child = match batch
                    .as_mut()
                    .and_then(|rows| rows.hit(&value, index, &mut tree.nodes))
                {
                    Some(child) => child,
                    None => {
                        let candidate = batch.as_ref().is_some_and(|rows| rows.candidate(&value));
                        let child = tree.child(&value, &cx.index(index + 1))?;
                        if candidate
                            && tree.problems.len() == problems_before
                            && let Some(rows) = &mut batch
                        {
                            rows.remember(&value, index, tree.nodes - nodes_before);
                        }
                        child
                    },
                };
                if capture {
                    row_nodes.push((index, tree.nodes.saturating_sub(nodes_before)));
                    let problems = tree.drain_row_problems(problems_before, used_before);
                    if !problems.is_empty() {
                        row_problems.insert(index, problems);
                    }
                }
                rows.push(child);
            }
            Ok(())
        })();
        tree.in_list_row = prev_in_list_row;
        result?;
        if let (Some(pass), Some(batch)) = (&mut tree.reuse, batch) {
            pass.finish(&id, batch);
        }
        if capture {
            tree.captured_lists.insert(id.clone(), CapturedList {
                count,
                row,
                row_cx: cx.save(),
                row_nodes,
                row_problems,
            });
        }
        let scrollbar = fields
            .get::<ListScrollbarKey>("scrollbar")?
            .map_or(ListScrollbar::Scrolling, |key| key.0);
        Ok(Self {
            look: Look::from_fields(fields)?,
            frame: Frame::from_fields_with_scrollbar(fields, scrollbar != ListScrollbar::Never)?,
            id,
            count,
            row_height,
            start: range.start,
            rows,
            range: fields
                .get::<Data>("range")?
                .map(|msg| Action::Send { to, msg }),
            scroll_to: fields.get("scroll_to")?,
            scrollbar,
            ends: Ends::from_scrolling_fields(fields)?,
        })
    }
}

/// `scrollbar` on `ui.list`: `"scrolling"`, `"always"`, `"hover"`, `"never"`,
/// or a boolean (`true` = `"scrolling"`, `false` = `"never"`).
struct ListScrollbarKey(ListScrollbar);

impl Read for ListScrollbarKey {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        match value {
            Value::Boolean(true) => Ok(Self(ListScrollbar::Scrolling)),
            Value::Boolean(false) => Ok(Self(ListScrollbar::Never)),
            _ => ListScrollbar::read(value, cx).map(Self),
        }
    }
}

/// The most rows a list may have; it builds only those that show.
const MAX_ROWS: usize = 10_000_000;
/// The most rows a list whose rows each have their own height may have:
/// it asks for every row's height each time the view runs.
const MAX_SIZED_ROWS: usize = 100_000;
const ROW_HEIGHT: std::ops::RangeInclusive<f32> = 1.0..=10_000.0;

/// `row_height`: a number for every row, a function giving row `i`'s, or
/// `{ estimate = n }` for rows as tall as what they hold.
fn row_heights(fields: &Fields, count: usize) -> Result<RowHeights, Error> {
    let cx = fields.cx().key("row_height");
    if let Some(value @ Value::Table(_)) = fields.raw("row_height") {
        let own = Fields::read(value, &cx, &[&["estimate"]])?;
        if count > MAX_SIZED_ROWS {
            return Err(cx.fail(format!(
                "an estimate only for up to {MAX_SIZED_ROWS} rows; give one height for more"
            )));
        }
        let estimate = own
            .number("estimate", ROW_HEIGHT)?
            .ok_or_else(|| cx.key("estimate").fail("missing: about how tall a row is"))?;
        return Ok(RowHeights::Measured {
            estimate,
            known: None,
        });
    }
    let Some(Value::Function(height)) = fields.raw("row_height") else {
        return fields
            .number("row_height", ROW_HEIGHT)?
            .map(RowHeights::Same)
            .ok_or_else(|| cx.fail("missing: each row's height in pixels"));
    };
    if count > MAX_SIZED_ROWS {
        return Err(cx.fail(format!(
            "a function only for up to {MAX_SIZED_ROWS} rows; give one height for more"
        )));
    }
    let mut heights = Vec::with_capacity(count);
    for index in 1..=count {
        let row = height
            .call::<f32>(index)
            .map_err(|error| Error::from(error).context(format!("row_height({index})")))?;
        heights.push(crate::read::within(row, ROW_HEIGHT, &cx.index(index))?);
    }
    Ok(RowHeights::each(heights))
}

/// The element a popover or overlay floats.
fn content<'f>(fields: &'f Fields) -> Result<&'f Value, Error> {
    fields
        .raw("content")
        .ok_or_else(|| fields.cx().key("content").fail("missing"))
}

/// `ui.mount "name"` draws a mod where it is; with an `id`, it mounts an
/// instance of the mod with state of its own.
pub(super) enum Mount {
    Place(String),
    Instance(Instance),
}

impl Build for Mount {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, &["mod", "id", "props"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        let name: String = fields.need("mod")?;
        // A mod's name is its folder's, never a path: an instance loads
        // `mods/<name>/main.luau`.
        if !crate::entries::module_name(&name) {
            return Err(fields
                .cx()
                .key("mod")
                .fail(format!("`{name}` is not a mod name: use a-z, 0-9, - and _")));
        }
        if crate::entries::is_scratch(&name) {
            return Err(fields
                .cx()
                .key("mod")
                .fail("a scratch window's mod cannot be mounted"));
        }
        match fields.get::<PlainId>("id")? {
            Some(PlainId(id)) => Ok(Self::Instance(Instance {
                of: InstanceOf::Mod(name),
                id,
                props: fields.get("props")?.unwrap_or(Data::Nil),
            })),
            None if fields.raw("props").is_some() => Err(fields
                .cx()
                .key("props")
                .fail("props go to an instance: give it an `id`")),
            None => Ok(Self::Place(name)),
        }
    }
}

/// What `use` returns for a component that keeps state builds: an instance
/// of it.
impl Build for Instance {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE, &["component", "id", "props"]];

    fn build(_: Element, fields: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self {
            of: InstanceOf::Component(fields.need("component")?),
            id: fields.need::<PlainId>("id")?.0,
            props: fields.get("props")?.unwrap_or(Data::Nil),
        })
    }
}

impl Read for TabKind {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&["title", "icon", "props", "report"]])?;
        Ok(Self {
            title: fields.get("title")?,
            icon: fields.get("icon")?,
            props: fields.get("props")?.unwrap_or(Data::Nil),
            report: fields.get("report")?,
        })
    }
}

/// An instance's `id`, as plain as a terminal's.
pub(super) struct PlainId(pub(super) String);

impl Read for PlainId {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        plain_id(value, cx).map(Self)
    }
}

/// An element with nothing to read: dividers and spacers.
pub(super) struct Bare;

impl Build for Bare {
    const KEYS: &'static [&'static [&'static str]] = &[TYPE];

    fn build(_: Element, _: &Fields, _: &mut Tree<'_>) -> Result<Self, Error> {
        Ok(Self)
    }
}
