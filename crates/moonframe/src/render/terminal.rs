//! A `ui.terminal`: the latest screen of its shell, painted cell by cell in
//! runs of one style, with the cursor; keys, pastes and scrolling go back
//! to the shell. Its size follows the space the layout gives it. Dragging
//! selects text (a double click a word, a triple click a line), copied as
//! the button is released and again with ⌘C.

use {
    super::{Cx, Draw, Painter, Place, problem, styling::StyleExt as _},
    crate::{
        color::ThemeColor as _,
        terminal::{Selection, Spot, TerminalView},
    },
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::{MonoFont, Part, Terminal, TerminalBackend, TerminalEngine},
    moonframe_mux::Preference,
    moonframe_terminal::{Cell, Color, Engine, Screen, Size},
    std::{
        rc::Rc,
        time::{Duration, Instant},
    },
};

const FONT_SIZE: f32 = 13.;
/// Line height as a multiple of the font size.
const LINE: f32 = 1.3;
/// Where characters the font lacks are looked for first, unless the
/// stylesheet names its own: the icons Nerd Font prompts and status lines
/// draw, when that font is installed.
const FALLBACKS: &[&str] = &["Symbols Nerd Font Mono"];
/// Space between the grid and the element's edge.
const PADDING: f32 = 8.;
/// The least room a terminal asks for.
const MIN_HEIGHT: f32 = 80.;
/// The selection over the text: the accent, light enough to read through.
const SELECTION_ALPHA: f32 = 0.3;
/// Wait before opening a link on a plain single click, so the second press of
/// a double-click selects the word instead of opening the browser.
const DOUBLE_CLICK_DELAY: Duration = Duration::from_millis(300);

