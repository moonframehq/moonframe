//! A plugin turning on beside one that does the same job, such as a second
//! memory plugin: the user says which stay on.

use {
    super::*,
    std::{path::Path, sync::mpsc::Sender},
};

/// What the user picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Both,
    /// The new one, with the others turned off.
    Only,
}

impl PluginsWindow {
    /// Answers the open question: they all stay on.
    pub(super) fn keep_both(&mut self, cx: &mut Context<Self>) {
        if let Some(Question::Rivals { answer, .. }) = self.question.take() {
            let _ = answer.send(Choice::Both);
        }
        cx.notify();
    }
}

/// Asks about the plugins that do the job of `id`, which is about to turn on
/// or just did, and turns them off if the user wants it alone; the problem is
/// [`plugins::DECLINED`] when they want neither. Waits for the user: on a
/// thread of its own.
pub(super) fn settle(
    own: &Path,
    shipped: &[PathBuf],
    id: &str,
    asked: &mpsc::UnboundedSender<Asked>,
) -> Result<(), String> {
    let rivals = plugins::rivals(own, shipped, id)?;
    if rivals.is_empty() {
        return Ok(());
    }
    match ask(asked, rivals.clone()) {
        Some(Choice::Both) => Ok(()),
        Some(Choice::Only) => (rivals.iter())
            .try_for_each(|rival| plugins::set_enabled_with(own, shipped, &rival.id, false)),
        None => Err(plugins::DECLINED.to_owned()),
    }
}

/// [`settle`], of a plugin just installed, which goes again if the user wants
/// neither.
pub(super) fn settle_installed(
    own: &Path,
    folders: &Folders,
    id: &str,
    asked: &mpsc::UnboundedSender<Asked>,
) -> Result<(), String> {
    let settled = settle(own, &folders.plugins_on(), id, asked);
    if settled.as_ref().is_err_and(|why| why == plugins::DECLINED) {
        plugins::remove(own, id)?;
    }
    settled
}

fn ask(asked: &mpsc::UnboundedSender<Asked>, rivals: Vec<Rival>) -> Option<Choice> {
    let (answer, answered): (Sender<Choice>, _) = std::sync::mpsc::channel();
    asked.unbounded_send(Asked::Rivals(rivals, answer)).ok()?;
    answered.recv().ok()
}

/// The question's heading and what it says.
pub(super) fn words(title: &str, rivals: &[Rival]) -> (String, String) {
    let job = rivals.first().map_or("", |rival| rival.job.as_str());
    let names: Vec<&str> = rivals.iter().map(|rival| rival.title.as_str()).collect();
    let (names, are) = match names.as_slice() {
        [one] => ((*one).to_owned(), "is"),
        [rest @ .., last] => (format!("{} and {last}", rest.join(", ")), "are"),
        [] => (String::new(), "is"),
    };
    let means = match job {
        "memory" => {
            "Your agents would have the tools of each, and what one remembers the other does not \
             know."
        },
        _ => "They do the same job, each on its own.",
    };
    (
        format!("Use {title} with {names}?"),
        format!("{names} {are} on too. {means}"),
    )
}
