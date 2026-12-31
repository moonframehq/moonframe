//! `app:settings`: the pages of the app's Settings, whose window and
//! navigation the host draws. An agent opens one, or shows the user the way
//! to it; what a page holds is its own mod's to offer.

use {
    super::{Act, DRAWN, WAIT, may_act, point, unasked},
    crate::{
        app::{Chosen, MoonframeApp, Which, Windows},
        plugins_window::EXTRA,
        settings_window::{self, Page},
    },
    gpui_kit::App as GpuiApp,
    std::{
        fmt::Write as _,
        time::{Duration, Instant},
    },
};

pub(super) use crate::presence::settings::PART as NAME;

/// How long the window may take to open.
const OPENS: Duration = Duration::from_secs(3);
/// How often it is looked whether it has.
const TURN: Duration = Duration::from_millis(40);

/// The pages, and what is known of each: its name, its mod, and whether it
/// is the one that shows.
struct Row {
    page: Page,
    label: String,
    /// The mod with its controls, for a page that has one.
    of: Option<String>,
    shown: bool,
}

/// The pages of `app`'s Settings: an error in an app whose shell offers
/// agents no view, or that has no page of its own.
fn rows(app: &MoonframeApp, cx: &GpuiApp) -> Result<Vec<Row>, String> {
    if app.agent_view(moonframe_core::SHELL).is_err() || app.settings_pages().is_empty() {
        return Err("this app has no settings for agents".to_owned());
    }
    let shown = app.settings_shown(cx);
    let shown = shown.map(|(_, settings)| settings.read(cx).row());
    let rows = settings_window::navigation(app).into_iter();
    Ok(rows
        .map(|(page, label, _)| Row {
            of: match &page {
                Page::App(name) => Some(name.to_string()),
                Page::Plugins => app.has_settings_page(EXTRA).then(|| EXTRA.to_owned()),
                _ => None,
            },
            shown: shown.as_ref() == Some(&page),
            label: label.to_string(),
            page,
        })
        .collect())
}

fn row(app: &MoonframeApp, label: &str, cx: &GpuiApp) -> Result<Row, String> {
    let mut rows = rows(app, cx)?.into_iter();
    rows.find(|row| row.label == label)
        .ok_or_else(|| format!("Settings has no page `{label}`: `look` at `{NAME}` for them"))
}

/// What `look` with no mod says of it, if the app has it.
pub(super) fn offer(windows: &Windows) -> Option<String> {
    let pages = windows.on(Which::Front, WAIT, |app, _, cx| rows(app, cx));
    let (pages, _) = pages.ok()?;
    let names: Vec<_> = pages.into_iter().map(|row| row.label).collect();
    Some(format!(
        "# {NAME}\nThe pages of Settings: {}. `look` at this mod, then `act` with `click` to open one, or `point` to show the user the way to it.\n",
        names.join(", ")
    ))
}

pub(super) fn look(windows: &Windows) -> Result<String, String> {
    let (pages, _) = windows.on(open_or_front(windows), WAIT, |app, _, cx| rows(app, cx))?;
    let mut text = String::new();
    if !pages.iter().any(|row| row.shown) {
        text.push_str("Settings is closed: a click on a page opens it there.\n");
    }
    for row in pages {
        let _ = write!(text, "button {:?}", row.label);
        if row.shown {
            text.push_str(" selected");
        }
        let _ = write!(text, " [{}]", row.label);
        match (&row.of, &row.page) {
            (Some(of), _) if row.shown => {
                let _ = write!(text, ": its controls are at mod `{of}`");
            },
            (Some(of), _) => {
                let _ = write!(text, ": once open, its controls are at mod `{of}`");
            },
            (None, _) => text.push_str(": only the user uses it"),
        }
        text.push('\n');
    }
    Ok(text)
}

/// The Settings window that is open, else the front window.
fn open_or_front(windows: &Windows) -> Which {
    match shown(windows) {
        Some(window) => Which::At(window),
        None => Which::Front,
    }
}

fn shown(windows: &Windows) -> Option<Chosen> {
    let found = windows.on(Which::Front, WAIT, |app, _, cx| Ok(app.any_settings(cx)));
    found.ok()?.0
}

/// Opens Settings at the page `label`, and waits until it shows, with the
/// controls of its mod.
fn open(windows: &Windows, who: &str, label: &str) -> Result<Row, String> {
    let (who, asked) = (who.to_owned(), label.to_owned());
    windows.on(open_or_front(windows), WAIT, move |app, _, cx| {
        crate::presence::still_may_act(&who)?;
        let page = row(app, &asked, cx)?.page;
        app.show_settings(page, cx);
        Ok(())
    })?;
    let until = Instant::now() + OPENS;
    let mut opened = None;
    while Instant::now() < until {
        std::thread::sleep(TURN);
        let Some(window) = shown(windows) else {
            continue;
        };
        let asked = label.to_owned();
        let found = windows.on(Which::At(window), WAIT, move |app, _, cx| {
            let row = row(app, &asked, cx)?;
            let drawn = (row.of.as_deref()).is_none_or(|of| app.agent_view(of).is_ok());
            Ok((row, drawn))
        });
        match found {
            Ok(((row, true), _)) if row.shown => return Ok(row),
            Ok(((row, false), _)) if row.shown => opened = Some(row),
            _ => {},
        }
    }
    // It offers agents nothing to use, or a question of the app's hides it.
    if let Some(row) = opened {
        return Ok(Row { of: None, ..row });
    }
    Err("Settings did not open in time: look again".to_owned())
}

/// Shows the row of the page `label` with the agent's pointer; whether the
/// user saw it.
fn show(windows: &Windows, who: &str, label: &str, say: Option<String>) -> Result<bool, String> {
    let window = shown(windows).ok_or("Settings is closed")?;
    let (who, label) = (who.to_owned(), label.to_owned());
    let (seen, _) = windows.on(Which::At(window), WAIT, move |app, window, cx| {
        row(app, &label, cx)?;
        point::raise(app, window);
        app.agent_points_at_page(&who, &label, say.as_deref(), cx)
    })?;
    Ok(seen.is_some_and(|seen| seen.recv_timeout(DRAWN).unwrap_or(false)))
}

pub(super) fn act(windows: &Windows, who: &str, asked: &Act) -> Result<String, String> {
    if asked.action != "click" {
        return Err("a page of Settings only takes a `click`".to_owned());
    }
    may_act(windows, who, open_or_front(windows), NAME.to_owned())?;
    unasked()?;
    if shown(windows).is_some() && show(windows, who, &asked.reference, None)? {
        std::thread::sleep(super::pace(who));
    }
    let opened = open(windows, who, &asked.reference)?;
    Ok(match opened.of {
        Some(of) => format!(
            "{} is open. Its controls: `look` at mod `{of}`.",
            opened.label
        ),
        None => format!("{} is open. Only the user uses it.", opened.label),
    })
}

pub(super) fn point(windows: &Windows, who: &str, asked: point::Point) -> Result<String, String> {
    may_act(windows, who, open_or_front(windows), NAME.to_owned())?;
    let (label, say) = asked.at();
    if shown(windows).is_none() {
        open(windows, who, &label)?;
    }
    let seen = show(windows, who, &label, say)?;
    point::told(seen)
}
