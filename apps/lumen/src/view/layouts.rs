use {
    super::*,
    crate::{
        catalog::THEMES,
        panels::{JOBS, SESSIONS},
    },
};

#[derive(Clone, Copy)]
pub(super) enum Layout {
    // keep-sorted start
    Bare,
    Dusk,
    Paper,
    Studio,
    // keep-sorted end
}

impl Layout {
    pub(super) fn current(app: &Preview) -> Self {
        let idx = if app.menu == Some(Menu::Theme) {
            app.selected
        } else {
            app.state.theme
        };
        #[cfg(feature = "headless")]
        let idx = app.preview_theme().unwrap_or(idx);
        match THEMES[idx].name {
            "Bare" => Self::Bare,
            "Paper" => Self::Paper,
            "Studio" => Self::Studio,
            _ => Self::Dusk,
        }
    }

    pub(super) fn modal(self, menu: Menu) -> bool {
        matches!(self, Self::Dusk | Self::Studio)
            && matches!(
                menu,
                Menu::Api
                    | Menu::Approval
                    | Menu::Commands
                    | Menu::Files
                    | Menu::Login
                    | Menu::Model
                    | Menu::Resume
                    | Menu::Shortcuts
                    | Menu::Skills
            )
    }

    pub(super) fn color(self, color: Color) -> Color {
        use Color::Rgb;
        match self {
            Self::Dusk => color,
            Self::Bare => match color {
                BG | TRAY | TEXT | ADD | ACTIVE => Color::Reset,
                IRIS | GOLD => Color::Cyan,
                MINT => Color::Green,
                LINE | DIM => Color::DarkGray,
                _ => color,
            },
            Self::Paper => match color {
                BG => Rgb(249, 246, 237),
                TRAY => Rgb(239, 234, 221),
                ACTIVE => Rgb(224, 218, 199),
                TEXT => Rgb(45, 44, 40),
                DIM => Rgb(102, 99, 90),
                GOLD => Rgb(176, 64, 30),
                IRIS => Rgb(31, 87, 123),
                MINT => Rgb(11, 112, 86),
                LINE => Rgb(195, 189, 172),
                ADD => Rgb(221, 236, 221),
                _ => color,
            },
            Self::Studio => match color {
                BG => Rgb(12, 22, 29),
                TRAY => Rgb(21, 36, 45),
                ACTIVE => Rgb(31, 59, 70),
                TEXT => Rgb(222, 239, 243),
                DIM => Rgb(146, 173, 185),
                GOLD => Rgb(188, 236, 112),
                IRIS => Rgb(106, 206, 242),
                MINT => Rgb(89, 222, 185),
                LINE => Rgb(49, 74, 84),
                ADD => Rgb(19, 56, 49),
                _ => color,
            },
        }
    }
}

