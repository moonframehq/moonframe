//! Turns the checked node trees into Rune elements. It mirrors
//! `crates/moonframe/src/render.rs`: each element's look is its default here,
//! then the stylesheet's rules, then its own keys, and clicks go back to the
//! workspace with the module that drew the control.

// keep-sorted start
mod carry;
mod cells;
mod containers;
mod embeds;
mod ends;
mod floating;
mod gallery;
mod leaves;
mod markdown;
mod plots;
mod pointer;
mod prose;
mod shell;
// keep-sorted end

use {
    crate::{
        Ui,
        inspect::{Crumb, InspectBox},
        style::Ink,
        theme::Palette,
    },
    moonframe_core::{
        Direction, IconName, Look, Node, Part, Resolved, Rules, SHELL, Scroll, Slot, States, Token,
        Workspace,
    },
    rune::{Cursor, Drag, El, Live, Phase, col, row, text},
    std::{cell::RefCell, sync::LazyLock},
};

pub(crate) use {
    carry::{Carrying, Target},
    containers::RowRegions,
    ends::StackEnds,
    markdown::Document,
    shell::Metrics,
};

static NO_RULES: LazyLock<Rules> = LazyLock::new(Rules::default);

/// Mounts deep enough for any real layout, as the GPUI renderer allows.
const MAX_MOUNTS: usize = 16;
/// The theme's font size when the stylesheet sets none.
const DEFAULT_FONT_SIZE: f32 = 14.;
/// The widest a problem floating over a view gets.
const PROBLEM_WIDTH: f32 = 320.;
/// The tallest a problem's card gets, and the most of its message it shows.
const PROBLEM_HEIGHT: f32 = 72.;
const PROBLEM_TEXT: usize = 300;
/// A broken mod's sign, round.
const BROKEN_SIZE: f32 = 20.;

/// What one frame's drawing shares.
pub(crate) struct Painter<'w> {
    ui: &'w Ui,
    /// The workspace, borrowed for the frame: every window draws from it.
    ws: &'w Workspace,
    causal: Option<moonframe_core::causal::Frame<'w>>,
    palette: Palette<'w>,
    /// Popovers and overlays, drawn last at the window's root: a Rune
    /// overlay has to come after its anchor to draw above it.
    floating: RefCell<Vec<El>>,
    /// The same for a demo's layers, drawn on the browser's stage.
    stage: RefCell<Vec<El>>,
    /// What is wrong with mods that still show their last good view: in a
    /// corner of the window, over everything, so a broken edit never moves
    /// the layout.
    problems: RefCell<Vec<El>>,
}

/// Where a node is drawn: the mod that drew it, its unique path, and what it
/// inherits.
#[derive(Clone)]
pub(crate) struct Place<'w> {
    owner: &'w str,
    path: String,
    /// Unnamed editor storage follows the row key when motion also depends
    /// on its action. Otherwise the ordinary path already does both jobs.
    field_path: Option<String>,
    parent: Direction,
    ink: Ink,
    mounts: usize,
    /// Labels and icons inherit their control, independent controls start afresh.
    picked_action: Option<std::rc::Rc<(String, moonframe_core::SemanticAction)>>,
    /// Parent box index in `ui.inspecting.boxes` while an inspector pick is active.
    parent_box: Option<usize>,
}

impl Place<'_> {
    fn descend(&self, extend: impl Fn(&str) -> String) -> Self {
        Self {
            path: extend(&self.path),
            field_path: self.field_path.as_deref().map(extend),
            picked_action: self.picked_action.clone(),
            ..*self
        }
    }

    fn child(&self, index: usize) -> Self {
        self.descend(|path| format!("{path}/{index}"))
    }

    /// The place of a child its stack names with `key`.
    fn keyed(&self, key: &str) -> Self {
        self.descend(|path| format!("{path}/:{key}"))
    }

    fn field_key(&self, id: Option<&str>) -> String {
        let id = id.or(self.field_path.as_deref()).unwrap_or(&self.path);
        format!("{}:{id}", self.owner)
    }
}