impl<'w> Draw<'w> for Terminal {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Terminal, &self.look, false, place);
        let theme = cx.theme();
        let background = look
            .base
            .background
            .map_or(theme.background, |color| color.hsla(theme));
        let foreground = look
            .base
            .color
            .map_or(theme.foreground, |color| color.hsla(theme));
        let engine = match self.engine {
            TerminalEngine::Alacritty => Engine::Alacritty,
            TerminalEngine::Ghostty => Engine::Ghostty,
        };
        let typeface = Typeface::new(
            &painter.workspace.stylesheet().mono,
            &theme.mono_font_family,
        );
        let frame = div()
            .id(place.id())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h(px(MIN_HEIGHT))
            .overflow_hidden()
            .bg(background)
            .text_color(foreground);
        // Children are clipped to a rectangle, not to rounded corners: a
        // terminal filling a rounded card rounds its own background to match.
        let frame = match look.base.radius {
            Some(radius) => frame.cornered(radius),
            None => frame,
        };
        if painter.preview {
            // A preview shows what it is; it starts no shell.
            return frame
                .p(px(PADDING))
                .font(typeface.font)
                .text_size(typeface.size)
                .child(format!("$ a live {} terminal goes here", engine.name()))
                .into_any_element();
        }
        let key = format!("{}/{}", place.owner, self.id);
        let preference = match self.backend {
            TerminalBackend::Auto => Preference::Auto,
            TerminalBackend::HerdrCore => Preference::HerdrCore,
            TerminalBackend::Tmux => Preference::Tmux,
            TerminalBackend::Pty => Preference::Pty,
        };
        let start = (self.cwd.as_deref(), self.draft.as_deref());
        let view = painter.terminals.open(&key, engine, preference, start, cx);
        if let Some(error) = view.problem() {
            return problem(format!("terminal `{}`: {error}", self.id), cx);
        }
        painter.terminals.drawn(&key, &view);
        view.layer.set(painter.layer);
        view.on_exit(self.exit.as_ref());
        view.on_shell(self.shell.as_ref());
        let press_view = view.clone();
        let scroll_view = view.clone();
        let hover_view = view.clone();
        let leave_view = view.clone();
        // A hand over a link says a click opens it.
        let cursor = if view.over_link.get() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        let selection = theme.primary.opacity(SELECTION_ALPHA);
        let hint = hint(view.backend(), theme.muted_foreground);
        let line = typeface.line;
        frame
            .relative()
            .key_context("Terminal")
            .track_focus(&view.focus)
            .cursor(cursor)
            .on_mouse_move(move |event: &MouseMoveEvent, window, _| {
                let over = event.pressed_button.is_none()
                    && link_under(&hover_view, event.position).is_some();
                if hover_view.over_link.replace(over) != over {
                    window.refresh();
                }
            })
            .on_hover(move |hovered, window, _| {
                if !*hovered && leave_view.over_link.replace(false) {
                    window.refresh();
                }
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                press_view.cancel_pending_link();
                // A Cmd-press opens the link under it (OSC 8, or an
                // address in the text); otherwise it is left alone so
                // Cmd-dragging a pane never starts a text selection or
                // overwrites the clipboard on mouse-up.
                if event.modifiers.platform {
                    if let Some(url) = link_under(&press_view, event.position) {
                        open_link(&url, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                press_view.focus.focus(window, cx);
                press(&press_view, event, window);
            })
            .on_scroll(move |event: &ScrollEvent, _, _| {
                let moved = scroll_view.scrolled.get() + event.delta.pixel_delta(line).y / line;
                let lines = moved.trunc();
                scroll_view.scrolled.set(moved - lines);
                if lines != 0.
                    && let Some(session) = scroll_view.session()
                {
                    // The text moves from under the selection.
                    scroll_view.clear_selection();
                    // Wheel down shows older lines: up the scrollback.
                    session.scroll(-(lines as i32));
                }
            })
            .child(grid(view, typeface, background, foreground, selection))
            .child(hint)
            .into_any_element()
    }
}

/// Which backend runs the terminal, small and faint in its bottom corner,
/// clear of the grid's last row.
fn hint(backend: &'static str, muted: Hsla) -> impl IntoElement {
    div()
        .absolute()
        .bottom(px(1.))
        .right(px(PADDING))
        .text_size(px(9.))
        .line_height(px(PADDING - 1.))
        .text_color(muted.opacity(0.6))
        .child(backend)
}

/// The cell grid, fitted to the space it gets.
fn grid(
    view: Rc<TerminalView>,
    typeface: Typeface,
    background: Hsla,
    foreground: Hsla,
    selection: Hsla,
) -> impl IntoElement {
    let resize = view.clone();
    canvas(
        move |bounds, window, _| {
            let metrics = Metrics::measure(typeface, window);
            // A new grid moves text between rows and columns, so the
            // selection's cells no longer hold what was chosen.
            if let Some(session) = resize.session()
                && session.resize(metrics.fit(bounds))
            {
                resize.clear_selection();
            }
            metrics
        },
        move |bounds, metrics, window, cx| {
            // Still opening: its background alone, until the shell is there.
            let Some(session) = view.session() else {
                return;
            };
            let screen = session.screen();
            if let Some(draft) = view.draft.borrow_mut().as_mut() {
                draft.painted(&screen, Instant::now());
            }
            let origin = bounds.origin + point(px(PADDING), px(PADDING));
            view.grid.set(Some((origin, metrics.cell)));
            follow_pointer(&view, window);
            let focused = view.focus.is_focused(window);
            let painting = Painting {
                metrics: &metrics,
                origin,
                background,
                foreground,
            };
            for row in 0..screen.rows {
                painting.row(&screen, row, window, cx);
            }
            if let Some(selected) = *view.selection.borrow() {
                painting.selection(&selected, &screen, selection, window);
            }
            painting.cursor(&screen, focused, window);
            if screen.exited || screen.disconnected {
                let note = if screen.disconnected {
                    "[connection lost; press Enter to reconnect]"
                } else if view.exit_handled() {
                    "[the shell exited]"
                } else {
                    "[the shell exited; press Enter to start another]"
                };
                painting.note(note, &screen, window, cx);
            }
        },
    )
    .size_full()
}

/// The cell under `position`, held inside the screen so a drag past an
/// edge selects up to it.
fn spot_at(view: &TerminalView, screen: &Screen, position: Point<Pixels>) -> Option<Spot> {
    let (origin, cell) = view.grid.get()?;
    if screen.cols == 0 || screen.rows == 0 {
        return None;
    }
    let x = f32::from(position.x - origin.x) / f32::from(cell.width).max(1.);
    let y = f32::from(position.y - origin.y) / f32::from(cell.height).max(1.);
    // Clamped to the screen first, so the casts cannot truncate.
    Some(Spot {
        column: x.clamp(0., f32::from(screen.cols - 1)) as u16,
        row: y.clamp(0., f32::from(screen.rows - 1)) as u16,
    })
}

/// The cell directly under `position`, or `None` outside the painted grid
/// (such as the padding around it).
fn cell_at(view: &TerminalView, screen: &Screen, position: Point<Pixels>) -> Option<Spot> {
    let (origin, cell) = view.grid.get()?;
    if screen.cols == 0 || screen.rows == 0 {
        return None;
    }
    let width = f32::from(cell.width);
    let height = f32::from(cell.height);
    if width <= 0. || height <= 0. {
        return None;
    }
    let x = f32::from(position.x - origin.x) / width;
    let y = f32::from(position.y - origin.y) / height;
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.
        || y < 0.
        || x >= f32::from(screen.cols)
        || y >= f32::from(screen.rows)
    {
        return None;
    }
    Some(Spot {
        column: x as u16,
        row: y as u16,
    })
}

/// The web link (`http` or `https`) directly under `position`, if any.
fn link_under(view: &TerminalView, position: Point<Pixels>) -> Option<String> {
    let session = view.session()?;
    let screen = session.screen();
    let at = cell_at(view, &screen, position)?;
    screen
        .link_at(at.column, at.row)
        .filter(|url| moonframe_core::is_remote_url(url))
}

/// Opens `url` in the system browser only when it is a web address.
fn open_link(url: &str, cx: &mut App) {
    if moonframe_core::is_remote_url(url) {
        cx.open_url(url);
    }
}

/// Schedules a plain-click link open after [`DOUBLE_CLICK_DELAY`], so a second
/// click in a double-click cancels it and selects text instead.
fn schedule_link_open(view: &Rc<TerminalView>, url: String, window: &mut Window, cx: &mut App) {
    view.cancel_pending_link();
    let seq = view.pending_link_seq.get();
    let target = view.clone();
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(DOUBLE_CLICK_DELAY).await;
        let _ = cx.update(|_, cx| {
            if target.pending_link_seq.get() == seq {
                target.pending_link.borrow_mut().take();
                open_link(&url, cx);
            }
        });
    });
    *view.pending_link.borrow_mut() = Some(task);
}

