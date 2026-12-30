//! What an agent does in a mod's page (`app:page`): reads it, works it and
//! takes pictures of it, unless the person paused it. macOS, so far (see
//! `shared`).

use {
    super::Browsers,
    futures::future::LocalBoxFuture,
    moonframe_core::{Data, PageAct},
    std::{
        cell::Cell,
        collections::{BTreeMap, HashMap},
        rc::Rc,
    },
};

/// What came of it, as the mod hears it.
pub(crate) type Heard = BTreeMap<String, Data>;

/// What an act answers.
pub(crate) enum Told {
    Heard(Heard),
    /// A PNG, not kept anywhere yet.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    Picture(Vec<u8>),
}

type Answer = LocalBoxFuture<'static, Result<Told, String>>;

const PAUSED: &str = "the user paused the agent in this page: wait until they let it go on";

/// The most pages that are closed and still paused: past it, the one paused
/// first is forgotten.
const CLOSED: usize = 64;

/// The agents' side of each page, by its key. A pause outlives the page, so
/// one made again is still paused.
#[derive(Default)]
pub(super) struct Agents(HashMap<String, Side>);

impl Agents {
    /// Lets go of what closed pages leave, but that they are paused.
    fn trim(&mut self, open: impl Fn(&str) -> bool) {
        // One with an answer still to come would forget it was paused since.
        let waits = |side: &Side| Rc::strong_count(&side.pauses) > 1;
        self.0
            .retain(|key, side| side.paused.is_some() || waits(side) || open(key));
        let mut closed = Vec::new();
        for (key, side) in &mut self.0 {
            if !open(key) && !waits(side) {
                #[cfg(all(feature = "browser", target_os = "macos"))]
                {
                    side.reader = moonkit_page::Reader::default();
                }
                closed.push((side.paused, key.clone()));
            }
        }
        closed.sort();
        for (_, key) in closed.iter().take(closed.len().saturating_sub(CLOSED)) {
            self.0.remove(key);
        }
    }
}

#[derive(Default)]
struct Side {
    /// Since when, while it is.
    paused: Option<std::time::Instant>,
    /// How often it was paused: an answer asked for before does not count.
    pauses: Rc<Cell<u64>>,
    // A late answer must never unlock a retry on the old snapshot.
    needs_read: Rc<Cell<bool>>,
    #[cfg(all(feature = "browser", target_os = "macos"))]
    reader: moonkit_page::Reader,
}

impl Browsers {
    /// Does `act` in the browser `id` of the mod `owner`. The answer comes
    /// later; [`Self::asked`] says whether it may still be passed on.
    pub(crate) fn work(&mut self, owner: &str, id: &str, act: PageAct) -> Answer {
        let key = format!("{owner}/{id}");
        let refuse = |why: &str| -> Answer { Box::pin(std::future::ready(Err(why.to_owned()))) };
        // Only pages there are: what a mod names is its own to make up.
        let Some(page) = self
            .pages
            .get(&key)
            .filter(|page| page.owner == owner)
            .cloned()
        else {
            return refuse("the page is not open");
        };
        (self.agents).trim(|key| self.pages.contains_key(key));
        let side = self.agents.0.entry(key).or_default();
        if let PageAct::Pause(paused) = act {
            if paused && side.paused.is_none() {
                side.pauses.set(side.pauses.get() + 1);
                side.needs_read.set(true);
            }
            side.paused = paused.then(|| side.paused.unwrap_or_else(std::time::Instant::now));
            let heard = BTreeMap::from([("paused".to_owned(), paused.into())]);
            return Box::pin(std::future::ready(Ok(Told::Heard(heard))));
        }
        if side.paused.is_some() {
            return refuse(PAUSED);
        }
        if side.needs_read.get() && changes_page(&act) {
            return refuse("read the page again after resuming before acting on it");
        }
        #[cfg(all(feature = "browser", target_os = "macos"))]
        return working::work(&page, &mut side.reader, act);
        #[cfg(not(all(feature = "browser", target_os = "macos")))]
        {
            let _ = page;
            refuse("an agent can use a page only on macOS so far")
        }
    }

    /// Kept with the answer [`Self::work`] just gave, to know of a pause since.
    pub(crate) fn asked(&self, owner: &str, id: &str) -> Asked {
        let side = self.agents.0.get(&format!("{owner}/{id}"));
        let pauses = side.map(|side| side.pauses.clone()).unwrap_or_default();
        Asked {
            needs_read: side.map(|side| side.needs_read.clone()).unwrap_or_default(),
            at: pauses.get(),
            pauses,
        }
    }
}

fn changes_page(act: &PageAct) -> bool {
    matches!(
        act,
        PageAct::Go(_)
            | PageAct::Back
            | PageAct::Click(_)
            | PageAct::Fill { .. }
            | PageAct::Press { .. }
            | PageAct::Scroll { .. }
    )
}

