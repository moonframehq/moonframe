//! Room and creation rate limits for [`Browsers`]: how many pages a mod and
//! the app may keep at once, when a hidden page gives its place to a new one,
//! and how quickly a mod may start new web content processes.

use {
    super::{Browsers, Page},
    crate::app::MoonframeApp,
    gpui_kit::{Context, Task, Window, WindowId},
    std::{
        collections::{HashMap, HashSet, VecDeque},
        rc::Rc,
        time::{Duration, Instant},
    },
};

/// Pages one mod can have at once, browsers and documents, and the whole app:
/// each runs web content processes. A page whose element is drawn no more (a
/// pane that closed, a tab not shown) is kept while there is room, so coming
/// back finds it as it was; once there is none, the one asked for longest ago
/// gives its place to a new one (see [`Browsers::make_room`]).
pub(super) const PER_MOD: usize = 4;
pub(super) const TOTAL: usize = 16;

/// New pages (browsers and documents) one mod, and the whole app, may start
/// within [`CREATE_WINDOW`]: a mod cycling ids or toggling folder storage in
/// a loop must not start web content processes without end.
pub(super) const CREATES_PER_MOD: usize = 12;
pub(super) const CREATES_TOTAL: usize = 24;
pub(super) const CREATE_WINDOW: Duration = Duration::from_secs(15);

/// When the window should draw again so a page refused for room or creation
/// rate can open once its slot or budget clears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Retry {
    /// No refusal this draw can clear on its own.
    None,
    /// A page omitted from this draw just became idle; try on the next frame.
    NextFrame,
    /// A creation-rate refusal clears at this instant; wake once then.
    At(Instant),
}

/// When an element asked for a page: in which window's which draw, and in
/// which draw of them all.
#[derive(Clone, Copy, Debug)]
pub(super) struct Asked {
    pub(super) window: Option<WindowId>,
    frame: u64,
    draw: u64,
}

/// Per-frame page accounting, retry tracking and creation rate limiting.
#[derive(Default)]
pub(super) struct Room {
    /// Counts each window's draws: each one asks for every page it shows,
    /// then takes them all (`Browsers::pages`).
    frames: HashMap<Option<WindowId>, u64>,
    /// The window being drawn; `None` for a test with none.
    drawing: Option<WindowId>,
    /// Counts the draws of every window, to tell which page was asked for
    /// longest ago.
    draws: u64,
    /// Owners refused at [`PER_MOD`] during this draw (may clear next draw if
    /// one of their pages was not drawn this frame).
    refused_mod: HashSet<String>,
    /// Owners refused at [`TOTAL`] during this draw (may clear next draw if
    /// any page was not drawn this frame).
    refused_total: HashSet<String>,
    /// Pages refused during this draw for the profile of another (see
    /// `Browsers::keep_apart`): their mods and profiles.
    pub(super) refused_apart: Vec<(String, String)>,
    /// Earliest instant a rate-limited refusal from this draw can clear.
    rate_wake: Option<Instant>,
    /// Single scheduled timer waiting for a rate-limit window to expire, and
    /// the window whose refused page it is for.
    wake: Option<(Option<WindowId>, Instant, Task<()>)>,
    /// Recent page creations per mod within [`CREATE_WINDOW`], oldest first.
    creates_by_mod: HashMap<String, VecDeque<Instant>>,
    /// Recent page creations app-wide within [`CREATE_WINDOW`], oldest first.
    creates_total: VecDeque<Instant>,
    #[cfg(test)]
    clock: Option<Instant>,
}

impl Room {
    /// The draw under way, for the pages asked for in it.
    pub(super) fn asked(&self) -> Asked {
        Asked {
            window: self.drawing,
            frame: self.frame(self.drawing).unwrap_or_default(),
            draw: self.draws,
        }
    }

    /// The draws `window` has done; `None` once it closed.
    fn frame(&self, window: Option<WindowId>) -> Option<u64> {
        let done = self.frames.get(&window).copied();
        done.or((window == self.drawing).then_some(0))
    }

    /// Whether a page last asked for then is still on screen: an element
    /// asked for it in its window's draw under way or the one before,
    /// whichever comes first in the tree.
    fn shows(&self, asked: Asked) -> bool {
        self.frame(asked.window)
            .is_some_and(|frame| asked.frame.saturating_add(1) >= frame)
    }

