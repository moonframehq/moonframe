//! The question before a part of the app, or its agents, read a connection:
//! a dialog of the app's own, which no mod can draw or answer. Where the
//! app's chat shows a card for its agents, that asks instead
//! (`natives/connections.rs`).

use {
    crate::{
        app::{Which, Windows},
        question::Question,
        settings_window::Page,
    },
    futures::{StreamExt as _, channel::mpsc::unbounded},
    gpui_kit::App,
    moonframe_connections::{Question as Asked, Who, shared},
    std::{
        sync::{OnceLock, mpsc},
        time::Duration,
    },
};

mod parts;

pub(crate) use parts::{may_answer, tell_parts_apart};

/// How long a window has to show the dialog, at a slow launch too, and the
/// user to answer.
const WAIT: Duration = Duration::from_secs(30);
const ANSWERS: Duration = Duration::from_secs(10 * 60);

static WINDOWS: OnceLock<Windows> = OnceLock::new();

/// Has the app's connections ask through its windows, and its menu offer
/// Settings while there is any.
pub(crate) fn serve(windows: Windows, cx: &mut App) {
    let _ = WINDOWS.set(windows.clone());
    shared().ask_through(move |question| ask(&windows, question));
    let (wake, mut woken) = unbounded();
    let watching = shared().watch(move || {
        let _ = wake.unbounded_send(());
    });
    cx.spawn(async move |cx| {
        let _watching = watching;
        let mut offered = !shared().is_empty();
        while woken.next().await.is_some() {
            let offers = !shared().is_empty();
            if offers != offered {
                offered = offers;
                cx.update(crate::host_menus::refresh_menus);
            }
        }
    })
    .detach();
}

/// Opens Settings at its connections, from a provider's thread.
pub(crate) fn show_connections() -> Result<(), String> {
    let windows = WINDOWS.get().ok_or("the app has no window yet")?;
    windows
        .on(Which::Front, WAIT, |app, _, cx| {
            app.show_settings(Page::Connections, cx);
            Ok(())
        })
        .map(|_| ())
}

/// Keep arguments out of the cards readable by mods. A missing window,
/// closed dialog or timeout never authorizes a tool.
#[cfg(feature = "mcp-servers")]
pub(crate) fn approve_tool(call: moonframe_mcp_servers::ToolCall) -> bool {
    let Some(windows) = WINDOWS.get() else {
        return false;
    };
    let (tell, told) = mpsc::channel();
    let shown = windows.on(Which::Front, WAIT, move |_, window, cx| {
        let origin = match call.window {
            Some(id) => format!("{} in {id}", call.agent),
            None => call.agent,
        };
        let answer = Question {
            passed: Some(call.arguments),
            patience: Some(ANSWERS),
            ..Question::new(
                "plug",
                format!("Allow {} on {}?", call.tool, call.server),
                format!(
                    "{origin} wants to run this MCP tool once. It may send data or make changes."
                ),
                &["Allow Once", "Deny"],
            )
        }
        .ask(window, cx);
        cx.spawn(async move |_, _| {
            let _ = tell.send(answer.await.ok() == Some(0));
        })
        .detach();
        Ok(())
    });
    shown.is_ok() && told.recv_timeout(ANSWERS).unwrap_or(false)
}

fn ask(windows: &Windows, question: &Asked) -> Result<bool, String> {
    let which = match &question.who {
        Who::Agents => Which::Front,
        Who::Part(name) => Which::Showing(name.clone()),
    };
    let question = question.clone();
    let (tell, told) = mpsc::channel();
    windows.on(which, WAIT, move |app, window, cx| {
        let title = match &question.who {
            Who::Agents => None,
            Who::Part(name) => app.mod_title(name),
        };
        let (asks, detail) = words(&question, title.as_deref());
        let answers = &["Allow", "Don't Allow"];
        let answer = Question {
            patience: Some(ANSWERS),
            ..Question::new("link", asks, detail, answers)
        }
        .ask(window, cx);
        cx.spawn(async move |_, _| {
            let _ = tell.send(answer.await.ok() == Some(0));
        })
        .detach();
        Ok(())
    })?;
    Ok(told.recv_timeout(ANSWERS).unwrap_or(false))
}

/// What the user is asked. A mod picks its own title, so its name is there
/// too, and the title is kept to a line.
fn words(question: &Asked, title: Option<&str>) -> (String, String) {
    let Asked { what, promise, .. } = question;
    let Who::Part(name) = &question.who else {
        return (
            format!("Let this app's agents read {what}?"),
            format!("What they read is sent to the company that runs their model. {promise}"),
        );
    };
    (
        format!("Let “{}” read {what}?", one_line(title.unwrap_or(name))),
        format!(
            "This is the part of the app named {name}. If an agent made it, that agent can read what it shows, and it could send that to a web page. {promise}"
        ),
    )
}

/// A title a mod gave itself, as far as it fits a line.
pub(crate) fn one_line(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_cannot_hide_its_name_behind_its_title() {
        let mut question = Asked {
            service: String::new(),
            id: String::new(),
            kind: String::new(),
            title: String::new(),
            icon: String::new(),
            color: None,
            what: "your calendars".to_owned(),
            promise: "It can't change them.".to_owned(),
            who: Who::Part("window-7".to_owned()),
        };
        let title = format!("Week\n{}", "a".repeat(100));
        let (asks, detail) = words(&question, Some(&title));
        assert!(asks.chars().count() < 80 && !asks.contains('\n'));
        assert!(detail.contains("window-7") && detail.contains("can't change"));
        question.who = Who::Agents;
        assert!(words(&question, None).1.contains("sent to the company"));
    }
}
