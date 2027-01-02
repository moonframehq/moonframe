use {
    super::*,
    crate::live::{Chat, Choice, Role},
};

impl Screen<'_> {
    /// Commands that match the draft, ending just above `bottom`.
    fn choices(&mut self, choices: &[Choice], selected: usize, bottom: u16) {
        use ratatui::widgets::{Clear, Widget};
        if choices.is_empty() {
            return;
        }
        let top = bottom - choices.len() as u16;
        let area = Rect::new(2, top - 1, self.width - 4, choices.len() as u16 + 1);
        Clear.render(area, self.buf);
        self.buf
            .set_style(area, Style::new().bg(self.layout.color(BG)));
        self.put(2, top - 1, &"─".repeat(area.width.into()), LINE);
        for (i, choice) in choices.iter().enumerate() {
            let y = top + i as u16;
            let mut name = Style::new().fg(TEXT);
            if i == selected {
                self.strip(y, 1, ACTIVE);
                self.put(2, y, "›", IRIS);
                name = Style::new().fg(IRIS).bold();
            }
            self.put(4, y, choice.name, name);
            self.put(14, y, choice.detail, DIM);
            if usize::from(self.width) >= 20 + choice.detail.width() + choice.key.width() {
                self.right(y, choice.key, DIM);
            }
        }
    }

    pub(super) fn live(&mut self, chat: &Chat, draft: &str, h: u16) {
        let w = self.width;
        let title = match self.layout {
            Layout::Bare => "lm",
            Layout::Dusk => "✳ lumen",
            Layout::Paper => "✳ Lumen",
            Layout::Studio => "◈ LUMEN",
        };
        self.put(2, 1, title, Style::new().fg(GOLD).bold());
        self.width = w.saturating_sub(chat.access.len() as u16 + 4);
        self.put(12, 1, chat.models.current().unwrap_or("Codex"), TEXT);
        self.width = w;
        self.right(1, chat.access, MINT);
        if chat.pane_closed() {
            self.right(2, "F3 pane", MINT);
            self.width = w - 12;
        }
        self.put(2, 2, &chat.destination, DIM);
        self.width = w;
        if chat.ready() && chat.models.current().is_none() {
            self.put(
                2,
                5,
                chat.models.message().unwrap_or("Choose a model"),
                GOLD,
            );
            self.put(2, 6, "/model or Ctrl+K to choose a model", DIM);
        } else if chat.is_empty() && chat.ready() {
            self.put(2, 5, "New conversation", TEXT);
            self.put(2, 6, "Enter sends · Ctrl+K changes model", DIM);
        }
        let bottom = 4 + chat.visible_height();
        if let Some((lit, gap)) = chat.dots() {
            // They hold the row where the reply will start.
            for dot in 0..3 {
                let color = if dot == lit {
                    TEXT
                } else {
                    LINE
                };
                self.put(4 + dot * 2, bottom + gap, "•", color);
            }
        }
        for (y, (role, text, first)) in (4..bottom).rev().zip(chat.visible()) {
            let (prefix, color) = match role {
                Role::User => ("›", IRIS),
                Role::Assistant => ("·", TEXT),
                Role::Tool => ("✓", MINT),
                Role::Error => ("!", GOLD),
            };
            if first && !text.is_empty() {
                self.put(2, y, prefix, color);
            }
            self.put(4, y, text, color);
        }
        let line = "─".repeat((w - 4) as usize);
        self.put(2, h - 5, &line, LINE);
        self.put(2, h - 4, "›", IRIS);
        let hint = if chat.busy() {
            "Draft your next message"
        } else if chat.ready() {
            "Ask Lumen"
        } else {
            "Connecting…"
        };
        let quitting = crate::catalog::is_quit(draft);
        let choices = chat.choices(draft);
        self.choices(&choices, chat.completion.selected, h - 5);
        let display;
        let draft = if draft.contains(['\n', '\r', '\t']) {
            display = draft
                .replace('\n', "↵")
                .replace('\r', "␍")
                .replace('\t', "→");
            &display
        } else {
            draft
        };
        if chat.models.picker.is_some() {
            self.put(4, h - 4, draft, DIM);
        } else {
            self.field(4, h - 4, draft, hint);
        }
        self.put(2, h - 3, &line, LINE);
        let status = if let Some(message) = chat.notice {
            message
        } else if quitting {
            "Enter to quit"
        } else if crate::live::model_query(draft).is_some() {
            "Enter to choose a model"
        } else if !choices.is_empty() {
            "Enter run · Esc close"
        } else if chat.scroll > 0 {
            "History · End to follow"
        } else if chat.busy() {
            "Working · Esc to stop"
        } else if !chat.ready() {
            if chat.is_empty() {
                "Opening session…"
            } else {
                "Session unavailable"
            }
        } else if w < 48 {
            "Enter send"
        } else {
            "Enter send · F2 layout"
        };
        self.put(2, h - 2, status, DIM);
        if chat.notice.is_none() {
            if w >= 88 {
                self.put(29, h - 2, "Ctrl+K model   PgUp history", DIM);
                self.quit_hint(h - 2, 56);
            } else if w >= 70 {
                self.put(29, h - 2, "PgUp history", DIM);
                self.quit_hint(h - 2, 41);
            } else {
                self.quit_hint(h - 2, 2 + status.width() as u16);
            }
        }
        if let Some(picker) = &chat.models.picker {
            let popup = self.layout.modal(Menu::Model);
            let width = if popup {
                (w - 2).min(66)
            } else {
                w
            };
            let count = chat.models.filtered().len();
            let rows = count.clamp(3, 8).min((h - 9) as usize);
            let height = rows as u16 + 8;
            let rect = if popup {
                self.modal_frame(Rect::new(0, 0, w, h), width, height)
            } else {
                let area = Rect::new(0, h - height, w, height);
                use ratatui::widgets::{Clear, Widget};
                Clear.render(area, self.buf);
                self.buf
                    .set_style(area, Style::new().bg(self.layout.color(TRAY)));
                area
            };
            self.width = rect.right() - 1;
            let x = rect.x + 3;
            let y = rect.y + 1;
            self.put(x, y, "Choose a model", Style::new().fg(GOLD).bold());
            if let Some(message) = chat.models.message() {
                self.put(x, y + 2, message, TEXT);
                self.put(x, rect.bottom() - 2, "F5 retry    Esc close", IRIS);
                return;
            }
            if count > 0 {
                self.right(y, &format!("{} / {count}", picker.selected + 1), DIM);
            }
            self.put(x, y + 2, "›", IRIS);
            self.field(x + 2, y + 2, &picker.query, "Filter models…");
            if count == 0 {
                self.put(x, y + 4, "No matching models", DIM);
            }
            let start = (picker.selected + 1).saturating_sub(rows);
            for (offset, id) in chat.models.filtered().skip(start).take(rows).enumerate() {
                let row = y + 4 + offset as u16;
                let selected = start + offset == picker.selected;
                if selected {
                    self.buf.set_style(
                        Rect::new(rect.x + 1, row, width - 2, 1),
                        Style::new().bg(self.layout.color(ACTIVE)),
                    );
                    self.put(x, row, "›", IRIS);
                }
                if chat.models.current() == Some(id) {
                    self.put(x + 2, row, "✓", MINT);
                }
                self.put(
                    x + 4,
                    row,
                    id,
                    if selected {
                        Style::new().fg(TEXT).bold()
                    } else {
                        Style::new().fg(TEXT)
                    },
                );
            }
            self.put(
                x,
                rect.bottom() - 2,
                "↑↓ Move   Enter Apply   Esc Close",
                IRIS,
            );
            if width >= 54 {
                self.right(rect.bottom() - 2, "F5 Refresh", DIM);
            }
        }
    }
}