    /// `window` draws none of its pages any more, though it is open: they
    /// are on screen no longer.
    pub(super) fn left(&mut self, window: WindowId) {
        if let Some(frame) = self.frames.get_mut(&Some(window)) {
            // Past the draw after the last one that asked for them.
            *frame = frame.saturating_add(2);
        }
    }

    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = self.clock {
            return now;
        }
        Instant::now()
    }

    #[cfg(test)]
    pub(super) fn set_now(&mut self, now: Instant) {
        self.clock = Some(now);
    }

    /// Drops timestamps older than [`CREATE_WINDOW`] as of `now`.
    fn prune(&mut self, owner: &str, now: Instant) {
        while self
            .creates_total
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= CREATE_WINDOW)
        {
            self.creates_total.pop_front();
        }
        if let Some(recent) = self.creates_by_mod.get_mut(owner) {
            while recent
                .front()
                .is_some_and(|at| now.saturating_duration_since(*at) >= CREATE_WINDOW)
            {
                recent.pop_front();
            }
            if recent.is_empty() {
                self.creates_by_mod.remove(owner);
            }
        }
    }

    /// When `owner` will next have creation budget, or `None` if it does now.
    fn budget_ready_at(&mut self, owner: &str) -> Option<Instant> {
        let now = self.now();
        self.prune(owner, now);
        let mod_at = self
            .creates_by_mod
            .get(owner)
            .filter(|recent| recent.len() >= CREATES_PER_MOD)
            .and_then(|recent| recent.front())
            .map(|oldest| *oldest + CREATE_WINDOW);
        let total_at = (self.creates_total.len() >= CREATES_TOTAL)
            .then(|| self.creates_total.front().copied())
            .flatten()
            .map(|oldest| oldest + CREATE_WINDOW);
        match (mod_at, total_at) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    /// Whether `owner` and the app are within the page-creation rate limit.
    /// Records the earliest wake time when refused so an idle window recovers
    /// once the window expires.
    pub(super) fn can_create(&mut self, owner: &str) -> Result<(), String> {
        let Some(at) = self.budget_ready_at(owner) else {
            return Ok(());
        };
        self.rate_wake = Some(self.rate_wake.map_or(at, |prev| prev.min(at)));
        if self
            .creates_by_mod
            .get(owner)
            .is_some_and(|recent| recent.len() >= CREATES_PER_MOD)
        {
            Err(format!(
                "`{owner}` opened too many pages; try again shortly"
            ))
        } else {
            Err("the app opened too many pages; try again shortly".to_owned())
        }
    }

    /// Records that `owner` started a new page now.
    pub(super) fn record_create(&mut self, owner: &str) {
        let now = self.now();
        self.prune(owner, now);
        self.creates_by_mod
            .entry(owner.to_owned())
            .or_default()
            .push_back(now);
        self.creates_total.push_back(now);
    }
}

impl Browsers {
    /// The window about to be drawn: the pages asked for until
    /// [`Self::pages`] are its.
    pub(crate) fn draw_in(&mut self, window: WindowId) {
        self.room.drawing = Some(window);
    }

    /// Lets go of what windows no longer `open` showed, unless another
    /// window asked for it since. Returns whether one on screen has to be
    /// made again, as its view was still being built in one that closed.
    pub(crate) fn windows_closed(&mut self, open: &[WindowId]) -> bool {
        let gone = |window: Option<WindowId>| window.is_some_and(|id| !open.contains(&id));
        self.room.frames.retain(|window, _| !gone(*window));
        let mut again = false;
        let mut left = Vec::new();
        for (key, page) in &self.pages {
            let unseen = gone(page.asked.get().window);
            let stuck = page.building() && gone(page.window.get().map(|of| of.window_id()));
            again |= stuck && !unseen;
            if unseen || stuck {
                left.push(key.clone());
            }
        }
        for key in left {
            self.close(&key);
        }
        again
    }