/// A left press on the grid starts a selection: one click at a cell, two
/// its word, three its line.
fn press(view: &TerminalView, event: &MouseDownEvent, window: &mut Window) {
    let Some(session) = view.session() else {
        return;
    };
    let screen = session.screen();
    let Some(at) = spot_at(view, &screen, event.position) else {
        return;
    };
    *view.press_link.borrow_mut() = (event.click_count == 1)
        .then(|| link_under(view, event.position))
        .flatten();
    *view.selection.borrow_mut() = Some(Selection::press(&screen, at, event.click_count));
    view.selecting.set(true);
    window.refresh();
}

/// While the button that started a selection is held, the selection
/// follows the pointer, even outside the terminal; releasing it copies
/// what it chose.
fn follow_pointer(view: &Rc<TerminalView>, window: &mut Window) {
    let moved = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
        if phase != DispatchPhase::Bubble || !moved.selecting.get() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            moved.selecting.set(false);
            moved.press_link.borrow_mut().take();
            return;
        }
        let Some(session) = moved.session() else {
            return;
        };
        let screen = session.screen();
        let Some(to) = spot_at(&moved, &screen, event.position) else {
            return;
        };
        let mut selection = moved.selection.borrow_mut();
        if let Some(selection) = selection.as_mut() {
            selection.extend(&screen, to);
            if !selection.is_empty() {
                moved.press_link.borrow_mut().take();
            }
            window.refresh();
        }
    });
    let released = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble
            || event.button != MouseButton::Left
            || !released.selecting.replace(false)
        {
            return;
        }
        let pressed_url = released.press_link.borrow_mut().take();
        if let Some(text) = released.selected_text() {
            released.cancel_pending_link();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        } else if event.click_count == 1
            && let Some(pressed_url) = pressed_url
            && let Some(url) = link_under(&released, event.position)
            && url == pressed_url
        {
            // A plain single click on a link: delay opening until the
            // double-click window passes so double-clicking still selects.
            schedule_link_open(&released, url, window, cx);
        }
    });
}

