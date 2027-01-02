use {
    super::*,
    crate::{
        backend::Retry,
        live::{Chat, Choice, Role},
    },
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

    // Provider namespaces can fill the entire row. Keep both the prefix
    // and the variant at the end visible, without changing the submitted ID.
    fn model_id(&mut self, x: u16, y: u16, id: &str, style: impl Into<Style>) {
        let room = usize::from(self.width.saturating_sub(x));
        let style = style.into();
        if room < 4 || id.len() <= room || id.width() <= room {
            self.put(x, y, id, style);
            return;
        }
        let head = room / 3;
        let mut left = room - head - 1;
        let mut tail = id.len();
        for (start, glyph) in id.grapheme_indices(true).rev() {
            let Some(rest) = left.checked_sub(glyph.width()) else {
                break;
            };
            left = rest;
            tail = start;
        }
        let w = self.width;
        let cut = x + head as u16;
        self.width = cut;
        self.put(x, y, id, style);
        self.width = w;
        self.put(cut, y, "…", DIM);
        self.put(cut + 1, y, &id[tail..], style);
    }

    fn transcript_rows(&mut self, chat: &Chat) {
        let w = self.width;
        let title = match self.layout {
            Layout::Bare => "lm",
            Layout::Dusk => "✳ lumen",
            Layout::Paper => "✳ Lumen",
            Layout::Studio => "◈ LUMEN",
        };
        self.put(2, 1, title, Style::new().fg(GOLD).bold());
        self.width = w.saturating_sub(chat.access.len() as u16 + 4);
        let current = chat.models.current();
        let active = chat.running_model().or(current);
        self.model_id(12, 1, active.unwrap_or("Codex"), TEXT);
        self.width = w;
        self.right(1, chat.access, MINT);
        if chat.pane_closed() {
            self.right(2, "F3 pane", MINT);
            self.width = w - 12;
        }
        self.put(2, 2, &chat.destination, DIM);
        self.width = w;
        if chat.at_trimmed_start() {
            self.put(2, 3, "Older rows discarded", GOLD);
        } else if let Some(next) = current
            && active != current
        {
            self.put(2, 3, "Next", DIM);
            self.width = w - 2;
            self.model_id(7, 3, next, IRIS);
            self.width = w;
        }
        if chat.models.needs_selection() {
            self.put(2, 3, "Model removed · Ctrl+K to choose", GOLD);
        } else if chat.ready() && chat.is_empty() && current.is_none() {
            self.put(
                2,
                5,
                chat.models.message().unwrap_or("Choose a model"),
                GOLD,
            );
            self.put(2, 6, "/model or Ctrl+K to choose a model", DIM);
        } else if chat.is_empty() && chat.ready() {
            self.put(2, 5, "New conversation", TEXT);
            self.put(2, 6, "/ commands · F1 help · Ctrl+K model", DIM);
        }
        let bottom = 4 + chat.visible_height();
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
    }

    pub(super) fn live(&mut self, chat: &Chat, draft: &str, h: u16, theme: Option<usize>) {
        let w = self.width;
        if !chat.overlay_visible(draft) {
            self.transcript_rows(chat);
        }
        let line = "─".repeat((w - 4) as usize);
        self.put(2, h - 5, &line, LINE);
        if chat.animating()
            && let Some((lit, gap)) = chat.dots()
        {
            // Move to the divider when the transcript fills its viewport.
            // Paging must cover every row even before the first delta.
            let y = (4 + chat.visible_height() + gap).min(h - 5);
            if y == h - 5 {
                self.put(3, y, "       ", LINE);
            }
            for dot in 0..3 {
                self.put(
                    4 + dot * 2,
                    y,
                    "•",
                    if dot == lit {
                        TEXT
                    } else {
                        LINE
                    },
                );
            }
        }
        self.put(2, h - 4, "›", IRIS);
        let hint = if chat.busy() {
            "Draft your next message"
        } else if chat.models.needs_selection() {
            "Choose a model first"
        } else if chat.ready() {
            "Ask Lumen"
        } else {
            "Connecting…"
        };
        let quitting = crate::catalog::is_quit(draft);
        let choices = chat.choices(draft);
        if theme.is_none() {
            self.choices(&choices, chat.command_index, h - 5);
        }
        let at = chat.cursor(draft);
        if draft.is_empty() && !chat.help && chat.models.picker.is_none() {
            self.field(4, h - 4, "", hint);
        } else {
            self.live_field(
                4,
                h - 4,
                draft,
                at,
                !chat.help && chat.models.picker.is_none(),
            );
        }
        self.put(2, h - 3, &line, LINE);
        if let Some(index) = theme {
            self.theme_picker(index, h);
            return;
        }
        if chat.help {
            self.live_help(h);
            return;
        }
        let Some(picker) = &chat.models.picker else {
            let status = if let Some(notice) = chat.notice {
                notice.message()
            } else if quitting {
                "Enter to quit"
            } else if crate::live::model_query(draft).is_some() {
                "Enter to choose a model"
            } else if !choices.is_empty() {
                "Enter run · Esc close"
            } else if let Some(hint) = chat.command_hint(draft) {
                self.put(2, h - 2, hint, GOLD);
                return;
            } else if chat.interrupted() && chat.pane_over_chat() {
                "Interrupted · Esc to view"
            } else if chat.interrupted() && chat.scroll > 0 {
                "Interrupted · End to view"
            } else if chat.interrupted() && draft.is_empty() {
                "Ctrl+R restore prompt"
            } else if chat.pane_over_chat() {
                if chat.busy() {
                    "Working · Esc hide pane"
                } else {
                    "Esc hide pane"
                }
            } else if chat.scroll > 0 {
                "History · End to follow"
            } else if let Some(reason) = chat.retry() {
                let hint = match reason {
                    Retry::RateLimit => "Rate limit · retrying · Esc stop",
                    Retry::Reconnect => "Reconnecting · Esc stop",
                };
                self.put(2, h - 2, hint, GOLD);
                return;
            } else if chat.busy() {
                "Working · Esc to stop"
            } else if !chat.ready() {
                if chat.is_empty() {
                    "Opening session…"
                } else {
                    "Session unavailable"
                }
            } else if chat.models.current().is_none() {
                "Ctrl+K to choose model"
            } else if w < 48 {
                "Enter send"
            } else {
                "Enter send · F2 layout"
            };
            let attention = chat.interrupted();
            self.put(
                2,
                h - 2,
                status,
                if attention {
                    GOLD
                } else {
                    DIM
                },
            );
            if chat.notice.is_none() {
                let paging = if chat.pane_over_chat() {
                    "PgUp pane"
                } else {
                    "PgUp history"
                };
                if w >= 88 {
                    self.put(29, h - 2, "Ctrl+K model", DIM);
                    self.put(44, h - 2, paging, DIM);
                    self.quit_hint(h - 2, 56);
                } else if w >= 70 {
                    self.put(29, h - 2, paging, DIM);
                    self.quit_hint(h - 2, 41);
                } else {
                    self.quit_hint(h - 2, 2 + status.width() as u16);
                }
            }
            return;
        };
        let popup = self.layout.modal(Menu::Model);
        let width = if popup {
            (w - 2).min(66)
        } else {
            w
        };
        let count = chat.models.filtered().len();
        let rows = chat.models.page_size(h);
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
        self.put(x, y + 2, "›", IRIS);
        if picker.query.is_empty() {
            self.field(x + 2, y + 2, "", "Filter models…");
        } else {
            self.live_field(x + 2, y + 2, &picker.query, picker.cursor(), true);
        }
        if let Some(warning) = picker.warning {
            self.put(x, y + 4, warning, GOLD);
            self.put(x, rect.bottom() - 2, "Ctrl+U Clear   Esc Close", IRIS);
            return;
        }
        if let Some(message) = chat.models.message() {
            let message = if chat.busy() && chat.models.loading() {
                "Loading models after this reply"
            } else {
                message
            };
            self.put(x, y + 4, message, TEXT);
            let keys = if chat.models.loading() {
                "Esc close"
            } else {
                "F5 retry    Esc close"
            };
            self.put(x, rect.bottom() - 2, keys, IRIS);
            return;
        }
        if chat.models.needs_selection() {
            self.put(x, y + 3, "Previous model unavailable", GOLD);
        }
        if count > 0 {
            self.right(y, &format!("{} / {count}", picker.selected + 1), DIM);
        }
        if count == 0 {
            self.put(x, y + 4, "No matching models", DIM);
            self.put(
                x,
                rect.bottom() - 2,
                "Ctrl+U Clear F5 Refresh Esc Close",
                IRIS,
            );
            return;
        }
        let start = (picker.selected / rows * rows).min(count.saturating_sub(rows));
        self.width -= 1;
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
            self.model_id(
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
        self.width += 1;
        self.put(
            x,
            rect.bottom() - 2,
            "↑↓ Move   Enter Apply   Esc Close",
            IRIS,
        );
        if count > rows {
            self.put(x, rect.bottom() - 3, "PgUp/Dn Page", DIM);
        }
        let refresh_row = if width >= 54 {
            rect.bottom() - 2
        } else {
            rect.bottom() - 3
        };
        self.right(refresh_row, "F5 Refresh", DIM);
    }

    fn live_help(&mut self, h: u16) {
        let gap = u16::from(h >= 17);
        let outer = self.modal_frame(
            Rect::new(0, 0, self.width, h),
            (self.width - 2).min(49),
            13 + 2 * gap,
        );
        let x = outer.x + 3;
        self.put(
            x,
            outer.y + 1,
            "Keyboard shortcuts",
            Style::new().fg(GOLD).bold(),
        );
        for (i, (keys, label)) in [
            ("/  Ctrl+P", "Commands if empty"),
            ("Ctrl+K", "Choose model"),
            ("F2  /theme", "Change theme"),
            ("F3", "Toggle agent pane"),
            ("← →  Del", "Edit draft"),
            ("Ctrl+A/E", "Start / end"),
            ("Ctrl+W/U", "Erase word / draft"),
            ("Ctrl+R", "Restore prompt"),
            ("PgUp/Dn", "History or overlay"),
            ("Ctrl+C/Q", "Quit"),
        ]
        .iter()
        .enumerate()
        {
            let row = outer.y + 2 + gap + i as u16;
            self.put(x, row, keys, IRIS);
            self.put(x + 13, row, label, TEXT);
        }
        self.put(outer.right() - 12, outer.y + 1, "Esc close", MINT);
    }

    fn live_field(&mut self, left: u16, y: u16, draft: &str, at: usize, focused: bool) {
        use std::borrow::Cow;
        // Measure the original graphemes first so a long paste only
        // needs substitutions in the visible slice on each keystroke.
        fn cells_for(glyph: &str) -> usize {
            match glyph {
                "\r\n" | "\n" | "\r" | "\t" => 1,
                _ => glyph.width(),
            }
        }
        fn display(s: &str) -> Cow<'_, str> {
            if s.contains(['\n', '\r', '\t']) {
                Cow::Owned(
                    crate::live::draft_chars(s)
                        .map(|ch| match ch {
                            '\n' => '↵',
                            '\t' => '→',
                            _ => ch,
                        })
                        .collect(),
                )
            } else {
                Cow::Borrowed(s)
            }
        }
        let (before, after) = draft.split_at(at);
        let room = usize::from(self.width - left - 4);
        let reserve = after
            .graphemes(true)
            .take(room / 3)
            .map(cells_for)
            .sum::<usize>()
            .min(room / 3);
        let mut cells = 0;
        let mut start = before.len();
        for (i, glyph) in before.grapheme_indices(true).rev() {
            let width = cells_for(glyph);
            if cells + width > room - reserve {
                break;
            }
            start = i;
            cells += width;
        }
        let style = if focused {
            TEXT
        } else {
            DIM
        };
        if start > 0 {
            self.put(left - 1, y, "…", DIM);
        }
        self.put(left, y, &display(&before[start..]), style);
        let x = left + cells as u16;
        if focused {
            self.put(x, y, "▏", GOLD);
        }
        let right = x + u16::from(focused);
        let mut available = usize::from(self.width - 3 - right);
        let mut end = after.len();
        if end > available {
            for (i, glyph) in after.grapheme_indices(true) {
                let Some(remaining) = available.checked_sub(cells_for(glyph)) else {
                    end = i;
                    break;
                };
                available = remaining;
            }
        }
        self.put(right, y, &display(&after[..end]), style);
        if end < after.len() {
            self.put(self.width - 3, y, "…", DIM);
        }
    }
}