/// The whole window: the shell, or the mod a window of its own shows.
pub(crate) fn window(ui: &Ui) -> El {
    ui.layers.borrow_mut().clear();
    ui.browsers.wanted.borrow_mut().clear();
    // Where things are carried to, found again as this view draws them.
    ui.carry_targets.borrow_mut().clear();
    ui.terminals.shown.borrow_mut().clear();
    ui.videos.frame_began();
    ui.crumbs.borrow_mut().clear();
    ui.inspecting.boxes.borrow_mut().clear();
    let workspace = ui.workspace();
    let painter = Painter {
        causal: workspace.causal_frame(moonframe_core::causal::Renderer::Rune),
        ui,
        ws: &workspace,
        palette: Palette {
            dark: ui.dark,
            overrides: &workspace.stylesheet().overrides,
        },
        floating: RefCell::default(),
        stage: RefCell::default(),
        problems: RefCell::default(),
    };
    let base = workspace
        .stylesheet()
        .font_size
        .unwrap_or(DEFAULT_FONT_SIZE);
    let place = Place {
        owner: SHELL,
        path: SHELL.to_owned(),
        field_path: None,
        parent: Direction::Column,
        ink: Ink {
            color: painter.palette.token(Token::Foreground),
            base,
            size: base,
            weight: 400.,
            mono: false,
            line_height: None,
        },
        mounts: 0,
        picked_action: None,
        parent_box: None,
    };
    let shell = if let Some(name) = &ui.shows {
        // As GPUI's mod window: the mod fills it.
        painter.slot(name, &place)
    } else if ui.gallery {
        painter.gallery(&place)
    } else {
        painter.slot(SHELL, &place)
    };
    let root = col()
        .w_full()
        .h_full()
        .fill(painter.palette.token(Token::Background))
        // Rune hands a paste to the root: it goes to the terminal in use.
        .on_paste(|ui: &mut Ui, text: &str, _: &mut rune::Tx| {
            ui.terminals.paste(text);
        })
        .child(shell);
    // Explicit transitions already have scaled durations. Rune also springs
    // default colors and geometry, even on nodes with no transition rule.
    let root = if workspace.stylesheet().animations_enabled() {
        root
    } else {
        root.instant_changes().token_motion(rune::Spring::NONE)
    };
    let root = painter
        .floating
        .into_inner()
        .into_iter()
        .fold(root, El::child);
    let problems = painter.problems.into_inner();
    let root = if problems.is_empty() {
        root
    } else {
        root.child(
            col()
                .key("problems")
                .pin(None, None, Some(8.), Some(32.))
                .max_w(PROBLEM_WIDTH)
                .gap(4.)
                .children(problems),
        )
    };
    if ui.inspecting.asker.is_none() || ui.inspecting.clicked() {
        return root;
    }
    root.child(
        rune::el()
            .key("inspect-layer")
            .preserve_focus_on_press(true)
            .pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .cursor(Cursor::Crosshair)
            .on_drag(|ui: &mut Ui, drag: &mut Drag, tx: &mut rune::Tx| {
                if matches!(drag.phase, Phase::Up) && !drag.cancelled() {
                    ui.pick_at((drag.x, drag.y), tx);
                }
            }),
    )
}

fn unnamed_label(node: &Node) -> String {
    match node {
        Node::List(_) => "ui.list",
        Node::Split(_) => "ui.split",
        Node::Region(_) => "ui.region",
        Node::Map(_) => "ui.map",
        Node::Video(_) => "ui.video",
        _ => "node",
    }
    .to_owned()
}

/// What Inspect Element calls `node`, and the line that built it.
fn named(node: &Node) -> Option<(String, Option<u32>)> {
    let (name, look) = match node {
        Node::Stack(stack) => match stack.direction {
            Direction::Row => ("ui.row", &stack.look),
            Direction::Column => ("ui.column", &stack.look),
        },
        Node::Panel(panel) => ("ui.panel", &panel.look),
        Node::Text(text) => ("ui.text", &text.look),
        Node::Button(button) => ("ui.button", &button.look),
        Node::Item(item) => ("ui.item", &item.look),
        Node::Badge(badge) => ("ui.badge", &badge.look),
        Node::Icon(icon) => ("ui.icon", &icon.look),
        Node::Image(image) => ("ui.image", &image.look),
        Node::Input(input) => ("ui.input", &input.look),
        Node::Markdown(markdown) => ("ui.markdown", &markdown.look),
        Node::Terminal(terminal) => ("ui.terminal", &terminal.look),
        Node::Browser(browser) => ("ui.browser", &browser.look),
        Node::Document(document) => ("ui.document", &document.look),
        _ => return None,
    };
    let label = match look.class.first() {
        Some(class) => format!("{name} .{class}"),
        None => name.to_owned(),
    };
    Some((label, look.line))
}