impl Screen<'_> {
    pub(super) fn header(&mut self, app: &Preview) {
        let title = match self.layout {
            Layout::Bare => {
                self.right(1, "offline preview", DIM);
                return;
            },
            Layout::Dusk => "✳ lumen",
            Layout::Paper => "✳ Lumen",
            Layout::Studio => "◈ LUMEN",
        };
        self.put(3, 1, title, Style::new().fg(GOLD).bold());
        if self.width >= 55 {
            self.put(14, 1, SESSIONS[app.state.session].source, DIM);
        }
        self.right(1, "offline preview", DIM);
        self.put(2, 2, &"─".repeat((self.width - 4) as usize), LINE);
    }

    fn sidebar(&mut self, app: &Preview, h: u16) {
        let x = self.width - 23;
        self.buf.set_style(
            Rect::new(x - 2, 0, 25, h),
            Style::new().bg(self.layout.color(TRAY)),
        );
        self.put(x, 1, "Workspace", Style::new().fg(GOLD).bold());
        self.put(x, 3, "moonframe", TEXT);
        self.put(
            x,
            4,
            SESSIONS[app.state.session]
                .source
                .split_once(" · ")
                .unwrap()
                .1,
            IRIS,
        );
        self.put(x, 6, "Changes", DIM);
        let file = if app.state.session == 0 {
            "src/search.rs"
        } else {
            "No edits"
        };
        self.put(x, 7, file, TEXT);
        self.put(
            x + 18,
            7,
            if app.state.session == 0 {
                "+1"
            } else {
                "—"
            },
            MINT,
        );
        self.put(x, 9, "Jobs", DIM);
        for (i, job) in JOBS.iter().enumerate() {
            let row = 10 + i as u16;
            let (mark, color) = match app.state.status(Menu::Jobs, i, job) {
                "Done" => ("✓", MINT),
                "Stopped" => ("■", DIM),
                _ => ("●", GOLD),
            };
            self.put(x, row, mark, color);
            self.put(x + 2, row, job.name, TEXT);
        }
        self.put(x, 14, "Context", DIM);
        self.put(x + 16, 14, &format!("{}%", app.state.context()), TEXT);
        self.meter(x, 15, 20, app.state.context(), MINT);
        self.put(x, 17, "Account", DIM);
        let model = &MODELS[app.model];
        self.put(x, 18, model.name, IRIS);
        self.put(x, 19, model.source, TEXT);
        self.put(x, 20, model.detail, DIM);
        self.put(x, h - 2, "F2  change layout", DIM);
        self.width -= 25;
    }

    fn timeline(&mut self, app: &Preview, end: u16) {
        let session = &SESSIONS[app.state.session];
        let rows = [
            ("10:41", DIM, "You"),
            ("", TEXT, session.preview[0]),
            ("", DIM, ""),
            ("10:42", GOLD, "Lumen"),
            (
                "",
                TEXT,
                "I found the call in search(). It runs on every keystroke.",
            ),
            ("", DIM, ""),
            ("read", DIM, "src/search.rs"),
            ("edit", MINT, "src/search.rs   +1"),
            ("", DIM, "41    fn search(query: &str) -> Vec<Hit> {"),
            (
                "",
                MINT,
                "42  +     if query.trim().is_empty() { return vec![]; }",
            ),
            ("", DIM, "43        provider.search(query)"),
            ("", DIM, ""),
            ("test", MINT, "cargo test search    ✓ 8 passed"),
            ("", DIM, ""),
            ("", TEXT, session.preview[1]),
        ];
        let start = rows.len().saturating_sub(end.saturating_sub(4) as usize);
        for (i, (label, color, line)) in rows.into_iter().skip(start).enumerate() {
            let y = 4 + i as u16;
            self.put(3, y, label, DIM);
            if line.starts_with("42  +") {
                self.buf.set_style(
                    Rect::new(11, y, self.width - 13, 1),
                    Style::new().bg(self.layout.color(ADD)),
                );
            }
            if matches!(line, "You" | "Lumen") {
                self.put(
                    12,
                    y,
                    line,
                    Style::new()
                        .fg(if line == "You" {
                            IRIS
                        } else {
                            GOLD
                        })
                        .bold(),
                );
            } else {
                self.put(12, y, line, color);
            }
        }
    }

    pub(super) fn chat(&mut self, app: &Preview, h: u16) {
        if matches!(self.layout, Layout::Bare) {
            self.bare(app, h);
            return;
        }
        let wide = matches!(self.layout, Layout::Studio) && self.width >= 92 && h >= 24;
        if wide {
            self.sidebar(app, h);
        }
        self.header(app);
        let paper = matches!(self.layout, Layout::Paper) && self.width >= 78 && h >= 20;
        let top = if paper || wide {
            h - 6
        } else {
            h - 8
        };
        if app.state.session != 0 {
            let session = &SESSIONS[app.state.session];
            self.put(3, 4, session.name, IRIS);
            if top >= 11 {
                self.description(
                    3,
                    6,
                    &[session.preview[0], "", session.preview[1]],
                    TEXT,
                    top,
                );
            }
        } else if paper {
            self.timeline(app, top - u16::from(!app.notice.is_empty()));
        } else {
            self.transcript(top - 1);
        }
        if !paper && !wide {
            self.composer(top, app);
            return;
        }
        if paper {
            self.put(2, top, &"─".repeat((self.width - 4) as usize), LINE);
            self.put(3, top + 2, "›", GOLD);
            self.prompt(7, top + 2, app);
            let model = &MODELS[app.model];
            let summary = format!("{}  ·  {}  ·  {}", model.name, model.source, model.detail);
            self.put(3, top + 4, &summary, IRIS);
            self.right(
                top + 4,
                &format!("{}%  / menu  F2", app.state.context()),
                DIM,
            );
            self.quit_hint(top + 5, 0);
        } else {
            self.strip(top, 3, TRAY);
            self.put(4, top + 1, "❯", GOLD);
            self.prompt(8, top + 1, app);
            let shortcuts = if self.width >= 80 {
                "/ commands    @ files    $ skills    ctrl r resume"
            } else {
                "/ commands    @ files    $ skills"
            };
            self.put(3, top + 4, shortcuts, DIM);
            self.quit_hint(top + 4, 3 + shortcuts.len() as u16);
        }
        if !app.notice.is_empty() {
            self.put(3, top - 1, app.notice, GOLD);
        }
    }
}
