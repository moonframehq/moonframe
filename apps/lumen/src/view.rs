use {
    ratatui::{
        Frame,
        buffer::Buffer,
        layout::Rect,
        style::{Color, Style},
    },
    ratatui_braille_bar::BrailleBar,
    unicode_segmentation::UnicodeSegmentation,
    unicode_width::UnicodeWidthStr,
};

use crate::{
    Preview,
    catalog::{Item, MODELS, Menu},
};

// keep-sorted start
mod bare;
mod layouts;
#[cfg(feature = "headless")]
mod live;
mod modal;
#[cfg(feature = "headless")]
mod pane;
mod panels;
mod report;
// keep-sorted end
use layouts::Layout;

const ADD: Color = Color::Rgb(26, 49, 47);
const BG: Color = Color::Rgb(19, 21, 28);
const TRAY: Color = Color::Rgb(31, 34, 45);
const ACTIVE: Color = Color::Rgb(49, 55, 78);
const LINE: Color = Color::Rgb(65, 70, 87);
const TEXT: Color = Color::Rgb(231, 232, 240);
const DIM: Color = Color::Rgb(161, 168, 190);
const GOLD: Color = Color::Rgb(255, 201, 119);
const MINT: Color = Color::Rgb(116, 219, 184);
const IRIS: Color = Color::Rgb(182, 174, 255);

struct Screen<'a> {
    buf: &'a mut Buffer,
    width: u16,
    layout: Layout,
}