impl<'w> Painter<'w> {
    fn look(&self, part: Part, look: &Look, states: States, place: &Place) -> Resolved {
        let local = self.ws.slot(place.owner).map_or(&*NO_RULES, Slot::rules);
        let mut resolved = self.ws.stylesheet().resolve_in(part, look, states, local);
        crate::style::revealed(&mut resolved);
        resolved
    }

    /// A text field's selection: the theme's accent, faint. Rune's own, and
    /// its caret, follow its default foreground, white whatever the theme.
    fn selection(&self) -> rune::Color {
        self.palette.token(Token::Accent).alpha(0.3)
    }

    /// The sign of a mod whose view broke: a small warning, what went wrong
    /// in its tooltip, cut short as a problem's card is.
    fn broken(&self, owner: &str, error: &str) -> El {
        let message = format!("{owner}: {error}");
        let mut shown: String = message.chars().take(PROBLEM_TEXT).collect();
        if message.chars().count() > PROBLEM_TEXT {
            shown.push('…');
        }
        let danger = self.palette.token(Token::Danger);
        let sign = IconName::new("triangle-alert")
            .as_ref()
            .and_then(crate::icons::icon)
            .map_or_else(
                || text("!").color(danger),
                |found| rune::icon(found, 12.).color(danger),
            );
        row()
            .key(format!("broken:{owner}"))
            .size(BROKEN_SIZE, BROKEN_SIZE)
            .items_center()
            .justify_center()
            .radius(BROKEN_SIZE / 2.)
            .fill(self.palette.token(Token::Background))
            .border(1., danger)
            .label(format!("{owner} is broken"))
            .help(shown)
            .child(sign)
    }

    /// A small marker in place of what could not be drawn, saying why: as
    /// GPUI's, a card no taller than [`PROBLEM_HEIGHT`] that cuts a long
    /// message (a traceback) short, so it never takes over the window.
    fn marker(&self, message: &str, place: &Place) -> El {
        self.ui
            .left_out
            .borrow_mut()
            .insert(format!("marker: {message}"));
        let mut shown: String = message.chars().take(PROBLEM_TEXT).collect();
        if message.chars().count() > PROBLEM_TEXT {
            shown.push('…');
        }
        let mut ink = place.ink;
        ink.size = (ink.base * 0.85).round();
        col()
            .min_w(0.)
            .max_h(PROBLEM_HEIGHT)
            .padding(6.)
            .radius(6.)
            .clip_rounded(6.)
            .fill(self.palette.token(Token::Background))
            .border(1., self.palette.token(Token::Danger))
            .child(
                text(&shown)
                    .font(ink.text_style())
                    .color(self.palette.token(Token::Danger))
                    .wrap(),
            )
    }

    /// The view of the mod `name`, or what is wrong with it.
    fn slot(&self, name: &'w str, place: &Place<'w>) -> El {
        let slot = self.ws.slot(name);
        self.mounted(name, slot, place)
    }

    /// What a mod adds to a row region: its view, or with `spread` each of
    /// that view's children. One with a problem stays whole, to show it.
    fn members(&self, name: &'w str, place: &Place<'w>) -> Vec<El> {
        let slot = self.ws.slot(name);
        match slot
            .filter(|slot| slot.error().is_none())
            .and_then(Slot::view)
        {
            Some(Node::Stack(stack)) if stack.spread && place.mounts < MAX_MOUNTS => {
                let inner = Place {
                    owner: name,
                    mounts: place.mounts + 1,
                    picked_action: None,
                    parent: Direction::Row,
                    ..place.descend(|path| format!("{path}>{name}"))
                };
                self.nodes(&stack.children, &inner)
            },
            _ => vec![self.slot(name, place)],
        }
    }

    fn mounted(&self, owner: &'w str, slot: Option<&'w Slot>, place: &Place<'w>) -> El {
        if place.mounts >= MAX_MOUNTS {
            return self.marker("mounted too deep", place);
        }
        let Some(slot) = slot else {
            return self.marker(&format!("no mod named {owner}"), place);
        };
        let Some(view) = slot.view() else {
            return match slot.error() {
                // Never drawn yet: only the sign, in its place.
                Some(error) => self.broken(owner, &error.to_string()),
                None => rune::el(),
            };
        };
        let inner = Place {
            owner,
            mounts: place.mounts + 1,
            picked_action: None,
            ..place.descend(|path| format!("{path}>{owner}"))
        };
        let drawn = self.node(view, &inner);
        if let Some(frame) = &self.causal {
            slot.record_frame(frame);
        }
        let Some(error) = slot.error() else {
            return drawn;
        };
        // The last good view stays as it was, a broken sign pinned over its
        // corner, the problem in its tooltip: an edit that breaks never
        // moves the layout. A view that holds no children (a lone text)
        // has the sign in the window's corner instead.
        let sign = self.broken(owner, &error.to_string());
        match view {
            Node::Stack(_) | Node::Panel(_) => {
                drawn.child(sign.pin(None, Some(2.), Some(2.), None))
            },
            _ => {
                self.problems.borrow_mut().push(sign);
                drawn
            },
        }
    }

