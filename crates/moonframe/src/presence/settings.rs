//! The pages in Settings' navigation, which the host draws and an agent may
//! show the user the way to.

use {
    super::{Home, Presence, point::Points},
    crate::{app::MoonframeApp, render::spots::Spot},
    gpui_kit::*,
    std::{collections::BTreeSet, sync::mpsc},
};

/// What agents call the navigation, which is no mod's.
pub(crate) const PART: &str = "app:settings";

impl Presence {
    /// Where to note the place of the row that opens the page `label`, in the
    /// Settings window `home`: one for each agent that points at it.
    pub(crate) fn page_spots(&self, home: Home, label: &str) -> Vec<Spot> {
        let agents = self.agents.borrow();
        let there = agents
            .iter()
            .filter(|agent| agent.home == home && agent.of == PART);
        there
            .filter_map(|agent| match &agent.target {
                Some(target) => (target.reference == label).then(|| target.spot.clone()),
                None => agent.points.as_ref()?.spot_of(label),
            })
            .collect()
    }
}

impl MoonframeApp {
    /// The pointer of the agent `who` goes to the row of the page `label` in
    /// Settings, which is open; as [`Self::agent_points`].
    pub(crate) fn agent_points_at_page(
        &mut self,
        who: &str,
        label: &str,
        says: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Option<mpsc::Receiver<bool>>, String> {
        super::point::fits(says)?;
        super::still_may_act(who)?;
        let (window, _) = self.settings_shown(cx).ok_or("Settings is closed")?;
        let row = (label, BTreeSet::new());
        let points = Points::new(says, row.clone(), label.to_owned());
        Ok(self.agent_shows(who, (PART, Some(window)), row, points, cx))
    }
}
