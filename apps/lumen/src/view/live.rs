use super::*;
use crate::live::{Chat, Role};

impl Screen<'_> {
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
        self.put(12, 1, &chat.model, TEXT);
        self.width = w;
        self.right(1, chat.access, MINT);
        self.put(2, 2, &chat.destination, DIM);
        let rows = usize::from(h - 9);
        let end = chat
            .rows
            .len()
            .saturating_sub(chat.scroll)
            .max(rows)
            .min(chat.rows.len());
        let start = end.saturating_sub(rows);
        if chat.rows.is_empty() && chat.ready {
            self.put(2, 5, "New conversation", TEXT);
            self.put(2, 6, "Enter sends · F2 changes the layout", DIM);
        }
        for (y, (role, text, first)) in (4..h - 5).zip(chat.rows.range(start..end)) {
            let (prefix, color) = match role {
                Role::User => ("›", IRIS),
                Role::Assistant => ("·", TEXT),
                Role::Tool => ("✓", MINT),
                Role::Error => ("!", GOLD),
            };
            if *first && !text.is_empty() {
                self.put(2, y, prefix, color);
            }
            self.put(4, y, text, color);
        }
        let line = "─".repeat((w - 4) as usize);
        self.put(2, h - 5, &line, LINE);
        self.put(2, h - 4, "›", IRIS);
        let hint = if chat.busy() {
            "Draft your next message"
        } else if chat.ready {
            "Ask Lumen"
        } else {
            "Connecting…"
        };
        self.field(4, h - 4, draft, hint);
        self.put(2, h - 3, &line, LINE);
        let status = if chat.scroll > 0 {
            "History · End to follow"
        } else if chat.busy() {
            "Working · Esc to stop"
        } else if !chat.ready {
            if chat.rows.is_empty() {
                "Opening session…"
            } else {
                "Session unavailable"
            }
        } else {
            "Enter send · F2 layout"
        };
        self.put(2, h - 2, status, DIM);
        if w >= 52 {
            self.right(h - 2, "PgUp history · Ctrl C quit", DIM);
        }
    }
}