/// The font a terminal draws in, from the stylesheet's `mono`.
struct Typeface {
    font: Font,
    size: Pixels,
    line: Pixels,
}

impl Typeface {
    fn new(mono: &MonoFont, family: &SharedString) -> Self {
        // The theme has already applied `mono.family`, or selected an
        // installed Nerd Font / platform monospace default. A hard-coded
        // macOS family falls back to proportional text on Linux.
        let mut font = font(family.clone());
        if let Some(weight) = mono.weight {
            font.weight = FontWeight(weight);
        }
        let fallbacks = mono
            .fallbacks
            .clone()
            .unwrap_or_else(|| FALLBACKS.iter().map(|name| (*name).to_owned()).collect());
        if !fallbacks.is_empty() {
            font.fallbacks = Some(FontFallbacks::from_fonts(fallbacks));
        }
        if mono.ligatures == Some(false) {
            font.features = FontFeatures::disable_ligatures();
        }
        let size = mono.size.unwrap_or(FONT_SIZE);
        Self {
            font,
            size: crate::zoom::px(size),
            line: crate::zoom::px((size * mono.line_height.unwrap_or(LINE)).round()),
        }
    }
}

/// The font and the size of one cell.
struct Metrics {
    font: Font,
    size: Pixels,
    cell: gpui_kit::Size<Pixels>,
}

impl Metrics {
    fn measure(typeface: Typeface, window: &Window) -> Self {
        let Typeface { font, size, line } = typeface;
        let width = window
            .text_system()
            .shape_line("M".into(), size, &[run(1, &font, black())], None)
            .width;
        Self {
            font,
            size,
            cell: gpui_kit::size(width, line),
        }
    }

    /// The grid that fits in `bounds`, inside the padding.
    fn fit(&self, bounds: Bounds<Pixels>) -> Size {
        let cells = |room: Pixels, cell: Pixels| {
            ((room - px(PADDING * 2.)) / cell)
                .floor()
                .clamp(1., f32::from(u16::MAX)) as u16
        };
        Size {
            cols: cells(bounds.size.width, self.cell.width),
            rows: cells(bounds.size.height, self.cell.height),
            cell_width: f32::from(self.cell.width).round() as u16,
            cell_height: f32::from(self.cell.height).round() as u16,
        }
    }
}

/// What painting one screen needs.
struct Painting<'a> {
    metrics: &'a Metrics,
    origin: Point<Pixels>,
    background: Hsla,
    foreground: Hsla,
}