impl Screen<'_> {
    fn put(&mut self, x: u16, y: u16, text: &str, style: impl Into<Style>) {
        let mut style = style.into();
        if matches!(self.layout, Layout::Bare) && style.fg == Some(DIM) {
            style = style.fg(Color::Reset).dim();
        } else {
            style.fg = style.fg.map(|color| self.layout.color(color));
        }
        self.buf
            .set_stringn(x, y, text, self.width.saturating_sub(x) as usize, style);
    }

    fn right(&mut self, y: u16, text: &str, color: Color) {
        self.put(
            self.width.saturating_sub(text.width() as u16 + 3),
            y,
            text,
            color,
        );
    }

    fn quit_hint(&mut self, y: u16, left_end: u16) {
        let room = usize::from(self.width.saturating_sub(left_end + 4));
        for hint in [
            "/quit  Ctrl+C or Ctrl+Q",
            "Quit Ctrl+C / Ctrl+Q",
            "Ctrl+C/Q quit",
            "Ctrl+C quit",
        ] {
            if hint.len() <= room {
                self.right(y, hint, DIM);
                return;
            }
        }
    }

    fn strip(&mut self, y: u16, height: u16, color: Color) {
        self.buf.set_style(
            Rect::new(2, y, self.width - 4, height),
            Style::new().bg(self.layout.color(color)),
        );
    }

    fn field(&mut self, x: u16, y: u16, text: &str, hint: &str) {
        if text.is_empty() {
            self.put(x, y, "▏", GOLD);
            self.put(x + 1, y, hint, DIM);
            return;
        }
        let mut space = (self.width - x - 4) as usize;
        let mut start = text.len();
        for (idx, ch) in text.grapheme_indices(true).rev() {
            let Some(left) = space.checked_sub(ch.width()) else {
                break;
            };
            start = idx;
            space = left;
        }
        let tail = &text[start..];
        self.put(x, y, tail, TEXT);
        self.put(x + tail.width() as u16, y, "▏", GOLD);
    }

    fn backdrop(&mut self, app: &Preview, end: u16) {
        if app.state.session == 0 {
            self.transcript(end);
        } else if end >= 7 {
            self.description(
                3,
                4,
                crate::panels::SESSIONS[app.state.session].preview,
                TEXT,
                end,
            );
        }
    }

    fn transcript(&mut self, end: u16) {
        let rows = [
            (IRIS, "You"),
            (
                TEXT,
                "Skip empty queries before calling the search provider.",
            ),
            (DIM, ""),
            (GOLD, "Lumen"),
            (
                TEXT,
                "I found the call in search(). It runs on every keystroke.",
            ),
            (DIM, ""),
            (MINT, "✓  Read     src/search.rs"),
            (MINT, "✓  Edited   src/search.rs   +1"),
            (DIM, ""),
            (DIM, "  41    fn search(query: &str) -> Vec<Hit> {"),
            (
                MINT,
                "  42  +     if query.trim().is_empty() { return vec![]; }",
            ),
            (DIM, "  43        provider.search(query)"),
            (DIM, ""),
            (MINT, "✓  Ran      cargo test search    8 passed"),
            (DIM, ""),
            (
                TEXT,
                "Empty and whitespace-only searches now return locally.",
            ),
            (
                TEXT,
                "The provider still receives the original text for other queries.",
            ),
        ];
        let available = end.saturating_sub(4) as usize;
        let start = rows.len().saturating_sub(available);
        for (idx, (color, text)) in rows.iter().enumerate().skip(start) {
            let y = 4 + (idx - start) as u16;
            if text.contains("  +  ") {
                self.strip(y, 1, ADD);
            }
            if matches!(*text, "You" | "Lumen") {
                self.put(3, y, text, Style::new().fg(*color).bold());
            } else if let Some(tool) = text.strip_prefix("✓  ") {
                let (label, rest) = tool.split_once(' ').unwrap_or_default();
                self.put(3, y, "✓", MINT);
                self.put(6, y, label, TEXT);
                self.put(15, y, rest.trim_start(), DIM);
            } else {
                self.put(3, y, text, *color);
            }
        }
    }

    fn prompt(&mut self, x: u16, y: u16, app: &Preview) {
        if app.menu.is_some_and(|menu| self.layout.modal(menu)) {
            self.put(x, y, &app.draft, TEXT);
            return;
        }
        if app.menu == Some(Menu::Theme) && !app.theme_navigated {
            let hint = "Press the left or right arrow key to preview a theme.";
            let text = if self.width >= x + hint.len() as u16 + 2 {
                hint
            } else {
                "Press ← or → to preview themes"
            };
            self.put(x, y, text, Style::new().fg(GOLD).bold());
            return;
        }
        if matches!(self.layout, Layout::Bare) {
            if !app.draft.is_empty() {
                self.field(x, y, &app.draft, "");
                return;
            }
            self.put(x, y, "▏", IRIS);
            let text = if self.width >= 56 {
                "Ask   @ files   $ skills   / menu   PgUp history"
            } else {
                "Ask anything or type /"
            };
            self.put(x + 2, y, text, DIM);
            return;
        }
        self.field(x - 1, y, &app.draft, "Ask a follow-up…");
    }

    fn composer(&mut self, y: u16, app: &Preview) {
        self.strip(y, 5, TRAY);
        for row in y..y + 5 {
            self.put(2, row, "▎", IRIS);
        }
        self.put(4, y + 1, "›", IRIS);
        self.prompt(7, y + 1, app);
        let model = &MODELS[app.model];
        let route = format!("{}  ·  {}", model.source, model.detail);
        self.put(4, y + 3, model.name, Style::new().fg(IRIS).bold());
        let x = 6 + model.name.width() as u16;
        let end = x + route.width() as u16;
        if end + 3 <= self.width {
            self.put(x, y + 3, &route, DIM);
        } else {
            self.right(y + 3, model.detail, DIM);
            self.put(4, y + 4, model.source, DIM);
        }
        if self.width >= end + 29 {
            self.meter(self.width - 27, y + 3, 11, app.state.context(), MINT);
            self.right(y + 3, &format!("{}% context ", app.state.context()), DIM);
        }
        if !app.notice.is_empty() {
            self.put(3, y + 6, app.notice, GOLD);
            return;
        }
        self.put(3, y + 6, "/ commands", DIM);
        let shortcuts = match self.width {
            90.. => "@ files   $ skills   ctrl k model   F2 layout",
            68.. => "ctrl k model   F2 layout",
            53.. => "F2 layout",
            _ => "",
        };
        self.put(17, y + 6, shortcuts, DIM);
        self.quit_hint(y + 6, 17 + shortcuts.len() as u16);
    }

    fn theme_picker(&mut self, selected: usize, h: u16) {
        use crate::catalog::THEMES;
        let bg = self.layout.color(ACTIVE);
        for y in h - 2..h {
            for x in 0..self.width {
                let cell = &mut self.buf[(x, y)];
                cell.reset();
                cell.set_bg(bg);
            }
        }

        // Keep names stationary while the arrows move with the preview.
        let accent = Style::new().fg(GOLD).bold();
        let mut x = 1;
        for (index, theme) in THEMES.iter().enumerate() {
            let width = theme.name.width() as u16;
            if index == selected {
                self.put(x, h - 2, "←", accent);
                self.put(x + 2, h - 2, theme.name, accent);
                self.put(x + 3 + width, h - 2, "→", accent);
            } else {
                self.put(x + 2, h - 2, theme.name, DIM);
            }
            x += width + 5;
        }
        let description = THEMES[selected].source;
        if self.width >= x + description.width() as u16 + 5 {
            self.right(h - 2, description, TEXT);
        }

        let (previous, next, gap) = if self.width >= 60 {
            ("Previous theme", "Next theme", 3)
        } else {
            ("Prev", "Next", 2)
        };
        let mut x = 1;
        for (key, action) in [
            ("←", previous),
            ("→", next),
            ("Enter", "Apply"),
            ("Esc", "Cancel"),
        ] {
            self.put(x, h - 1, key, accent);
            x += key.width() as u16 + 1;
            self.put(x, h - 1, action, TEXT);
            x += action.len() as u16 + gap;
        }
    }

    fn picker(&mut self, y: u16, app: &Preview, menu: Menu, count: u16) {
        self.strip(y, count + 4, TRAY);
        self.put(4, y + 1, menu.title(), Style::new().fg(GOLD).bold());
        if menu == Menu::Approval {
            self.put(4, y + 2, "$ cargo test --workspace", TEXT);
        } else if menu.searchable() && self.width >= 53 {
            self.field(26, y + 1, &app.query, "Type to filter…");
        } else if matches!(menu, Menu::Api | Menu::Login) && self.width >= 53 {
            let label = if cfg!(feature = "headless") && menu == Menu::Login {
                "Codex live · others demo "
            } else {
                "Preview only "
            };
            self.right(y + 1, label, DIM);
        } else if !app.query.is_empty() {
            self.field(5, y + 2, &app.query, "");
        }
        let rows = Rect::new(2, y + 3, self.width - 4, count);
        let focused = self.picker_rows(app, menu, rows);
        let quitting = menu == Menu::Commands
            && focused.is_some_and(|item| crate::catalog::is_quit(item.name));
        let action = match menu {
            Menu::Commands if quitting => "quit",
            Menu::Jobs => "stop",
            Menu::Permissions => "cycle",
            Menu::Mcp => "toggle",
            Menu::Files => "attach",
            Menu::Usage | Menu::Context => "close",
            Menu::Shortcuts if focused.is_some_and(|item| item.next.is_some()) => "open",
            Menu::Shortcuts => "close",
            _ => "select",
        };
        self.put(
            3,
            y + count + 5,
            &format!("↑↓ move    enter {action}    esc back"),
            DIM,
        );
        if !quitting {
            self.quit_hint(y + count + 5, 38);
        }
    }

    // Both presentations use the same selection, scrolling and row contents.
    fn picker_rows(&mut self, app: &Preview, menu: Menu, area: Rect) -> Option<&'static Item> {
        let offset = (app.selected + 1).saturating_sub(area.height as usize);
        let mut current = None;
        let x = area.x + 4;
        let right = area.right() - 2;
        let column = x + if menu == Menu::Commands {
            15
        } else {
            22
        };
        for (n, (index, item)) in app
            .matches()
            .enumerate()
            .skip(offset)
            .take(area.height as usize)
        {
            let row = area.y + (n - offset) as u16;
            let focused = n == app.selected;
            if focused {
                current = Some(item);
                self.buf.set_style(
                    Rect::new(area.x, row, area.width, 1),
                    Style::new().bg(self.layout.color(ACTIVE)),
                );
                self.put(area.x + 2, row, "›", IRIS);
            }
            let selected = (menu == Menu::Model && index == app.model)
                || (menu == Menu::Resume && index == app.state.session);
            let style = Style::new().fg(TEXT);
            self.put(
                x,
                row,
                item.name,
                if focused {
                    style.bold()
                } else {
                    style
                },
            );
            let mut end = x + item.name.width() as u16;
            if selected {
                self.put(end + 1, row, "✓", MINT);
                end += 2;
            }
            let detail = app.state.status(menu, index, item);
            let at = right.saturating_sub(detail.width() as u16);
            if column >= end + 2 && column + item.source.width() as u16 + 2 <= at {
                self.put(column, row, item.source, DIM);
            }
            if at > end {
                self.put(
                    at,
                    row,
                    detail,
                    if selected {
                        MINT
                    } else {
                        IRIS
                    },
                );
            }
        }
        if current.is_none() {
            self.put(area.x + 3, area.y, "No matches", DIM);
        }
        current
    }

    fn description(&mut self, x: u16, y: u16, lines: &[&str], color: Color, end: u16) {
        use ratatui::widgets::{Paragraph, Widget, Wrap};
        let area = Rect::new(x, y, self.width - x - 2, end.saturating_sub(y));
        Paragraph::new(lines.join("\n"))
            .style(self.layout.color(color))
            .wrap(Wrap { trim: true })
            .render(area, self.buf);
    }

    fn details(&mut self, app: &Preview, menu: Menu, end: u16) {
        if menu == Menu::Model && end >= 5 {
            self.backdrop(app, end - 2);
            if let Some((_, model)) = app.matches().nth(app.selected) {
                let note = model.billing_note();
                self.put(3, end - 1, model.source, GOLD);
                if self.width >= 60 {
                    self.right(end - 1, note, DIM);
                }
            }
            return;
        }
        if end < 11 {
            self.backdrop(app, end);
            return;
        }
        if matches!(menu, Menu::Context | Menu::Compact | Menu::Usage) {
            self.report(app, menu, end);
            return;
        }
        let Some((index, item)) = app.matches().nth(app.selected) else {
            self.backdrop(app, end);
            return;
        };
        let y = 4 + (end - 11) / 2;
        let x = if self.width >= 80 {
            5
        } else {
            3
        };
        match menu {
            Menu::Resume | Menu::Files | Menu::Jobs | Menu::Mcp => {
                self.put(x, y, item.name, Style::new().fg(GOLD).bold());
                let status = app.state.status(menu, index, item);
                if self.width > 50 {
                    self.right(y, status, IRIS);
                }
                let lines: &[&str] = match (menu, status) {
                    (Menu::Jobs, "Stopped") => &["Job stopped. No more work is queued."],
                    (Menu::Mcp, "Offline") => &["Disconnected. Tools unavailable."],
                    _ => item.preview,
                };
                self.description(x, y + 2, lines, TEXT, end);
            },
            Menu::Permissions => {
                self.put(x, y, "Workspace rules  /  moonframe", GOLD);
                self.put(x, y + 2, item.name, TEXT);
                self.put(x, y + 3, item.source, DIM);
                let status = app.state.status(menu, index, item);
                for (n, label) in ["Ask", "Allow", "Deny"].iter().enumerate() {
                    self.put(
                        x + 10 * n as u16,
                        y + 5,
                        &format!(
                            "{} {label}",
                            if status == *label {
                                "●"
                            } else {
                                "○"
                            }
                        ),
                        if status == *label {
                            MINT
                        } else {
                            DIM
                        },
                    );
                }
            },
            Menu::Login => {
                self.put(x, y, item.name, GOLD);
                self.put(x, y + 2, item.preview[0], Style::new().fg(TEXT).bold());
                self.description(x, y + 4, &item.preview[1..], DIM, end);
            },
            Menu::Api => {
                self.put(x, y, item.name, GOLD);
                self.put(x, y + 4, "Environment variable", IRIS);
                self.put(x, y + 5, item.source, MINT);
                self.put(
                    x,
                    y + 2,
                    "Only the variable name is saved in your profile.",
                    TEXT,
                );
            },
            Menu::Skills => {
                self.put(
                    x,
                    y,
                    &format!("${}", item.name),
                    Style::new().fg(IRIS).bold(),
                );
                self.description(x, y + 2, item.preview, TEXT, end - 1);
                if self.width >= 72 {
                    self.put(
                        x,
                        y + 5,
                        "Enter adds this skill to your draft. You can edit before sending.",
                        DIM,
                    );
                }
            },
            _ => self.backdrop(app, end),
        }
    }

    fn codex(&mut self, h: u16, _app: &Preview) {
        use crate::catalog::DEVICE_URL;
        let x = if self.width >= 48 {
            4
        } else {
            2
        };
        let y = (h - 11) / 2;
        self.put(x, y, "OpenAI Codex", Style::new().fg(GOLD).bold());
        self.put(
            x,
            y + 2,
            "Sign in with ChatGPT",
            Style::new().fg(TEXT).bold(),
        );
        #[cfg(feature = "headless")]
        let show_link = _app
            .codex
            .as_ref()
            .is_none_or(|login| matches!(login.stage, crate::codex::Stage::Waiting(_)));
        #[cfg(not(feature = "headless"))]
        let show_link = true;
        if show_link {
            self.put(x, y + 3, "Open on your phone or computer", DIM);
            self.put(x, y + 4, DEVICE_URL, IRIS);
        }
        #[cfg(feature = "headless")]
        {
            use crate::codex::{Mode, Stage};
            let storage = match _app.codex_mode {
                #[cfg(unix)]
                Mode::Saved => "Saves login in ~/.lumen/codex.json",
                Mode::Temporary => "Session only · no login saved",
            };
            let action = match _app.codex.as_ref().map(|login| &login.stage) {
                None => {
                    self.put(x, y + 6, "Codex chat · no workspace access", TEXT);
                    self.put(x, y + 7, storage, DIM);
                    "Enter sign in   Esc back"
                },
                Some(Stage::Requesting) => {
                    self.put(x, y + 6, "Connecting to Codex…", TEXT);
                    self.put(x, y + 7, storage, DIM);
                    "Esc cancel"
                },
                Some(Stage::Waiting(code)) => {
                    self.put(x, y + 6, "Enter this code on that page", TEXT);
                    self.put(x, y + 7, code, Style::new().fg(MINT).bold());
                    self.put(x, y + 8, "Expires in 15 min · keep it private", DIM);
                    self.put(x, y + 9, storage, DIM);
                    "Waiting for approval…   Esc cancel"
                },
                Some(Stage::Failed(reason)) => {
                    self.put(x, y + 6, reason, GOLD);
                    "Enter retry   Esc back"
                },
            };
            self.put(x, y + 10, action, DIM);
        }
        #[cfg(not(feature = "headless"))]
        {
            self.put(x, y + 6, "Offline build · no code requested", GOLD);
            self.put(x, y + 7, "Build lm with --features headless", TEXT);
            self.put(x, y + 8, "Then run lm --codex", TEXT);
            self.put(x, y + 10, "Esc back", DIM);
        }
        if self.width >= 64 {
            self.right(y + 10, "Ctrl+C or Ctrl+Q quit", DIM);
        }
    }

    fn login(&mut self, y: u16, item: &Item) {
        self.strip(y, 7, TRAY);
        self.put(4, y + 1, item.name, Style::new().fg(GOLD).bold());
        let (action, detail) = match item.detail {
            "Device code" => (
                "Device code    DEMO-ONLY",
                "Open the provider’s verification page on any device.",
            ),
            "Metered" | "Custom" => (
                item.source,
                "Environment reference only. Never paste a key into chat.",
            ),
            _ => (
                "http://localhost:11434/v1",
                "Local only. Cloud fallback is off.",
            ),
        };
        self.put(4, y + 3, action, IRIS);
        self.description(4, y + 5, &[detail], TEXT, y + 7);
        self.put(
            3,
            y + 8,
            "esc back    Demo only · no credentials accepted",
            DIM,
        );
    }
}

