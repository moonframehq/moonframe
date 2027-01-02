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
mod panels;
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

    fn strip(&mut self, y: u16, height: u16, color: Color) {
        self.buf.set_style(
            Rect::new(2, y, self.width - 4, height),
            Style::new().bg(self.layout.color(color)),
        );
    }

    fn field(&mut self, x: u16, y: u16, text: &str, hint: &str) {
        if text.is_empty() {
            self.put(x, y, hint, DIM);
            self.put(
                if hint.is_empty() {
                    x
                } else {
                    x - 1
                },
                y,
                "▏",
                GOLD,
            );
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

    fn composer(&mut self, y: u16, app: &Preview) {
        self.strip(y, 5, TRAY);
        for row in y..y + 5 {
            self.put(2, row, "▎", IRIS);
        }
        self.put(4, y + 1, "›", IRIS);
        self.field(7, y + 1, &app.draft, "Ask a follow-up…");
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
        if self.width >= 68 {
            self.put(
                17,
                y + 6,
                "@ files   $ skills   ctrl k model   F2 layout",
                DIM,
            );
        }
        if !(68..78).contains(&self.width) {
            self.right(y + 6, "ctrl c quit", DIM);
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
            self.right(y + 1, "Preview only ", DIM);
        } else if !app.query.is_empty() {
            self.field(5, y + 2, &app.query, "");
        }
        let offset = (app.selected + 1).saturating_sub(count as usize);
        let mut empty = true;
        for (n, (index, item)) in app.matches().enumerate().skip(offset).take(count as usize) {
            empty = false;
            let row = y + 3 + (n - offset) as u16;
            let focused = n == app.selected;
            if focused {
                self.strip(row, 1, ACTIVE);
                self.put(4, row, "›", IRIS);
            }
            let selected = (menu == Menu::Model && index == app.model)
                || (menu == Menu::Resume && index == app.state.session);
            let detail = app.state.status(menu, index, item);
            let name = if selected {
                format!("{} ✓", item.name)
            } else {
                item.name.to_owned()
            };
            self.put(
                6,
                row,
                &name,
                if focused {
                    Style::new().fg(TEXT).bold()
                } else {
                    Style::new().fg(TEXT)
                },
            );
            if self.width >= 28 + item.source.width() as u16 + detail.width() as u16 + 6 {
                self.put(28, row, item.source, DIM);
            }
            if self.width >= 11 + name.width() as u16 + detail.width() as u16 {
                self.right(
                    row,
                    &format!("{} ", detail),
                    if selected {
                        MINT
                    } else {
                        IRIS
                    },
                );
            }
        }
        if empty {
            self.put(5, y + 3, "No matches", DIM);
        }
        let action = match menu {
            Menu::Jobs => "stop",
            Menu::Permissions => "cycle",
            Menu::Mcp => "toggle",
            Menu::Files => "attach",
            Menu::Usage | Menu::Context => "close",
            _ => "select",
        };
        self.put(
            3,
            y + count + 5,
            &format!("↑↓ move    enter {action}    esc back"),
            DIM,
        );
        if self.width >= 62 {
            self.right(y + count + 5, "ctrl c quit", DIM);
        }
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
                let note = match model.detail {
                    "API key" => "API key · billed by usage",
                    "Membership" => "Membership · plan limits apply",
                    _ => "Local · cloud fallback off",
                };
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

    fn login(&mut self, y: u16, item: &Item) {
        self.strip(y, 7, TRAY);
        self.put(4, y + 1, item.name, Style::new().fg(GOLD).bold());
        let (action, detail) = match item.detail {
            "Browser" => (
                "Continue in browser",
                "Sign in with your membership and return here.",
            ),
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
    if width < 40 || h < 13 {
        screen.put(0, 0, "Need 40×13 · ctrl c quit", TEXT);
        return;
    }
    #[cfg(feature = "headless")]
    if let Some(chat) = &app.live {
        screen.live(chat, &app.draft, h);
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
        screen.buf.set_style(
            Rect::new(0, h - 2, width, 2),
            Style::new().bg(layout.color(ACTIVE)),
        );
        screen.put(0, h - 2, &" ".repeat(width.into()), TEXT);
        screen.put(0, h - 1, &" ".repeat(width.into()), TEXT);
        let mut x = 1;
        for (i, theme) in menu.entries().iter().enumerate() {
            screen.put(
                x,
                h - 2,
                &format!(
                    "{} {}",
                    if app.selected == i {
                        "●"
                    } else {
                        "○"
                    },
                    theme.name
                ),
                if app.selected == i {
                    GOLD
                } else {
                    DIM
                },
            );
            x += theme.name.width() as u16 + 4;
        }
        screen.put(1, h - 1, "← → preview   enter apply   esc cancel", DIM);
        if width >= x + 28 {
            screen.right(h - 2, menu.entries()[app.selected].source, TEXT);
        }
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