    /// A stack's children, each named by its `key`, else by where it
    /// stands in the Luau table (`slots`) rather than its turn among the
    /// children shown: a `cond and ...` before it, coming and going, leaves
    /// it the same element, where its new turn would fade it out and in.
    fn stacked(&self, nodes: &'w [Node], slots: &[usize], place: &Place<'w>) -> Vec<El> {
        let slotted = slots.len() == nodes.len();
        nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let inner = match node {
                    Node::Stack(stack) if let Some(key) = &stack.key => place.keyed(key),
                    _ if slotted => place.child(slots[index].saturating_sub(1)),
                    _ => place.child(index),
                };
                // A plain text child normally has no key. Giving it one for
                // inspection restarts Rune's enter transition on every toggle.
                if self.ui.inspecting.layout_tracking
                    && self.ui.inspecting.asker.is_none()
                    && matches!(node, Node::Text(_))
                    && !node.blocks_inherited_pick()
                {
                    return self
                        .drawn(node, &inner)
                        .trace_name(crate::inspect::STACK_LABEL);
                }
                self.node(node, &inner)
            })
            .collect()
    }

    fn nodes(&self, nodes: &'w [Node], place: &Place<'w>) -> Vec<El> {
        nodes
            .iter()
            .enumerate()
            .map(|(index, node)| self.node(node, &place.child(index)))
            .collect()
    }

    fn inspect_box_flags(&self, node: &Node, place: &Place) -> (bool, bool) {
        let resolved = node.style_part().and_then(|part| {
            let look = node.style_look()?;
            Some(self.look(part, look, node.style_states(None), place).base)
        });
        let clips = resolved.as_ref().is_some_and(|s| s.clip == Some(true))
            || matches!(node, Node::Stack(stack) if stack.frame.scroll != Scroll::No)
            || matches!(node, Node::Panel(panel) if panel.frame.scroll != Scroll::No
                || resolved.as_ref().is_some_and(|s| s.radius.is_some()))
            || matches!(node, Node::Region(region) if region.direction == Direction::Row)
            || matches!(
                node,
                Node::List(_)
                    | Node::Image(_)
                    | Node::Markdown(_)
                    | Node::Browser(_)
                    | Node::Terminal(_)
                    | Node::Document(_)
                    | Node::Map(_)
                    | Node::Video(_)
            );
        let visible_opacity = resolved
            .as_ref()
            .is_none_or(|s| s.opacity.is_none_or(|a| a > 0.));
        let has_surface = visible_opacity
            && (resolved.as_ref().is_some_and(|s| {
                s.background
                    .as_ref()
                    .is_some_and(|color| self.palette.color(color).a > 0.)
                    || s.gradient.is_some_and(|gradient| {
                        self.palette.color(&gradient.from).a > 0.
                            || self.palette.color(&gradient.to).a > 0.
                    })
            }) || matches!(
                node,
                Node::Stack(stack)
                    if stack
                        .frame
                        .surface
                        .is_some_and(|surface| self.palette.surface(surface).a > 0.)
            ) || matches!(
                node,
                Node::Text(_)
                    | Node::Button(_)
                    | Node::Input(_)
                    | Node::Badge(_)
                    | Node::Panel(_)
                    | Node::Image(_)
                    | Node::Terminal(_)
                    | Node::Browser(_)
                    | Node::Document(_)
                    | Node::Map(_)
                    | Node::Video(_)
            ));
        (clips, has_surface)
    }

    pub(crate) fn node(&self, node: &'w Node, place: &Place<'w>) -> El {
        if self.ui.inspecting.asker.is_none() && !self.ui.inspecting.layout_tracking {
            return self.drawn(node, place);
        }
        let boundary = node.blocks_inherited_pick();
        let named_info = named(node);
        let mut live_rect: Option<Live<[f32; 4]>> = None;
        let mut child_place = if boundary {
            Place {
                picked_action: self
                    .ws
                    .inspector_action(place.owner, node)
                    .map(std::rc::Rc::new),
                ..place.clone()
            }
        } else {
            place.clone()
        };
        if self.ui.inspecting.asker.is_some() {
            let (clips, has_surface) = self.inspect_box_flags(node, &child_place);
            if named_info.is_some() || clips {
                let rect = Live::new([0.; 4]);
                let label = named_info
                    .as_ref()
                    .map(|(label, _)| label.clone())
                    .unwrap_or_else(|| unnamed_label(node));
                let mut boxes = self.ui.inspecting.boxes.borrow_mut();
                let idx = boxes.len();
                boxes.push(InspectBox {
                    key: child_place.path.clone(),
                    label,
                    parent: child_place.parent_box,
                    clips,
                    is_text: matches!(node, Node::Text(_)),
                    has_surface,
                    rect: rect.clone(),
                });
                drop(boxes);
                child_place.parent_box = Some(idx);
                live_rect = Some(rect);
            }
        }
        let drawn = self.drawn(node, &child_place);
        let Some((element, line)) = named_info else {
            return match live_rect {
                Some(rect) => drawn.drawn_rect_into(&rect),
                None => drawn,
            };
        };
        self.ui
            .crumbs
            .borrow_mut()
            .insert(child_place.path.clone(), Crumb {
                element,
                owner: child_place.owner.to_owned(),
                line,
                layout: if self.ui.inspecting.layout_tracking {
                    moonframe_core::LayoutHit::record(self.ws, child_place.owner, node)
                        .map(std::rc::Rc::new)
                } else {
                    None
                },
                boundary,
                picked_action: child_place.picked_action.clone(),
            });
        if let Some(rect) = live_rect {
            drawn.key(child_place.path).drawn_rect_into(&rect)
        } else if self.ui.inspecting.asker.is_some() {
            drawn.key(child_place.path)
        } else {
            drawn
        }
    }

    fn drawn(&self, node: &'w Node, place: &Place<'w>) -> El {
        match node {
            Node::Stack(stack) => self.stack(stack, place),
            Node::Panel(panel) => self.panel(panel, place),
            Node::Split(split) => self.split(split, place),
            Node::List(list) => self.list(list, place),
            Node::RevisionTimeline(_) => self.not_here_named("ui.revision_timeline", place),
            Node::Region(region) => self.region(region, place),
            Node::Mount(name) => self.slot(name, place),
            Node::Instance(instance) => match self.ws.instance(place.owner, instance) {
                Some((key, slot)) => self.mounted(key, Some(slot), place),
                None => self.marker(&format!("no instance {}", instance.id), place),
            },
            Node::Popover(popover) => self.popover(popover, place),
            Node::Overlay(overlay) => self.overlay(overlay, place),
            Node::Text(text) => self.text(text, place),
            Node::Button(button) => self.button(button, place),
            Node::Item(item) => self.item(item, place),
            Node::Badge(badge) => self.badge(badge, place),
            Node::Icon(icon) => self.icon(icon, place),
            Node::Input(input) => self.input(input, place),
            Node::Markdown(markdown) => self.markdown(markdown, place),
            Node::Line(line) => self.line(line, place),
            Node::Paths(paths) => self.paths(paths, place),
            Node::Cells(cells) => self.cells(cells, place),
            Node::Hatch(hatch) => self.hatch(hatch, place),
            Node::Progress(progress) => self.progress(progress, place),
            Node::Image(image) => self.image(image, place),
            Node::Terminal(terminal) => self.terminal(terminal, place),
            Node::Browser(browser) => self.browser(browser, place),
            // A sealed document needs a web view this backend has not built.
            Node::Document(_) => self.not_here_named("ui.document", place),
            // Components from source run on the main host's worker for now.
            Node::Luau(_) => self.not_here_named("ui.luau", place),
            // A virtual machine's screen is captured by the GPUI window only.
            Node::Machine(_) => self.not_here_named("ui.machine", place),
            Node::Map(map) => self.map(map, place),
            Node::Video(video) => self.video(video, place),
            Node::View(view) => match self.ui.views.get(&view.name) {
                Some(draw) => draw(&view.props).key(place.path.clone()),
                None => self.not_here_named("ui.view", place),
            },
            Node::Divider => self.divider(place),
            Node::Spacer => rune::spacer(),
            Node::Problem(problem) => self.marker(problem, place),
        }
    }
}