/// What was asked of a page, and how often it was paused before.
pub(crate) struct Asked {
    pauses: Rc<Cell<u64>>,
    needs_read: Rc<Cell<bool>>,
    at: u64,
}

impl Asked {
    pub(crate) fn current(&self) -> bool {
        self.pauses.get() == self.at
    }

    /// WebKit cannot retract a script already sent. Report an unknown
    /// outcome even if the user has since resumed, and require a fresh read.
    pub(crate) fn finish(
        &self,
        act: &PageAct,
        result: Result<Heard, String>,
    ) -> Result<Heard, String> {
        if !self.current() {
            if changes_page(act) {
                return Err("the user paused the agent; the action may have happened. After resuming, read the page and check before retrying".to_owned());
            }
            return Err(PAUSED.to_owned());
        }
        if matches!(act, PageAct::Read) && result.is_ok() {
            self.needs_read.set(false);
        }
        result
    }
}

#[cfg(all(feature = "browser", target_os = "macos"))]
mod working {
    use {
        super::{Answer, Heard, Told},
        crate::browser::Page,
        futures::channel::oneshot,
        moonframe_core::{BrowserCommand, Data, PageAct, PageKey},
        moonkit_page::{
            Action, Call, Error, Key, Outcome, Page as _, PageExt as _, Reader, Rect, scroll_by,
        },
    };

    pub(super) fn work(page: &Page, reader: &mut Reader, act: PageAct) -> Answer {
        if !page.abilities().pictures {
            let why = "an agent can use only a web page with a `profile`, not a file or a page \
                       that shares the person's sign-ins";
            return Box::pin(std::future::ready(Err(why.to_owned())));
        }
        let done = || -> Answer { Box::pin(std::future::ready(Ok(Told::Heard(Heard::new())))) };
        match act {
            PageAct::Go(url) => {
                page.visit(&url);
                done()
            },
            PageAct::Back => {
                page.command(BrowserCommand::Back);
                done()
            },
            PageAct::Read => told(page, reader.read(), |read| {
                Ok(Heard::from([
                    (
                        "text".to_owned(),
                        moonframe_core::ToolAnswer::page_text(read.to_string()).into(),
                    ),
                    ("title".to_owned(), read.title.as_str().into()),
                    ("url".to_owned(), read.url.as_str().into()),
                ]))
            }),
            PageAct::Scroll { x, y } => told(page, scroll_by(x, y), |to| {
                Ok(Heard::from([
                    ("x".to_owned(), to.x().into()),
                    ("y".to_owned(), to.y().into()),
                ]))
            }),
            PageAct::Click(element) => acted(page, reader, &element, &Action::Click),
            PageAct::Fill { element, text } => {
                acted(page, reader, &element, &Action::Fill { text })
            },
            PageAct::Press { element, key } => {
                acted(page, reader, &element, &Action::Press { key: named(key) })
            },
            PageAct::Picture => {
                let (tell, told) = oneshot::channel();
                page.capture(None, Box::new(move |png| drop(tell.send(png))));
                Box::pin(async move { heard(told.await).map(Told::Picture) })
            },
            // Done before it gets here.
            PageAct::Pause(_) => done(),
        }
    }

    fn acted(page: &Page, reader: &Reader, element: &str, action: &Action) -> Answer {
        let element = match element.parse() {
            Ok(element) => element,
            Err(error) => {
                let error: Error = error;
                return Box::pin(std::future::ready(Err(error.to_string())));
            },
        };
        told(page, action.on(reader, element), |outcome| match outcome {
            Outcome::Done(rect) => Ok(Heard::from([("at".to_owned(), at(rect))])),
            Outcome::Refused(why) => Err(why.to_string()),
        })
    }

    /// Where it was done, in the page's own pixels.
    fn at(rect: Rect) -> Data {
        Data::map([
            ("x", rect.x().into()),
            ("y", rect.y().into()),
            ("width", rect.width().into()),
            ("height", rect.height().into()),
        ])
    }