    /// The page that was asked for longest ago among those `mine` picks,
    /// if no window shows it any more.
    pub(super) fn idle(&self, mine: impl Fn(&Page) -> bool) -> Option<String> {
        self.pages
            .iter()
            .filter(|(_, page)| mine(page) && !self.room.shows(page.asked.get()))
            .min_by_key(|(_, page)| page.asked.get().draw)
            .map(|(key, _)| key.clone())
    }

    /// Makes sure `owner` may start another page, and the app another: checks
    /// the creation rate limit first so a rate-limited mod never evicts idle
    /// pages, then evicts a page no element shows any more if a cap is full.
    /// Err when rate-limited or when every page is still on screen.
    pub(super) fn make_room(&mut self, owner: &str) -> Result<(), String> {
        self.room.can_create(owner)?;
        let mine = self
            .pages
            .values()
            .filter(|page| page.owner == owner)
            .count();
        if mine >= PER_MOD {
            match self.idle(|page| page.owner == owner) {
                Some(key) => self.close(&key),
                None => {
                    self.room.refused_mod.insert(owner.to_owned());
                    return Err(format!("`{owner}` already has {PER_MOD} pages"));
                },
            }
        }
        if self.pages.len() >= TOTAL {
            match self.idle(|_| true) {
                Some(key) => self.close(&key),
                None => {
                    self.room.refused_total.insert(owner.to_owned());
                    return Err(format!("the app already has {TOTAL} pages"));
                },
            }
        }
        Ok(())
    }

    /// The pages in the window being drawn, for [`presenter`], and when to draw again if a refusal this
    /// draw can clear on its own (next frame for a newly-idle slot, or at the
    /// end of a creation-rate window). The window calls it once a draw, after
    /// its elements asked for theirs.
    pub(crate) fn pages(&mut self) -> (Vec<Rc<Page>>, Retry) {
        let drawing = self.room.drawing;
        let frame = self.room.frames.entry(drawing).or_default();
        *frame = frame.saturating_add(1);
        self.room.draws = self.room.draws.saturating_add(1);
        let refused_mod: Vec<_> = self.room.refused_mod.drain().collect();
        let refused_total: Vec<_> = self.room.refused_total.drain().collect();
        let mut rate_wake = self.room.rate_wake.take();
        let mut next_frame = self.may_part();
        for owner in &refused_mod {
            if self.idle(|page| page.owner == *owner).is_some() {
                match self.room.budget_ready_at(owner) {
                    None => next_frame = true,
                    Some(at) => rate_wake = Some(rate_wake.map_or(at, |prev| prev.min(at))),
                }
            }
        }
        if !refused_total.is_empty() && self.idle(|_| true).is_some() {
            for owner in &refused_total {
                match self.room.budget_ready_at(owner) {
                    None => next_frame = true,
                    Some(at) => rate_wake = Some(rate_wake.map_or(at, |prev| prev.min(at))),
                }
            }
        }
        let retry = if next_frame {
            Retry::NextFrame
        } else if let Some(at) = rate_wake {
            Retry::At(at)
        } else {
            Retry::None
        };
        let here = |page: &&Rc<Page>| page.is_in(drawing);
        (self.pages.values().filter(here).cloned().collect(), retry)
    }

    /// Schedules or cancels a redraw for `retry` so refused pages recover once
    /// an idle slot opens on the next frame or a creation-rate window expires.
    pub(crate) fn schedule_retry(
        &mut self,
        retry: Retry,
        window: &mut Window,
        cx: &mut Context<MoonframeApp>,
    ) {
        match retry {
            // Another window's refused page still waits.
            Retry::None => {
                let mine = |(of, ..): &(Option<WindowId>, _, _)| *of == self.room.drawing;
                if self.room.wake.as_ref().is_some_and(mine) {
                    self.room.wake = None;
                }
            },
            Retry::NextFrame => {
                self.room.wake = None;
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            },
            Retry::At(at) => {
                if self
                    .room
                    .wake
                    .as_ref()
                    .is_some_and(|(_, scheduled, _)| *scheduled == at)
                {
                    return;
                }
                let delay = at
                    .saturating_duration_since(Instant::now())
                    .saturating_add(Duration::from_millis(1));
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |app, cx| {
                        app.browsers.room.wake = None;
                        cx.notify();
                    });
                });
                self.room.wake = Some((self.room.drawing, at, task));
            },
        }
    }
}
