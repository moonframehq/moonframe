//! The pages in Settings' navigation, which the host draws and an agent may
//! show the user the way to, or open.

use {
    super::{Home, Presence, SETTINGS, point::Points},
    crate::{app::MoonframeApp, render::spots::Spot},
    gpui_kit::*,
    moonframe_core::ViewAct,
    std::{collections::BTreeSet, sync::mpsc},
};

impl Presence {
    /// Where to note the place of the row that opens the page `reference`, in
    /// the Settings window `home`: one for each agent that goes there.
    pub(crate) fn page_spots(&self, home: Home, reference: &str) -> Vec<Spot> {
        let agents = self.agents.borrow();
        let there = agents
            .iter()
            .filter(|agent| agent.home == home && agent.of == SETTINGS);
        there
            .filter_map(|agent| match &agent.target {
                Some(target) => (target.reference == reference).then(|| target.spot.clone()),
                None => agent.points.as_ref()?.spot_of(reference),
            })
            .collect()
    }
}

impl MoonframeApp {
    /// The pointer of the agent `who` goes to the row of the page `reference`
    /// in Settings, which is open; as [`Self::agent_points`].
    pub(crate) fn agent_points_at_page(
        &mut self,
        who: &str,
        (reference, label): (&str, &str),
        says: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<Option<mpsc::Receiver<bool>>, String> {
        super::point::fits(says)?;
        super::still_may_act(who)?;
        let (window, _) = self.settings_shown(cx).ok_or("Settings is closed")?;
        let row = (reference, BTreeSet::new());
        let points = Points::new(says, row.clone(), label.to_owned());
        Ok(self.agent_shows(who, (SETTINGS, Some(window)), row, points, cx))
    }

    /// The agent `who` is about to open the page `reference` from its row in
    /// `window`, which is Settings: a press there pauses it, as in any view.
    pub(crate) fn agent_goes_to_page(
        &self,
        who: &str,
        reference: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<mpsc::Receiver<bool>> {
        let view = (SETTINGS, self.home(window));
        let row = (reference, Some(&ViewAct::Click));
        let told = self.presence.go(who, view, row, BTreeSet::new());
        let whole = Bounds::new(Point::default(), window.viewport_size());
        self.presence.with(who, |agent| {
            agent.around = false;
            agent.area = Some(whole);
        });
        cx.notify();
        told
    }

    /// The agent `who` opened the page it went to.
    pub(crate) fn agent_opened_page(&self, who: &str, cx: &mut Context<Self>) {
        self.presence.acted(who);
        self.agent_rests(cx);
    }
}