impl Painting<'_> {
    fn at(&self, col: u16, row: u16) -> Point<Pixels> {
        self.origin
            + point(
                self.metrics.cell.width * f32::from(col),
                self.metrics.cell.height * f32::from(row),
            )
    }

    fn color(&self, color: Color, default: Hsla) -> Hsla {
        match color {
            Color::Default => default,
            Color::Rgb(r, g, b) => rgb(u32::from_be_bytes([0, r, g, b])).into(),
        }
    }

    /// One row, in runs of cells that look the same: backgrounds first,
    /// then the text of each run where its first cell is.
    fn row(&self, screen: &Screen, row: u16, window: &mut Window, cx: &mut App) {
        let cells = screen.row(row);
        let mut start = 0;
        while start < cells.len() {
            let first = cells[start];
            let mut end = start + 1;
            while end < cells.len() && same_look(&first, &cells[end]) {
                end += 1;
            }
            let (col, count) = (start as u16, (end - start) as u16);
            let origin = self.at(col, row);
            if first.bg != Color::Default {
                let width = self.metrics.cell.width * f32::from(count);
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, self.metrics.cell.height)),
                    self.color(first.bg, self.background),
                ));
            }
            let text: String = cells[start..end]
                .iter()
                .filter(|cell| !cell.spacer)
                .map(|cell| cell.ch)
                .collect();
            if !text.trim().is_empty() {
                let mut font = self.metrics.font.clone();
                if first.bold {
                    font.weight = FontWeight::BOLD;
                }
                if first.italic {
                    font.style = FontStyle::Italic;
                }
                let color = self.color(first.fg, self.foreground);
                let mut style = run(text.len(), &font, color);
                if first.underline {
                    style.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(color),
                        wavy: false,
                    });
                }
                if first.strike {
                    style.strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(color),
                    });
                }
                let shaped =
                    window
                        .text_system()
                        .shape_line(text.into(), self.metrics.size, &[style], None);
                let _ = shaped.paint(
                    origin,
                    self.metrics.cell.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            start = end;
        }
    }

    /// The selected cells, tinted over their text.
    fn selection(&self, selection: &Selection, screen: &Screen, tint: Hsla, window: &mut Window) {
        for (row, columns) in selection.rows(screen) {
            if row >= screen.rows || columns.is_empty() {
                continue;
            }
            let width = self.metrics.cell.width * f32::from(columns.end - columns.start);
            window.paint_quad(fill(
                Bounds::new(
                    self.at(columns.start, row),
                    size(width, self.metrics.cell.height),
                ),
                tint,
            ));
        }
    }

    /// A block when the terminal has focus, an outline when not.
    fn cursor(&self, screen: &Screen, focused: bool, window: &mut Window) {
        let Some((col, row)) = screen.cursor else {
            return;
        };
        let bounds = Bounds::new(self.at(col, row), self.metrics.cell);
        if focused {
            window.paint_quad(fill(bounds, self.foreground.opacity(0.45)));
        } else {
            window.paint_quad(outline(
                bounds,
                self.foreground.opacity(0.6),
                BorderStyle::Solid,
            ));
        }
    }

    /// A line under the screen's last row, such as why it stopped.
    fn note(&self, text: &str, screen: &Screen, window: &mut Window, cx: &mut App) {
        let row = screen.rows.saturating_sub(1);
        let shaped = window.text_system().shape_line(
            text.to_owned().into(),
            self.metrics.size,
            &[run(
                text.len(),
                &self.metrics.font,
                self.foreground.opacity(0.6),
            )],
            None,
        );
        let _ = shaped.paint(
            self.at(0, row),
            self.metrics.cell.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

/// Whether two neighbouring cells can be shaped as one run. A wide
/// character's spacer joins the run before it, which keeps the columns.
fn same_look(first: &Cell, next: &Cell) -> bool {
    next.spacer
        || (first.fg == next.fg
            && first.bg == next.bg
            && first.bold == next.bold
            && first.italic == next.italic
            && first.underline == next.underline
            && first.strike == next.strike
            && !next.ch.is_ascii_control()
            && next.ch.is_ascii() == first.ch.is_ascii())
}

fn run(len: usize, font: &Font, color: Hsla) -> TextRun {
    TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}
