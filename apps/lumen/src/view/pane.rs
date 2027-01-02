//! Themes frame the agent's sections differently and share their content.
use {
    super::*,
    crate::pane::{Mark, Pane, Place, Row, WIDTH},
    ratatui::widgets::{Clear, Widget},
};

impl Screen<'_> {
    pub(super) fn pane(&mut self, pane: &Pane, size: (u16, u16)) {
        let place = pane.place(size.0);
        if place == Place::Hidden {
            return;
        }
        let h = pane.height(size);
        let left = if place == Place::Over {
            // A narrow split would show only fragments of the chat on the left.
            let area = Rect::new(0, 0, size.0, h);
            Clear.render(area, self.buf);
            self.buf
                .set_style(area, Style::new().bg(self.layout.color(BG)));
            (size.0 - WIDTH) / 2
        } else {
            size.0 - WIDTH
        };
        self.width = left + WIDTH;
        let tray = Style::new().bg(self.layout.color(TRAY));
        let edge = match self.layout {
            Layout::Studio => {
                self.buf.set_style(Rect::new(left, 0, WIDTH, h), tray);
                None
            },
            Layout::Dusk => {
                let card = Rect::new(left, 1, WIDTH - 2, h - 2);
                self.buf.set_style(card, tray);
                Some(("▏", IRIS))
            },
            Layout::Bare | Layout::Paper => Some(("│", LINE)),
        };
        if let Some((glyph, color)) = edge {
            for y in 1..h - 1 {
                self.put(left, y, glyph, color);
            }
        }
        if matches!(self.layout, Layout::Dusk) {
            self.width -= 1;
        }
        let x = left + 3;
        for (y, row) in (2..).zip(pane.visible(size)) {
            self.pane_row(x, y, row);
        }
        let footer = match (pane.overflows(size), place) {
            (false, _) => "F3  hide pane",
            (true, Place::Over) => "↑↓ scroll  PgUp/Dn  F3 hide",
            _ => "↑↓ scroll   F3 hide",
        };
        let inset = if matches!(self.layout, Layout::Dusk) {
            3
        } else {
            2
        };
        self.put(x, h - inset, footer, DIM);
    }

    fn pane_row(&mut self, x: u16, y: u16, row: &Row) {
        match row {
            Row::Blank => {},
            Row::Bar(percent) => self.meter(x, y, self.width - 3 - x, *percent, MINT),
            Row::Field { label, value } => {
                self.put(x, y, label, DIM);
                self.right(y, value, TEXT);
            },
            Row::Heading { title, side } => {
                let style = match self.layout {
                    Layout::Bare => Style::new().fg(TEXT).bold(),
                    Layout::Paper => Style::new().fg(GOLD),
                    _ => Style::new().fg(GOLD).bold(),
                };
                self.put(x, y, title, style);
                self.right(y, side, DIM);
            },
            Row::Line {
                mark,
                indent,
                text,
                dim,
            } => {
                if let Some(mark) = mark {
                    let (glyph, color) = match mark {
                        Mark::Alert => ("!", GOLD),
                        Mark::Doing => ("●", GOLD),
                        Mark::Done => ("✓", MINT),
                        Mark::Item => ("·", DIM),
                        Mark::Todo => ("○", DIM),
                    };
                    self.put(x, y, glyph, color);
                }
                self.put(
                    x + indent,
                    y,
                    text,
                    if *dim {
                        DIM
                    } else {
                        TEXT
                    },
                );
            },
        }
    }
}
