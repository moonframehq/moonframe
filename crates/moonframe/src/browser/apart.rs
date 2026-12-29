//! One profile at a time on Windows. Every page with one is an InPrivate
//! WebView2 there, and nothing says that two open at once don't share their
//! session: a page with another profile waits until those are gone.

use {
    super::{Browsers, Page},
    moonframe_core::Browser,
};

/// Whether `page` has a profile, and another than `name` of the mod `owner`.
fn other(page: &Page, owner: &str, name: &str) -> bool {
    (page.profile.name()).is_some_and(|theirs| page.owner != owner || theirs != name)
}

impl Browsers {
    /// Makes sure no page with another profile is open beside the one
    /// `element` of `owner` asks for, where that matters.
    pub(super) fn keep_apart(&mut self, owner: &str, element: &Browser) -> Result<(), String> {
        if cfg!(windows) {
            self.part(owner, element)
        } else {
            Ok(())
        }
    }

    /// Lets go of the pages with another profile that no element shows any
    /// more. Err while one is on screen.
    pub(super) fn part(&mut self, owner: &str, element: &Browser) -> Result<(), String> {
        let Some(name) = &element.profile else {
            return Ok(());
        };
        while let Some(key) = self.idle(|page| other(page, owner, name)) {
            self.close(&key);
        }
        // The page it takes the place of is on screen, and goes.
        let key = format!("{owner}/{}", element.id);
        let replaced = |page: &Page| page.outbox.key == key;
        if !(self.pages.values()).any(|page| other(page, owner, name) && !replaced(page)) {
            return Ok(());
        }
        (self.room.refused_apart).push((owner.to_owned(), name.clone()));
        Err("a page with another profile is open: Windows shows one profile at a time".to_owned())
    }

    /// Whether a page refused this draw may open in the next: one it waited
    /// for is on screen no longer.
    pub(super) fn may_part(&mut self) -> bool {
        let refused = std::mem::take(&mut self.room.refused_apart);
        (refused.iter()).any(|(owner, name)| self.idle(|page| other(page, owner, name)).is_some())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::browser::{room::Retry, tests::element},
        std::sync::Arc,
    };

    fn with(id: &str, profile: &str) -> Browser {
        let mut element = element(id, None);
        element.profile = Some(profile.to_owned());
        element
    }

    #[test]
    fn a_page_waits_for_those_with_another_profile() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        let (mine, agent) = (with("a", "mine"), with("b", "agent"));
        browsers.open("docs", &mine).unwrap();
        browsers.open("docs", &element("shared", None)).unwrap();
        // Its own profile, the shared store, and what takes its place.
        browsers.part("docs", &with("c", "mine")).unwrap();
        browsers.part("docs", &element("d", None)).unwrap();
        browsers.part("docs", &with("a", "agent")).unwrap();
        // Another, or another mod's of that name.
        assert!(browsers.part("docs", &agent).is_err());
        assert!(browsers.part("other", &with("b", "mine")).is_err());
        // On screen, it is waited for without drawing.
        assert_eq!(browsers.pages().1, Retry::None);
        // Drawn no more, it goes: the next frame opens the one that waited.
        assert!(browsers.part("docs", &agent).is_err());
        assert_eq!(browsers.pages().1, Retry::NextFrame);
        browsers.part("docs", &agent).unwrap();
        browsers.open("docs", &agent).unwrap();
    }
}
