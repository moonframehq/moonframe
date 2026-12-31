//! `app:settings`: the pages of the app's Settings, whose window and
//! navigation the host draws. An agent opens one, or shows the user the way
//! to it; what a page holds is its own mod's to offer.

use {
    super::{
        Act, WAIT, may_act,
        point::{self, Shown},
        unasked,
    },
    crate::{
        app::{Chosen, MoonframeApp, Which, Windows},
        plugins_window::EXTRA,
        settings_window::{self, Page},
    },
    gpui_kit::App as GpuiApp,
    moonframe_core::AgentView,
    std::{
        fmt::Write as _,
        time::{Duration, Instant},
    },
};

pub(super) use crate::presence::SETTINGS as NAME;

/// How long the window may take to open.
const OPENS: Duration = Duration::from_secs(3);
/// How often it is looked whether it has.
const TURN: Duration = Duration::from_millis(40);

/// The pages, and what is known of each: its name, its mod, and whether it
/// is the one that shows.
struct Row {
    page: Page,
    label: String,
    /// The mod with its controls, for a page that has one and does not keep
    /// them from agents. One not loaded yet may still turn out to.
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
                Page::Add | Page::Connections | Page::PluginSettings(_) => None,
            }
            .filter(|of| app.workspace.view_access(of) != Some(AgentView::Closed)),
            shown: shown.as_ref() == Some(&page),
            label: label.to_string(),
            page,
        })
        .collect())
}

fn row(app: &MoonframeApp, reference: &str, cx: &GpuiApp) -> Result<Row, String> {
    let mut rows = rows(app, cx)?.into_iter();
    rows.find(|row| row.page.reference() == reference)
        .ok_or_else(|| format!("Settings has no page `{reference}`: `look` at `{NAME}` for them"))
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
        let _ = write!(text, " [{}]", row.page.reference());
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

/// Opens Settings at the page `reference`, and waits until it shows, with the
/// controls of its mod.
fn open(windows: &Windows, who: &str, reference: &str) -> Result<Row, String> {
    let (who, asked) = (who.to_owned(), reference.to_owned());
    windows.on(open_or_front(windows), WAIT, move |app, _, cx| {
        crate::presence::still_may_act(&who)?;
        let page = row(app, &asked, cx)?.page;
        app.show_settings(page, cx);
        Ok(())
    })?;
    let until = Instant::now() + OPENS;
    let mut opened = None;
    let mut why = "its window took too long".to_owned();
    while Instant::now() < until {
        std::thread::sleep(TURN);
        let Some(window) = shown(windows) else {
            continue;
        };
        let asked = reference.to_owned();
        let found = windows.on(Which::At(window), WAIT, move |app, _, cx| {
            let row = row(app, &asked, cx)?;
            let drawn = (row.of.as_deref()).is_none_or(|of| app.agent_view(of).is_ok());
            Ok((row, drawn))
        });
        match found {
            Ok(((row, true), _)) if row.shown => return Ok(row),
            Ok(((row, false), _)) if row.shown => opened = Some(row),
            Ok(_) => {},
            Err(error) => why = error,
        }
    }
    // Its mod has drawn nothing yet, or a question of the app's hides it.
    if let Some(row) = opened {
        return Ok(Row { of: None, ..row });
    }
    Err(format!("Settings did not open there: {why}. Look again"))
}

/// Shows the row of the page `reference` with the agent's pointer.
fn show(
    windows: &Windows,
    who: &str,
    reference: &str,
    say: Option<String>,
) -> Result<Shown, String> {
    let window = shown(windows).ok_or("Settings is closed")?;
    let (who, reference) = (who.to_owned(), reference.to_owned());
    let (seen, _) = windows.on(Which::At(window), WAIT, move |app, window, cx| {
        let label = row(app, &reference, cx)?.label;
        let seen = app.agent_points_at_page(&who, (&reference, &label), say.as_deref(), cx)?;
        point::raise(app, window);
        Ok(seen)
    })?;
    Ok(Shown::wait(seen))
}

/// Has the agent's pointer go to the row it is about to click in the open
/// Settings `window`, and gives the user the time to see it and say no.
fn goes(windows: &Windows, window: Chosen, who: &str, reference: &str) -> Result<(), String> {
    let (agent, reference) = (who.to_owned(), reference.to_owned());
    let (seen, _) = windows.on(Which::At(window), WAIT, move |app, window, cx| {
        crate::presence::still_may_act(&agent)?;
        row(app, &reference, cx)?;
        Ok(app.agent_goes_to_page(&agent, &reference, window, cx))
    })?;
    if Shown::wait(seen) == Shown::Drawn {
        std::thread::sleep(super::pace(who));
    }
    crate::presence::may_act(who)?;
    unasked()
}

pub(super) fn act(windows: &Windows, who: &str, asked: &Act) -> Result<String, String> {
    if asked.action != "click" {
        return Err("a page of Settings only takes a `click`".to_owned());
    }
    may_act(windows, who, open_or_front(windows), NAME.to_owned())?;
    unasked()?;
    let reference = &asked.reference;
    let opened = match shown(windows) {
        None => open(windows, who, reference)?,
        Some(window) => {
            let opened =
                goes(windows, window, who, reference).and_then(|()| open(windows, who, reference));
            let (agent, done) = (who.to_owned(), opened.is_ok());
            // With the window gone, so is the pointer.
            let _ = windows.on(Which::At(window), WAIT, move |app, _, cx| {
                if done {
                    app.agent_opened_page(&agent, cx);
                } else {
                    app.agent_rests(cx);
                }
                Ok(())
            });
            opened?
        },
    };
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
    let (reference, say) = asked.at();
    if shown(windows).is_none() {
        open(windows, who, &reference)?;
    }
    point::told(show(windows, who, &reference, say)?)
}
