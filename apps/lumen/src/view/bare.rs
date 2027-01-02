//! A borderless transcript with terminal-native colors and an inline command list.
use {super::*, crate::panels::SESSIONS};

impl Screen<'_> {
    pub(super) fn bare(&mut self, app: &Preview, height: u16) {
        let session = &SESSIONS[app.state.session];
        let model = &MODELS[app.model];
        let route = format!("{} · {} · {}", model.name, model.source, model.detail);
        let split = route.width() + 10 > self.width as usize;
        let bottom = height - 1 - u16::from(split);
        let commands = matches!(app.menu, Some(Menu::Commands | Menu::Files | Menu::Skills));
        let count = if commands {
            app.matches().count().clamp(1, 5) as u16
        } else {
            0
        };
        let prompt = bottom - 3 - count;
        let rule = "─".repeat(self.width as usize);
        self.put(0, prompt - 1, &rule, LINE);
        self.put(1, prompt, "›", IRIS);
        self.put(0, prompt + 1, &rule, LINE);
        let mut quitting = false;
        if commands {
            let prefix = match app.menu {
                Some(Menu::Files) => "@",
                Some(Menu::Skills) => "$",
                _ => "/",
            };
            self.field(3, prompt, &format!("{prefix}{}", app.query), "");
            quitting = self.suggestions(app, prompt + 2, count);
        } else {
            self.prompt(3, prompt, app);
        }
        #[cfg(feature = "fixture")]
        if let Some(client) = &app.fixture {
            self.put(1, bottom, "Local fixture · gpt-5.4 · Responses", DIM);
            for (y, (user, line)) in (0..prompt - 2).rev().zip(client.lines()) {
                self.put(
                    1,
                    y,
                    line,
                    if user {
                        IRIS
                    } else {
                        TEXT
                    },
                );
            }
            return;
        }
        let left_end = if self.width >= 65 {
            self.put(1, bottom - 1, session.source, DIM);
            self.put(21, bottom - 1, "offline preview", DIM);
            36
        } else {
            self.put(1, bottom - 1, "offline preview", DIM);
            16
        };
        if quitting {
            self.right(bottom - 1, "Enter quit  Esc back", DIM);
        } else {
            self.quit_hint(bottom - 1, left_end);
        }
        let usage = format!("{}%", app.state.context());
        if split {
            self.put(1, bottom, model.name, TEXT);
            self.put(
                1,
                bottom + 1,
                &format!("{} · {}", model.source, model.detail),
                DIM,
            );
            self.right(bottom, &usage, DIM);
        } else {
            let label = if route.width() + 17 > self.width as usize {
                usage
            } else {
                format!("{usage} context")
            };
            self.put(1, bottom, &label, DIM);
            self.right(bottom, &route, TEXT);
        }
        if !app.notice.is_empty() && prompt >= 3 {
            self.put(1, prompt - 2, app.notice, GOLD);
        }
        let mut end = prompt.saturating_sub(2);
        if app.first_run && app.menu.is_none() {
            let y = prompt - 3;
            if self.width >= 72 {
                self.put(1, y, "F2", Style::new().fg(IRIS).bold());
                self.put(4, y, "switch layouts", TEXT);
                self.put(20, y, "/theme", IRIS);
                self.put(27, y, "preview", TEXT);
                self.right(
                    y,
                    &crate::catalog::THEMES
                        .iter()
                        .map(|t| t.name)
                        .collect::<Vec<_>>()
                        .join(" · "),
                    DIM,
                );
            } else {
                self.put(1, y, "F2 switch layouts  ·  /theme preview", IRIS);
            }
            end = y.saturating_sub(1);
        }
        self.bare_history(app, end);
    }

    fn suggestions(&mut self, app: &Preview, y: u16, count: u16) -> bool {
        let offset = (app.selected + 1).saturating_sub(count as usize);
        let mut selected = None;
        for (i, (_, item)) in app.matches().enumerate().skip(offset).take(count as usize) {
            let row = y + (i - offset) as u16;
            let focused = i == app.selected;
            if focused {
                selected = Some(item);
                self.put(1, row, "›", IRIS);
            }
            self.put(
                3,
                row,
                item.name,
                if focused {
                    IRIS
                } else {
                    TEXT
                },
            );
            let column = 20;
            let fits =
                self.width as usize >= column + item.source.width() + item.detail.width() + 5;
            if fits {
                self.put(column as u16, row, item.source, DIM);
            }
            if self.width as usize >= item.name.width() + item.detail.width() + 8 {
                self.right(row, item.detail, DIM);
            }
        }
        if selected.is_none() {
            self.put(3, y, "No matches", DIM);
        }
        app.menu == Some(Menu::Commands)
            && selected.is_some_and(|item| crate::catalog::is_quit(item.name))
    }

    fn bare_history(&mut self, app: &Preview, end: u16) {
        let session = &SESSIONS[app.state.session];
        let mut rows = Vec::with_capacity(20);
        let mut push = |color: Color, text: &'static str| {
            let margin = if color == IRIS {
                4
            } else {
                2
            };
            let width = (self.width - margin) as usize;
            let mut line = text;
            let mut first = true;
            while line.width() > width {
                let mut cells = 0;
                let mut space = None;
                let mut cut = line.len();
                for (idx, word) in line.grapheme_indices(true) {
                    cells += word.width();
                    if word == " " {
                        space = Some(idx);
                    }
                    if cells > width {
                        cut = space.unwrap_or(idx);
                        break;
                    }
                }
                rows.push((color, &line[..cut], first));
                line = line[cut..].trim_start();
                first = false;
            }
            rows.push((color, line, first));
        };
        if app.state.session == 0 && end >= 15 {
            push(IRIS, "Why is search slow when I clear the input?");
            push(TEXT, "");
            push(
                TEXT,
                "Clearing the box sends a blank query to the provider.",
            );
            push(TEXT, "That fetches every result before the list clears.");
            push(TEXT, "");
        }
        push(IRIS, session.preview[0]);
        push(TEXT, "");
        if app.state.session == 0 {
            if app.tools_expanded {
                push(DIM, "read   src/search.rs");
                push(DIM, "edit   src/search.rs  +1");
                push(MINT, "+ if query.trim().is_empty() { return vec![]; }");
                push(DIM, "run    cargo test search");
                push(DIM, "✓ 8 passed, 0 failed  ·  ctrl o fold");
            } else {
                push(
                    DIM,
                    if self.width >= 53 {
                        "✓ src/search.rs +1  ·  8 passed  ·  ctrl o details"
                    } else {
                        "✓ src/search.rs +1  ·  8 passed"
                    },
                );
            }
            push(TEXT, "");
            push(
                TEXT,
                "Empty and whitespace-only searches now return locally.",
            );
            push(TEXT, "Other queries reach the provider unchanged.");
        } else {
            push(TEXT, session.preview[1]);
        }
        for (y, (color, text, first)) in (0..end).rev().zip(rows.into_iter().rev()) {
            if color == IRIS && first {
                self.put(1, y, "›", IRIS);
            }
            self.put(
                if color == IRIS {
                    3
                } else {
                    1
                },
                y,
                text,
                color,
            );
        }
    }
}
