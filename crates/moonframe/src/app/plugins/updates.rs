//! Keeping the installed plugins at their newest version, without a click
//! where they ask for nothing more: the ones the app ships after it was
//! updated, and the reviewed ones once a day.

use {super::super::*, crate::packages::plugins, moonframe_packages::update};

/// After launch, so it never competes with the app opening.
const SOON: Duration = Duration::from_secs(20);

/// Starts looking, where the app looks for its own updates by itself (see
/// [`update::checks_by_itself`]).
pub(in crate::app) fn keep(folders: &Folders, cx: &mut App) {
    if cfg!(feature = "sealed") || !update::checks_by_itself() || folders.own().is_none() {
        return;
    }
    let folders = folders.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SOON).await;
        // What the app ships changes only with it: looked at until done.
        let mut shipped = true;
        loop {
            let within = folders.clone();
            let looked = cx
                .background_executor()
                .spawn(async move { look(&within, shipped) })
                .await;
            match looked {
                Ok(done) => {
                    shipped &= done.retry;
                    tell(folders.clone(), done, cx).await;
                },
                Err(problem) => tracing::warn!("looking for newer plugins: {problem}"),
            }
            cx.background_executor().timer(update::POLL).await;
        }
    })
    .detach();
}

/// Looks at what the app ships, if `shipped`, and at the reviewed list once a
/// day; blocks on the disk and the network.
fn look(folders: &Folders, shipped: bool) -> Result<plugins::Updated, String> {
    let Some(own) = folders.own() else {
        return Ok(plugins::Updated::default());
    };
    let profile = folders.profile.as_deref();
    let daily = update::plugins_due(profile);
    if !(shipped || daily) || !plugins::any_copied(&own)? {
        return Ok(plugins::Updated::default());
    }
    let mut listings = if shipped {
        plugins::bundled(&folders.bundled_plugins())
    } else {
        Vec::new()
    };
    if daily {
        match plugins::listed(&folders.app_name(), plugins::list_file().as_deref()) {
            Ok(listed) => {
                listings.extend(listed);
                update::plugins_checked(profile);
            },
            // Tried again within the hour, as the app's own check.
            Err(problem) => tracing::warn!("looking for newer plugins: {problem}"),
        }
    }
    plugins::update_all(&own, &folders.shipped(), &listings)
}

async fn tell(folders: Folders, done: plugins::Updated, cx: &mut AsyncApp) {
    if !done.updated.is_empty() {
        super::packages_changed(folders, true, cx).await;
    }
    let Some(words) = words(&done) else {
        return;
    };
    cx.update(|cx| {
        cx.set_global(super::ChangedElsewhere);
        if let Some(app) = hub::front(cx) {
            app.update(cx, |app, cx| app.show_toast_text(words.into(), cx));
        }
    });
}

/// What the user is told, if anything.
fn words(done: &plugins::Updated) -> Option<String> {
    let updated = (!done.updated.is_empty()).then(|| format!("Updated {}", names(&done.updated)));
    let waiting = (!done.waiting.is_empty()).then(|| {
        let have = if done.waiting.len() == 1 {
            "has"
        } else {
            "have"
        };
        let names = names(&done.waiting);
        format!("{names} {have} a new version, in Plugins…")
    });
    let both: Vec<String> = updated.into_iter().chain(waiting).collect();
    (!both.is_empty()).then(|| both.join(". "))
}

fn names(titles: &[String]) -> String {
    match titles {
        [] => String::new(),
        [one] => one.clone(),
        [first, last] => format!("{first} and {last}"),
        [first, rest @ ..] => format!("{first} and {} other plugins", rest.len()),
    }
}

#[cfg(test)]
mod tests {
    // Not all of it: gpui's `test` would come along.
    use super::{plugins, words};

    #[test]
    fn one_toast_says_what_changed_and_what_waits() {
        let titles = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let said = |updated: &[&str], waiting: &[&str]| {
            words(&plugins::Updated {
                updated: titles(updated),
                waiting: titles(waiting),
                retry: false,
            })
        };
        assert_eq!(said(&[], &[]), None);
        assert_eq!(
            said(&["Voice"], &["Notes", "Crew"]).as_deref(),
            Some("Updated Voice. Notes and Crew have a new version, in Plugins…")
        );
        assert_eq!(
            said(&["A", "B", "C"], &[]).as_deref(),
            Some("Updated A and 2 other plugins")
        );
    }
}
