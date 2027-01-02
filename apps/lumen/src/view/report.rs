//! The pages of `/report`. They cover the chat, so nothing behind redraws.
use {
    super::*,
    crate::report::{Kind, Report, Review, Status, one_line},
    ratatui::widgets::{Paragraph, Widget, Wrap},
};

impl Screen<'_> {
    pub(super) fn issue(&mut self, report: &Report, h: u16) {
        let x = if self.width >= 48 {
            4
        } else {
            2
        };
        let Some(review) = &report.review else {
            self.issue_text(report, x, h);
            return;
        };
        if review.show_link {
            self.issue_link(review, h);
            return;
        }
        self.issue_review(report, review, x, h);
    }

    fn issue_text(&mut self, report: &Report, x: u16, h: u16) {
        self.put(
            x,
            1,
            "Report an issue with Lumen",
            Style::new().fg(GOLD).bold(),
        );
        self.put(x, 3, "›", IRIS);
        self.field(x + 2, 3, &one_line(&report.text), match report.kind {
            Kind::Bug => "What went wrong?",
            Kind::Idea => "What would help?",
        });
        let rows = [
            (Some(Kind::Bug), "Bug", "Something is broken"),
            (Some(Kind::Idea), "Idea", "Something new or better"),
            (None, "Ask", "Lumen drafts from chat"),
        ];
        let focused = (!report.ask).then_some(report.kind);
        let count = 2 + usize::from(report.can_ask);
        for (y, (kind, name, detail)) in (5..).zip(rows.into_iter().take(count)) {
            let mut style = Style::new().fg(TEXT);
            if kind == focused {
                self.strip(y, 1, ACTIVE);
                self.put(x, y, "›", IRIS);
                style = style.bold();
            }
            self.put(x + 2, y, name, style);
            self.put(x + 8, y, detail, DIM);
        }
        self.put(x, 9, "Issues are public · leave out secrets", GOLD);
        let keys = if report.ask {
            "↑↓ Choose   Enter Ask   Esc Close"
        } else {
            "↑↓ Choose   Enter Review   Esc Close"
        };
        self.put(x, h - 2, keys, IRIS);
    }

    fn issue_review(&mut self, report: &Report, review: &Review, x: u16, h: u16) {
        let title = match report.kind {
            Kind::Bug => "Review your bug report",
            Kind::Idea => "Review your idea",
        };
        self.put(x, 1, title, Style::new().fg(GOLD).bold());
        self.put(x, 2, "Only this goes into the public form", DIM);
        let mut y = 4;
        for (_, label, value) in &review.details {
            self.put(x, y, label, DIM);
            // The smallest window needs two rows for the system.
            let rows = self.wrapped(x + 9, y, value, 2);
            y += rows;
        }
        if !review.details.is_empty() && h >= 18 {
            y += 1;
        }
        let room = h - 4 - y;
        if review.text.is_empty() {
            self.put(x, y, "You describe it on GitHub", DIM);
        } else if self.wrapped(x, y, &review.text, room) > room {
            self.put(x, y + room - 1, "… the rest is in the link too", DIM);
        }
        if report.by_agent {
            self.put(x, h - 4, "Drafted from chat · check for secrets", GOLD);
        } else {
            self.put(x, h - 4, "No chat, files, model or account", MINT);
        }
        let (note, color) = match review.status {
            Status::Opening => ("Opening GitHub · submit it there", TEXT),
            Status::Failed => ("No browser opened · use the link", GOLD),
            Status::Copied => ("Copied, if your terminal allows it", TEXT),
            Status::Reviewing if review.cut => ("Too long for a link · the end is cut", GOLD),
            Status::Reviewing => ("Nothing is posted until you submit", DIM),
        };
        self.put(x, h - 3, note, color);
        let keys = match (report.browser, review.status) {
            (true, Status::Opening) => "C Copy link   Esc Close",
            (true, Status::Copied) => "Enter Open   C Copy link   Esc Close",
            (true, _) => "Enter Open   C Copy link   Esc Back",
            (false, Status::Copied) => "Enter Link   C Copy link   Esc Close",
            (false, _) => "Enter Link   C Copy link   Esc Back",
        };
        self.put(x, h - 2, keys, IRIS);
    }

    /// Nothing beside the link, so that selecting its rows copies only it.
    fn issue_link(&mut self, review: &Review, h: u16) {
        self.put(
            0,
            0,
            "Open this link on your computer",
            Style::new().fg(GOLD).bold(),
        );
        let width = usize::from(self.width);
        // The address is ASCII: everything else in it is encoded.
        let rows = review.link.as_bytes().chunks(width);
        if rows.len() > usize::from(h - 5) {
            self.put(0, 2, "It is longer than this window.", TEXT);
            self.put(0, 3, "Press C to copy it, or enlarge.", TEXT);
        } else {
            for (y, row) in (2..).zip(rows) {
                self.put(0, y, std::str::from_utf8(row).unwrap_or_default(), TEXT);
            }
        }
        if review.status == Status::Copied {
            self.put(0, h - 2, "Copied, if your terminal allows it", TEXT);
        }
        self.put(0, h - 1, "C Copy link   Esc Back", IRIS);
    }

    /// Draw at most `room` rows and return how many the text takes, counting
    /// no further than one row past the room.
    fn wrapped(&mut self, x: u16, y: u16, text: &str, room: u16) -> u16 {
        let width = (self.width - x - 2).min(76);
        let mut scratch = Buffer::empty(Rect::new(0, 0, width, room + 1));
        let paragraph = Paragraph::new(text).wrap(Wrap { trim: false });
        (&paragraph).render(scratch.area, &mut scratch);
        let used = scratch
            .content
            .chunks(width.into())
            .rposition(|row| row.iter().any(|cell| cell.symbol() != " "))
            .map_or(1, |row| row as u16 + 1);
        paragraph
            .style(Style::new().fg(self.layout.color(TEXT)))
            .render(Rect::new(x, y, width, room), self.buf);
        used
    }
}