pub(super) fn fits((width, height): (u16, u16)) -> bool {
    width >= 40 && height >= 13
}

pub fn draw(frame: &mut Frame, app: &Preview) {
    let area = frame.area();
    let (width, h) = (area.width, area.height);
    let layout = Layout::current(app);
    let mut screen = Screen {
        buf: frame.buffer_mut(),
        width,
        layout,
    };
    screen
        .buf
        .set_style(area, Style::new().bg(layout.color(BG)));
    if !fits((width, h)) {
        screen.put(0, 0, "40×13 needed · Ctrl+C quit", TEXT);
        return;
    }
    if let Some(report) = &app.report {
        screen.issue(report, h);
        return;
    }
    #[cfg(feature = "headless")]
    if let Some(chat) = &app.live {
        screen.width = chat.pane.chat_width(width);
        screen.live(chat, &app.draft, h, app.preview_theme());
        if !chat.pane_over_chat() || chat.overlay_visible(&app.draft) {
            screen.pane(&chat.pane, (width, h));
        }
        return;
    }
    if app.codex_panel() {
        screen.codex(h, app);
        return;
    }
    if app.history.open {
        screen.history(app, h);
        return;
    }
    let Some(menu) = app.menu else {
        screen.chat(app, h);
        return;
    };
    if matches!(layout, Layout::Bare) && matches!(menu, Menu::Commands | Menu::Files | Menu::Skills)
    {
        screen.bare(app, h);
        return;
    }
    if menu == Menu::Theme {
        screen.chat(app, h);
        screen.width = width;
        screen.theme_picker(app.selected, h);
        return;
    }
    if layout.modal(menu) && app.login_step.is_none() {
        screen.chat(app, h);
        screen.width = width;
        screen.modal(app, menu, area);
        return;
    }
    screen.header(app);
    let top = if let Some(step) = app.login_step {
        screen.login(h - 10, step);
        h - 10
    } else {
        let count = (menu.entries().len() as u16).min(h - 10);
        screen.picker(h - count - 7, app, menu, count);
        h - count - 7
    };
    screen.details(app, menu, top.saturating_sub(1));
}
