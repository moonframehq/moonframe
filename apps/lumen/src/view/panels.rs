use super::*;

impl Screen<'_> {
    pub(super) fn meter(&mut self, x: u16, y: u16, width: u16, percent: u16, color: Color) {
        let bar = BrailleBar::new(percent as f64, 100.)
            .fill_color(self.layout.color(color))
            .empty_color(self.layout.color(LINE))
            .into_line(width.into());
        self.buf.set_line(x, y, &bar, width);
    }

    pub(super) fn report(&mut self, app: &Preview, menu: Menu, end: u16) {
        let y = 4 + (end - 11) / 2;
        let x = 4;
        let used = app.state.context();
        let w = self.width - 8;
        let heading = Style::new().fg(TEXT).bold();
        let row = &menu.entries()[app.selected];
        if menu == Menu::Compact {
            self.put(
                x,
                y,
                &format!("{used}k now   →   10k after summary"),
                heading,
            );
            self.meter(x, y + 2, w, used, IRIS);
            self.meter(x, y + 3, w, 10, MINT);
            self.description(x, y + 5, row.preview, DIM, end);
            return;
        }
        if menu == Menu::Usage {
            self.put(x, y, "Personal plan  /  Work API", heading);
            for (i, item) in menu.entries().iter().enumerate() {
                let line = y + 2 + i as u16 * 2;
                let value = item.detail.trim_end_matches('%').parse().unwrap_or(25);
                self.put(x, line, item.name, DIM);
                self.meter(
                    21,
                    line,
                    self.width - 34,
                    value,
                    if i == app.selected {
                        GOLD
                    } else {
                        MINT
                    },
                );
                self.right(line, item.detail, TEXT);
            }
            return;
        }
        self.put(x, y, &format!("{used}k of 100k tokens used"), heading);
        if self.width >= 60 {
            self.right(y, &format!("{}k available", 100 - used), MINT);
        }
        self.meter(x, y + 2, w, used, MINT);
        let amount = app.state.status(menu, app.selected, row);
        self.put(x, y + 4, &format!("{}  ·  {amount} tokens", row.name), IRIS);
        self.put(x, y + 5, row.source, DIM);
    }
}
