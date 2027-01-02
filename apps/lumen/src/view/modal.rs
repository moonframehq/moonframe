//! Centered pickers share the inline menu's state and key handling.
use {
    super::*,
    ratatui::widgets::{Block, BorderType, Clear, Widget},
};

impl Screen<'_> {
    pub(super) fn modal_frame(&mut self, area: Rect, width: u16, height: u16) -> Rect {
        let outer = Rect::new(
            (area.width - width) / 2,
            (area.height - height) / 2,
            width,
            height,
        );
        self.buf.set_style(area, Style::new().dim());
        // Leave a one-cell gutter so cut-off text never touches the border.
        let gutter = Rect::new(outer.x - 1, outer.y, width + 2, height);
        Clear.render(gutter, self.buf);
        self.buf
            .set_style(gutter, Style::new().bg(self.layout.color(BG)));
        Block::bordered()
            .border_type(match self.layout {
                Layout::Studio => BorderType::Plain,
                _ => BorderType::Rounded,
            })
            .border_style(Style::new().fg(self.layout.color(LINE)))
            .style(Style::new().bg(self.layout.color(TRAY)))
            .render(outer, self.buf);

        outer
    }

    pub(super) fn modal(&mut self, app: &Preview, menu: Menu, area: Rect) {
        let width = (area.width - 2).min(72);
        let total = app.matches().count();
        let count = (menu.entries().len() as u16).min(9).min(area.height - 9);
        // Reserve a stable list height while filtering. Use any remaining
        // space for a preview of the focused skill, session or file.
        let lines = match menu {
            Menu::Files => 4,
            Menu::Skills | Menu::Resume => 2,
            Menu::Model | Menu::Api | Menu::Login => 1,
            Menu::Commands if width < 68 => 1,
            _ => 0,
        };
        let extra = if lines > 0 && area.height >= count + 10 + lines {
            lines + 1
        } else {
            0
        };
        let height = count + 8 + extra;
        let outer = self.modal_frame(area, width, height);
        // Clip fields and right-aligned text at the inside of the frame.
        let mut panel = Screen {
            width: outer.right() - 1,
            layout: self.layout,
            buf: self.buf,
        };
        let x = outer.x + 3;
        let y = outer.y + 1;
        panel.put(x, y, menu.title(), Style::new().fg(GOLD).bold());
        if total > 0 {
            panel.right(y, &format!("{} / {total}", app.selected + 1), DIM);
        }
        if menu.searchable() {
            let (prefix, hint) = match menu {
                Menu::Commands => ("/", "Search commands…"),
                Menu::Files => ("@", "Find a file…"),
                Menu::Skills => ("$", "Find a skill…"),
                Menu::Shortcuts => ("›", "Search keys or actions…"),
                _ => ("›", "Type to filter…"),
            };
            panel.put(x, y + 2, prefix, IRIS);
            panel.field(x + 2, y + 2, &app.query, hint);
        } else {
            let note = match menu {
                Menu::Approval => "$ cargo test --workspace",
                Menu::Login if cfg!(feature = "headless") => "Codex live · others demo",
                _ => "Demo only · no credentials accepted",
            };
            panel.put(x, y + 2, note, TEXT);
        }
        let rows = Rect::new(outer.x + 1, y + 4, width - 2, count);
        let selected = panel.picker_rows(app, menu, rows);
        if extra > 0
            && let Some(item) = selected
        {
            let top = rows.bottom() + 1;
            match menu {
                Menu::Model => panel.put(x, top, item.billing_note(), DIM),
                Menu::Login => panel.put(x, top, item.preview[0], DIM),
                Menu::Files | Menu::Skills | Menu::Resume => {
                    panel.description(x, top, item.preview, DIM, top + lines)
                },
                _ => panel.put(x, top, item.source, DIM),
            }
        }
        let footer = outer.bottom() - 2;
        let action = match menu {
            Menu::Commands if selected.is_some_and(|item| crate::catalog::is_quit(item.name)) => {
                "Quit"
            },
            Menu::Shortcuts | Menu::Commands => "Open",
            Menu::Files => "Attach",
            Menu::Skills => "Insert",
            _ => "Select",
        };
        let key = Style::new().fg(IRIS).bold();
        if total > 0 {
            panel.put(x, footer, "↑↓", key);
            panel.put(x + 3, footer, "Move", TEXT);
            if menu != Menu::Shortcuts || selected.is_some_and(|item| item.next.is_some()) {
                panel.put(x + 9, footer, "Enter", key);
                panel.put(x + 15, footer, action, TEXT);
            }
        }
        panel.put(x + 23, footer, "Esc", key);
        panel.put(
            x + 27,
            footer,
            if menu == Menu::Api {
                "Back"
            } else {
                "Close"
            },
            TEXT,
        );
        if menu == Menu::Commands && width >= 54 {
            panel.right(footer, "F1 Shortcuts", IRIS);
        }
    }
}
