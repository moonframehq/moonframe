//! An agent that shows the user where something is: its pointer goes there and
//! the element glows, with a line about it if the agent has one. It does
//! nothing to the element, so it needs no yes, and the user's next press
//! anywhere takes it away rather than pausing the agent.

use {
    super::{Agent, Home, LINGERS, Presence},
    crate::app::MoonframeApp,
    gpui_kit::*,
    std::{
        collections::BTreeSet,
        f32::consts::TAU,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// How long it stays when the user presses nowhere.
const STAYS: Duration = Duration::from_secs(30);
/// How long the glow takes to come and go once, and how often it does before
/// it stands still: a window with nothing new in it draws no frames.
const BREATH: Duration = Duration::from_millis(1100);
const BREATHS: u32 = 4;
/// How bright the glow is at rest.
const REST: f32 = 0.6;
/// Longest line about an element, in characters.
const MAX_SAID: usize = 160;

pub(super) struct Points {
    since: Instant,
    pub(super) says: Option<String>,
}

impl Points {
    fn new(says: Option<&str>) -> Self {
        let says = says.map(|says| says.split_whitespace().collect::<Vec<_>>().join(" "));
        Self {
            since: Instant::now(),
            says: says.filter(|says| !says.is_empty()),
        }
    }

    pub(super) fn breathes(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < BREATH * BREATHS
    }

    /// How bright the glow is, from 0 to 1.
    pub(super) fn glow(&self, now: Instant, still: bool) -> f32 {
        if still || !self.breathes(now) {
            return REST;
        }
        let past = now.saturating_duration_since(self.since).as_secs_f32() / BREATH.as_secs_f32();
        // It starts and ends at rest, so that it never jumps.
        REST + (1. - REST) * (past * TAU).sin()
    }
}

impl Agent {
    /// How long after it last did anything it still shows.
    pub(super) fn lingers(&self) -> Duration {
        if self.points.is_some() {
            STAYS
        } else {
            LINGERS
        }
    }
}

impl Presence {
    /// The window `home` shows something else now: nothing there is what was
    /// pointed at. The rows that lead there stay.
    #[cfg(feature = "connections")]
    pub(crate) fn turned(&self, home: Home) {
        let mut agents = self.agents.borrow_mut();
        agents.retain(|agent| {
            agent.points.is_none() || agent.home != home || agent.of == super::settings::PART
        });
    }

    /// The user pressed somewhere: they saw what was pointed at.
    pub(super) fn seen_pointed(&self) {
        let mut agents = self.agents.borrow_mut();
        agents.retain(|agent| agent.points.is_none() || super::is_held(&agent.who));
    }

    /// The elements that glow, with the line about each.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn pointed(&self) -> Vec<(Option<Bounds<Pixels>>, Option<String>)> {
        let agents = self.agents.borrow();
        let points = agents.iter().filter_map(|agent| {
            let points = agent.points.as_ref()?;
            Some((agent.outlined.map(|(at, _)| at), points.says.clone()))
        });
        points.collect()
    }
}

/// An error for a line too long to show.
pub(super) fn fits(says: Option<&str>) -> Result<(), String> {
    if says.is_some_and(|says| says.chars().count() > MAX_SAID) {
        return Err(format!("`say` is at most {MAX_SAID} characters"));
    }
    Ok(())
}

impl MoonframeApp {
    /// The pointer of the agent `who` goes to the element `reference`, which
    /// glows; the receiver hears whether the user sees it.
    pub(crate) fn agent_points(
        &mut self,
        who: &str,
        (asked, reference): (&str, &str),
        says: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Option<mpsc::Receiver<bool>>, String> {
        fits(says)?;
        super::still_may_act(who)?;
        let (name, may) = self.agent_view(asked)?;
        let reaches = |owner: &str| may.contains(moonframe_core::agent_mod(owner));
        self.workspace.view_spot(&name, &reaches, reference)?;
        let home = self.home_of(&name, cx);
        Ok(self.agent_shows(who, (&name, home), (reference, may), says, cx))
    }

    pub(super) fn agent_shows(
        &self,
        who: &str,
        of: (&str, Home),
        (reference, may): (&str, BTreeSet<String>),
        says: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<mpsc::Receiver<bool>> {
        let told = self.presence.go(who, of, (reference, None), may);
        let mut agents = self.presence.agents.borrow_mut();
        if let Some(agent) = agents.iter_mut().find(|agent| agent.who == who) {
            agent.points = Some(Points::new(says));
        }
        drop(agents);
        self.tidy_agents(STAYS, cx);
        cx.notify();
        told
    }
}

#[cfg(test)]
mod tests {
    use super::{BREATH, Points, REST};

    #[test]
    fn a_glow_comes_to_rest_and_asks_for_no_more_frames() {
        let points = Points::new(Some("  Your new\n app "));
        assert_eq!(points.says.as_deref(), Some("Your new app"));
        let at = |breaths: f32| points.since + BREATH.mul_f32(breaths);
        assert!(points.glow(at(0.25), false) > 0.95);
        assert!(points.breathes(at(3.9)) && !points.breathes(at(4.1)));
        for (when, still) in [(at(0.), false), (at(4.1), false), (at(0.25), true)] {
            assert!((points.glow(when, still) - REST).abs() < 0.01);
        }
        assert_eq!(Points::new(Some(" ")).says, None);
    }
}