    fn told<T: 'static>(
        page: &Page,
        call: Call<T>,
        read: impl FnOnce(T) -> Result<Heard, String> + 'static,
    ) -> Answer {
        let (tell, told) = oneshot::channel();
        page.call(call, move |answer| drop(tell.send(answer)));
        Box::pin(async move { heard(told.await).and_then(read).map(Told::Heard) })
    }

    fn heard<T>(told: Result<Result<T, Error>, oneshot::Canceled>) -> Result<T, String> {
        told.map_err(|_| Error::Gone.to_string())?
            .map_err(|error| match error {
                Error::Engine(why) => format!("the web engine failed: {why}"),
                error => error.to_string(),
            })
    }

    fn named(key: PageKey) -> Key {
        match key {
            PageKey::ArrowDown => Key::ArrowDown,
            PageKey::ArrowLeft => Key::ArrowLeft,
            PageKey::ArrowRight => Key::ArrowRight,
            PageKey::ArrowUp => Key::ArrowUp,
            PageKey::Enter => Key::Enter,
            PageKey::Escape => Key::Escape,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::browser::tests::element, futures::FutureExt as _, std::sync::Arc};

    fn now(answer: Answer) -> Result<Told, String> {
        answer.now_or_never().unwrap()
    }

    #[test]
    fn a_parent_cannot_pause_a_components_browser() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        browsers
            .open("docs/view#one", &element("a", Some("https://a.test/")))
            .unwrap();
        assert!(now(browsers.work("docs", "view#one/a", PageAct::Pause(true))).is_err());
        assert!(browsers.agents.0.is_empty());
    }

    #[test]
    fn a_pause_leaves_dispatched_actions_uncertain_until_a_fresh_read() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        browsers
            .open("docs", &element("a", Some("https://a.test/")))
            .unwrap();
        now(browsers.work("docs", "a", PageAct::Pause(false))).unwrap();
        let old = browsers.asked("docs", "a");
        now(browsers.work("docs", "a", PageAct::Pause(true))).unwrap();
        now(browsers.work("docs", "a", PageAct::Pause(false))).unwrap();
        let click = PageAct::Click("s1e2".into());
        assert!(
            old.finish(&click, Ok(Heard::new()))
                .unwrap_err()
                .contains("may have happened")
        );
        assert!(old.finish(&PageAct::Read, Ok(Heard::new())).is_err());
        let fresh = browsers.asked("docs", "a");
        assert!(fresh.finish(&PageAct::Read, Err("busy".into())).is_err());
        assert!(
            now(browsers.work("docs", "a", click))
                .err()
                .unwrap()
                .contains("read the page")
        );
        for act in [PageAct::Go("https://a.test/".into()), PageAct::Back] {
            assert!(
                now(browsers.work("docs", "a", act))
                    .err()
                    .unwrap()
                    .contains("read the page")
            );
        }
        fresh.finish(&PageAct::Read, Ok(Heard::new())).unwrap();
        assert!(!fresh.needs_read.get());
    }

    #[test]
    fn a_paused_page_is_not_worked() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        assert!(now(browsers.work("docs", "a", PageAct::Read)).is_err());
        let mut page = element("a", Some("https://a.test/"));
        page.profile = Some("agent".to_owned());
        browsers.open("docs", &page).unwrap();
        assert!(now(browsers.work("docs", "a", PageAct::Pause(false))).is_ok());
        let asked = browsers.asked("docs", "a");
        assert!(now(browsers.work("docs", "a", PageAct::Pause(true))).is_ok());
        // What was asked before is not passed on, nor once it goes on.
        assert!(!asked.current());
        let refused = now(browsers.work("docs", "a", PageAct::Read))
            .err()
            .unwrap();
        assert!(refused.contains("paused"), "{refused}");
        assert!(now(browsers.work("docs", "a", PageAct::Pause(false))).is_ok());
        assert!(!asked.current());
        let asked = browsers.asked("docs", "a");
        assert!(asked.current());
    }

    #[test]
    fn a_pause_outlives_its_page_but_not_without_end() {
        let mut agents = Agents::default();
        for index in 0..CLOSED + 2 {
            let side = agents.0.entry(format!("docs/{index:03}")).or_default();
            side.paused = Some(std::time::Instant::now());
        }
        agents.0.entry("docs/closed".to_owned()).or_default();
        agents.0.entry("docs/open".to_owned()).or_default();
        agents.trim(|key| key == "docs/open");
        assert_eq!(agents.0.len(), CLOSED + 1);
        assert!(agents.0.contains_key("docs/open"));
        assert!(!agents.0.contains_key("docs/closed"));
        assert!(!agents.0.contains_key("docs/000"));
    }

    #[test]
    fn a_closed_page_is_not_forgotten_before_its_answers() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        let side = browsers.agents.0.entry("docs/a".to_owned()).or_default();
        side.pauses.set(1);
        let asked = browsers.asked("docs", "a");
        browsers.agents.trim(|_| false);
        // Open again, it is the same one that pauses.
        let side = browsers.agents.0.entry("docs/a".to_owned()).or_default();
        side.pauses.set(2);
        assert!(!asked.current());
        drop(asked);
        browsers.agents.trim(|_| false);
        assert!(browsers.agents.0.is_empty());
    }

    /// Without a profile it is the person's own page.
    #[test]
    fn a_page_that_shares_the_persons_sign_ins_is_refused() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        (browsers.open("docs", &element("a", Some("https://a.test/")))).unwrap();
        assert!(now(browsers.work("docs", "a", PageAct::Read)).is_err());
        assert!(now(browsers.work("other", "a", PageAct::Read)).is_err());
    }
}
