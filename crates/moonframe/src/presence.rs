//! Agents at work in a window, as its user sees them. Before an agent's act
//! is done its pointer goes to the element, which comes into view and is
//! outlined; a pill says who is at work, with Pause and Stop. The system's
//! pointer never moves.
//!
//! The app draws all of it over the window, so that no mod can hide or fake
//! it. The agent's own thread waits meanwhile (see `agent_access`), never
//! the window's; in a window that is not drawn nothing is waited for. With
//! no agent at work the window does nothing for this.

// keep-sorted start
mod held;
mod layer;
pub(crate) mod looks;
mod point;
#[cfg(feature = "connections")]
pub(crate) mod settings;
// keep-sorted end

pub(crate) use {
    held::{Hold, is_held, may_act, still_may_act},
    looks::{COLORS, CURSORS, pick},
};

use {
    crate::render::spots::{Spot, Wanted},
    gpui_kit::*,
    moonframe_core::{Acting, Action, Node, ViewAct, Workspace, agent_mod},
    std::{
        cell::{Cell, RefCell},
        collections::BTreeSet,
        rc::Rc,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

/// What agents call the navigation of Settings, which is no mod's.
pub(crate) const SETTINGS: &str = "app:settings";

/// How long the pointer takes to an element.
const GLIDE: Duration = Duration::from_millis(280);
/// How long a click's ring takes to spread.
const RING: Duration = Duration::from_millis(450);
/// How long after its last act an agent still shows.
const LINGERS: Duration = Duration::from_secs(4);
/// How long a pause holds once nothing waits for it to end.
const FORGETS: Duration = Duration::from_secs(60);
/// How far into an element its pointer goes: in a wide row, to what it says
/// rather than the empty middle.
const INTO: Pixels = px(72.);
/// An element no larger than this is pointed at from its corner, as the
/// pointer would cover an icon.
const SMALL: Pixels = px(56.);
/// How much of a view's top or foot the pill takes.
const PILL_ROOM: Pixels = px(68.);
/// How many frames an element not drawn yet is looked for in.
const LOOKS_FOR: u32 = 2;

/// The agents at work in an app's windows: its main one, those its mods have
/// of their own, and its Settings.
#[derive(Clone, Default)]
pub(crate) struct Presence {
    agents: Rc<RefCell<Vec<Agent>>>,
    /// Where the user pressed last: a control there may have the keyboard.
    press: Rc<Cell<Option<(Home, Point<Pixels>)>>>,
}

/// The window a view is drawn in; `None` for the main one.
pub(crate) type Home = Option<WindowId>;

struct Agent {
    /// The window of its chat.
    who: String,
    /// The mod whose view it works in.
    of: String,
    /// The window that view is drawn in.
    home: Home,
    /// That view is all around the user's own work, as the shell is: only a
    /// press on what the agent uses pauses it.
    around: bool,
    /// Helpers have a one-shot cancellation instead of a resumable hold.
    on_stop: Option<Box<dyn FnOnce()>>,
    /// The element it goes to next, until a frame has said where that is.
    target: Option<Target>,
    /// Where its pointer is, or is going.
    glide: Option<Glide>,
    /// The outlined element.
    outlined: Option<(Bounds<Pixels>, Corners<Pixels>)>,
    /// Where the mod's view is drawn.
    area: Option<Bounds<Pixels>>,
    /// Where its pill is drawn, whose clicks pause nobody.
    pill: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The pill is at the view's top, its foot having what the agent uses.
    pill_on_top: bool,
    acted: Option<Instant>,
    /// It points at the outlined element for the user, and does nothing.
    points: Option<point::Points>,
    /// When it last began or did anything.
    seen: Instant,
}

struct Target {
    reference: String,
    /// What it is about to do there; none to point at it.
    act: Option<ViewAct>,
    reaches: BTreeSet<String>,
    spot: Spot,
    area: Spot,
    frames: u32,
    /// Told whether it shows.
    tell: mpsc::Sender<bool>,
}

#[derive(Clone, Copy)]
struct Glide {
    from: Point<Pixels>,
    to: Point<Pixels>,
    since: Instant,
}

/// What an agent is about to do.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    pub(crate) acting: Acting,
    /// The question the user answers first.
    pub(crate) asks: Option<String>,
    /// What the button that agrees to it says.
    pub(crate) yes: Option<String>,
    /// What the field holds that a key would send.
    pub(crate) typed: Option<String>,
    /// The field is secret: neither what it holds nor what an agent puts in
    /// it is shown.
    pub(crate) secret: bool,
}

impl Plan {
    /// What the user is shown of the act beside its question: what the field
    /// holds, or what the agent `passed`.
    pub(crate) fn shown<'a>(&'a self, passed: Option<&'a str>) -> Option<&'a str> {
        if self.secret {
            return Some("(hidden)");
        }
        self.typed.as_deref().or(passed)
    }
}

impl Presence {
    /// Has the agent `who` go to an element of the mod `of`'s view. `None`
    /// when the last one it went to was never drawn, as in a hidden window:
    /// nobody is watching.
    fn go(
        &self,
        who: &str,
        (of, home): (&str, Home),
        (reference, act): (&str, Option<&ViewAct>),
        reaches: BTreeSet<String>,
    ) -> Option<mpsc::Receiver<bool>> {
        let mut agents = self.agents.borrow_mut();
        let now = Instant::now();
        let at = agents.iter().position(|agent| agent.who == who);
        let at = at.unwrap_or_else(|| {
            agents.push(Agent::new(who, of, home));
            agents.len() - 1
        });
        let agent = &mut agents[at];
        if agent.of != of || agent.home != home {
            agent.of = of.to_owned();
            if agent.home != home {
                // One never drawn in that window says nothing of this one.
                agent.target = None;
                agent.pill.set(None);
            }
            agent.home = home;
            agent.glide = None;
            agent.area = None;
        }
        agent.seen = now;
        agent.outlined = None;
        agent.acted = None;
        agent.points = None;
        let undrawn = agent.target.is_some();
        let (tell, told) = mpsc::channel();
        agent.target = Some(Target {
            reference: reference.to_owned(),
            act: act.cloned(),
            reaches,
            spot: Spot::revealed(),
            area: Spot::default(),
            frames: 0,
            tell,
        });
        (!undrawn).then_some(told)
    }

    /// The nodes the next frame of the window `home` notes the place of:
    /// none, unless an agent is on its way to one there.
    pub(crate) fn wanted(&self, workspace: &Workspace, home: Home) -> Wanted {
        let agents = self.agents.borrow();
        let mut wanted = Wanted::default();
        for agent in agents.iter().filter(|agent| agent.home == home) {
            agent.follows(workspace, &mut wanted);
            let Some(target) = &agent.target else {
                continue;
            };
            let reaches = |owner: &str| target.reaches.contains(agent_mod(owner));
            let (of, reference) = (&agent.of, &target.reference);
            let found = match &target.act {
                Some(act) => workspace
                    .view_target(of, &reaches, reference, act)
                    .map(|found| (found.node, found.root)),
                None => workspace.view_spot(of, &reaches, reference),
            };
            if let Ok((node, root)) = found {
                wanted.add(node, target.spot.clone());
                wanted.add(root, target.area.clone());
            }
        }
        wanted
    }

    /// After everything of a frame of the window `home` is laid out: sends pointers to where it
    /// put their elements, and tells those that wait. Whether to draw again.
    fn settle(&self, home: Home, still: bool) -> bool {
        let mut again = false;
        let mut agents = self.agents.borrow_mut();
        for agent in agents.iter_mut().filter(|agent| agent.home == home) {
            let Some(target) = &mut agent.target else {
                again |= agent.follow();
                continue;
            };
            again = true;
            target.frames += 1;
            if let Some(area) = target.area.take() {
                agent.area = Some(area.visible);
            }
            let found = target.spot.take();
            if found.as_ref().is_some_and(|found| found.moving) {
                target.frames = 0;
                continue;
            }
            let found = found.filter(|found| !found.visible.is_empty());
            if found.is_none() && target.frames < LOOKS_FOR {
                continue;
            }
            if let Some(found) = &found {
                let shown = found.visible;
                let to = tip(shown);
                if let Some(area) = agent.area {
                    // It stays where it is until it would be in the way.
                    let (top, foot) = (area.top() + PILL_ROOM, area.bottom() - PILL_ROOM);
                    if agent.pill_on_top && shown.top() < top {
                        agent.pill_on_top = false;
                    } else if !agent.pill_on_top && shown.bottom() > foot {
                        agent.pill_on_top = shown.top() >= top;
                    }
                }
                let now = Instant::now();
                let from = match agent.glide {
                    _ if still => to,
                    Some(glide) => glide.at(now),
                    None => to + point(px(90.), px(70.)),
                };
                agent.glide = Some(Glide {
                    from,
                    to,
                    since: now,
                });
                agent.outlined = Some((found.visible, found.corners));
            }
            let _ = target.tell.send(found.is_some());
            agent.target = None;
        }
        agents.retain(|agent| !agent.lost() || is_held(&agent.who));
        again
    }

    /// The agent `who` did what it went there for.
    fn acted(&self, who: &str) {
        let now = Instant::now();
        for agent in self.agents.borrow_mut().iter_mut() {
            if agent.who == who {
                agent.acted = agent.outlined.is_some().then_some(now);
                agent.seen = now;
            }
        }
    }

    #[cfg(feature = "chat")]
    pub(crate) fn on_stop(&self, who: &str, stop: impl FnOnce() + 'static) {
        if let Some(agent) = self.agents.borrow_mut().iter_mut().find(|a| a.who == who) {
            agent.on_stop = Some(Box::new(stop));
        }
    }

    fn with(&self, who: &str, change: impl FnOnce(&mut Agent)) {
        if let Some(agent) = self.agents.borrow_mut().iter_mut().find(|a| a.who == who) {
            change(agent);
        }
    }

    /// Whether `who` shows, in a window that is still open.
    fn has(&self, who: &str, cx: &App) -> bool {
        let agents = self.agents.borrow();
        agents
            .iter()
            .any(|agent| agent.who == who && is_open(agent.home, cx))
    }

    /// Whether agents are at work in the window `home`.
    pub(crate) fn is_in(&self, home: Home) -> bool {
        self.agents.borrow().iter().any(|agent| agent.home == home)
    }

    /// Forgets the agents that are done; whether any went.
    fn tidy(&self) -> bool {
        let now = Instant::now();
        let mut agents = self.agents.borrow_mut();
        let before = agents.len();
        agents.retain(|agent| {
            let past = now.saturating_duration_since(agent.seen);
            match held::of(&agent.who) {
                // It says so until the user lets it.
                Some(Hold::Stopped) => true,
                Some(Hold::Paused) if past >= FORGETS => {
                    held::run_out(&agent.who);
                    false
                },
                Some(Hold::Paused) => true,
                None => past < agent.lingers(),
            }
        });
        agents.len() != before
    }

    /// Pauses those `is` says are where the user is; one paused already stays
    /// so for longer. Whether any was.
    fn pause(&self, is: impl Fn(&Agent) -> bool) -> bool {
        let mut paused = false;
        for agent in self.agents.borrow_mut().iter_mut() {
            let there = match held::of(&agent.who) {
                None => agent.seen.elapsed() < LINGERS,
                Some(hold) => hold == Hold::Paused,
            };
            if there && agent.points.is_none() && is(agent) {
                held::set(&agent.who, Some(Hold::Paused));
                agent.seen = Instant::now();
                paused = true;
            }
        }
        paused
    }

    /// The user pressed at `position` in the window `home`. Whether that
    /// paused an agent or took a glow away, which the next frame shows.
    pub(crate) fn pressed(&self, home: Home, position: Point<Pixels>) -> bool {
        let on_pill = self.agents.borrow().iter().any(|agent| {
            let pill = agent.pill.get().filter(|_| agent.home == home);
            pill.is_some_and(|pill| pill.contains(&position))
        });
        // The pill has no use for keys, and letting an agent go on is not
        // working where it does.
        self.press.set((!on_pill).then_some((home, position)));
        let seen = self.seen_pointed();
        let paused = !on_pill && self.pause(|agent| agent.is_at(home, position));
        seen || paused
    }

    /// A key went to a view of the mod `owner`.
    fn typed(&self, owner: &str) -> bool {
        self.pause(|agent| !agent.around && agent_mod(owner) == agent_mod(&agent.of))
    }

    /// A key went to whatever the user pressed last in the window `home`.
    fn typed_at_press(&self, home: Home) -> bool {
        let press = self.press.get().filter(|(there, _)| *there == home);
        press.is_some_and(|(_, press)| self.pause(|agent| agent.is_at(home, press)))
    }

    /// Where the pills are drawn.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn pills(&self) -> Vec<Bounds<Pixels>> {
        let agents = self.agents.borrow();
        agents.iter().filter_map(|agent| agent.pill.get()).collect()
    }

    /// As if that long had passed since the agents did anything.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn wait(&self, long: Duration) {
        for agent in self.agents.borrow_mut().iter_mut() {
            agent.seen = agent.seen.checked_sub(long).unwrap_or(agent.seen);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.agents.borrow().is_empty()
    }
}

impl Agent {
    fn new(who: &str, of: &str, home: Home) -> Self {
        Self {
            who: who.to_owned(),
            of: of.to_owned(),
            home,
            around: false,
            on_stop: None,
            target: None,
            glide: None,
            outlined: None,
            area: None,
            pill: Rc::default(),
            pill_on_top: false,
            acted: None,
            points: None,
            seen: Instant::now(),
        }
    }

    fn is_at(&self, home: Home, position: Point<Pixels>) -> bool {
        let area = if self.around {
            self.outlined.map(|(element, _)| element)
        } else {
            self.area
        };
        self.home == home && area.is_some_and(|area| area.contains(&position))
    }
}

fn is_open(home: Home, cx: &App) -> bool {
    home.is_none_or(|id| cx.windows().iter().any(|window| window.window_id() == id))
}

/// Where in an element its pointer goes.
fn tip(shown: Bounds<Pixels>) -> Point<Pixels> {
    if shown.size.width <= SMALL && shown.size.height <= SMALL {
        return shown.bottom_right() - point(px(7.), px(7.));
    }
    point(
        shown.left() + INTO.min(shown.size.width / 2.),
        shown.center().y,
    )
}

impl Glide {
    /// Where it is, slowing as it arrives.
    fn at(&self, now: Instant) -> Point<Pixels> {
        let t = now.saturating_duration_since(self.since).as_secs_f32() / GLIDE.as_secs_f32();
        let eased = 1. - (1. - t.min(1.)).powi(3);
        self.from + (self.to - self.from) * eased
    }

    fn moves(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.since) < GLIDE
    }
}

impl crate::app::MoonframeApp {
    /// What the agent `who` is about to do to the element `reference`, whose
    /// pointer sets out for it; the receiver hears whether the user sees it.
    pub(crate) fn agent_goes(
        &mut self,
        who: &str,
        asked: &str,
        reference: &str,
        act: &ViewAct,
        cx: &mut Context<Self>,
    ) -> Result<(Plan, Option<mpsc::Receiver<bool>>), String> {
        let (name, may) = self.agent_view(asked)?;
        let plan = self.agent_plan(asked, reference, act, cx)?;
        let home = self.home_of(&name, cx);
        let told = (self.presence).go(who, (&name, home), (reference, Some(act)), may);
        let around = self.workspace.asks_first(&name);
        self.presence.with(who, |agent| agent.around = around);
        cx.notify();
        Ok((plan, told))
    }

    /// The user holds `who`, who asks to act on the mod `of`: this window
    /// shows the pill that lets it go on, if the one that did was closed.
    pub(crate) fn agent_waits(&self, who: &str, of: &str, cx: &mut Context<Self>) {
        let shown = self.workspace.agent_view(of);
        let shown = shown.as_deref().unwrap_or(of);
        let home = match of {
            SETTINGS => self.settings_open(cx),
            _ => self.home_of(shown, cx),
        };
        let around = self.workspace.asks_first(shown);
        let this = cx.entity_id();
        let others = crate::app::main_windows(cx);
        for who in held::holding(who) {
            let shows =
                |app: &Entity<Self>| app.entity_id() != this && app.read(cx).presence.has(&who, cx);
            if self.presence.has(&who, cx) || others.iter().any(shows) {
                continue;
            }
            let mut agents = self.presence.agents.borrow_mut();
            // It may have been at work in a window closed since.
            agents.retain(|agent| agent.who != who);
            agents.push(Agent {
                around,
                ..Agent::new(&who, of, home)
            });
            drop(agents);
            self.tidy_agents(FORGETS, cx);
            cx.notify();
        }
    }

    /// What `act` on the element would do now.
    pub(crate) fn agent_plan(
        &self,
        asked: &str,
        reference: &str,
        act: &ViewAct,
        cx: &App,
    ) -> Result<Plan, String> {
        let (name, may) = self.agent_view(asked)?;
        let reaches = |owner: &str| may.contains(agent_mod(owner));
        let target = self
            .workspace
            .agent_target(&name, &reaches, reference, act)?;
        let typed = match &target.acting {
            Acting::FieldKey {
                owner, id, value, ..
            } => {
                let live = id.as_ref().and_then(|id| self.inputs.text(owner, id, cx));
                Some(live.unwrap_or_else(|| value.clone()))
            },
            _ => None,
        };
        Ok(Plan {
            typed,
            secret: matches!(target.node, Node::Input(input) if input.secret),
            acting: target.acting,
            asks: target.asks,
            yes: target.yes,
        })
    }

    /// The agent `who` does as planned, unless the view changed since: what
    /// the user saw it go to is what it does.
    pub(crate) fn agent_acts(
        &mut self,
        who: &str,
        (asked, reference, act): (&str, &str, &ViewAct),
        plan: &Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let done = self.agent_does(who, (asked, reference, act), plan, window, cx);
        if done.is_ok() {
            self.presence.acted(who);
        }
        self.agent_rests(cx);
        done
    }

    /// An agent set out, and did it or not: its pointer goes unless it goes
    /// on soon.
    pub(crate) fn agent_rests(&self, cx: &mut Context<Self>) {
        self.tidy_agents(LINGERS, cx);
        cx.notify();
    }

    fn agent_does(
        &mut self,
        who: &str,
        (asked, reference, act): (&str, &str, &ViewAct),
        plan: &Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        still_may_act(who)?;
        if self.agent_plan(asked, reference, act, cx).as_ref() != Ok(plan) {
            return Err(
                "the view changed on the way there, and nothing was done: look again".to_owned(),
            );
        }
        self.do_acting(plan.acting.clone(), window, cx)
    }

    /// Lets an agent go on, or not, as the pill says.
    fn hold_agent(&mut self, who: &str, hold: Option<Hold>, cx: &mut Context<Self>) {
        let mut agents = self.presence.agents.borrow_mut();
        if let Some(index) = agents.iter().position(|agent| agent.who == who) {
            if hold == Some(Hold::Stopped)
                && let Some(stop) = agents[index].on_stop.take()
            {
                stop();
                agents.remove(index);
                // Release a paused call only after its action ticket is invalid.
                held::set(who, None);
                cx.notify();
                return;
            }
            agents[index].seen = Instant::now();
        }
        drop(agents);
        held::set(who, hold);
        let after = if hold == Some(Hold::Paused) {
            FORGETS
        } else {
            LINGERS
        };
        self.tidy_agents(after, cx);
        cx.notify();
    }

    /// A key was pressed: agents at work where the keyboard is wait. Those
    /// where a shortcut or an overlay's key goes instead are told by
    /// [`Self::agents_yield_to`].
    pub(crate) fn agents_yield(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.presence.is_empty() {
            return;
        }
        let paused = match self.types_in(window, cx) {
            Some(owner) => self.presence.typed(&owner),
            None => {
                let stacks = self.focus_keys.get(&window.window_handle().window_id());
                let mut paused = false;
                for stack in stacks.into_iter().flatten() {
                    if stack.holds_focus(window, cx) {
                        paused |= self.presence.typed(&stack.owner);
                    }
                }
                // A diagram, a divider or a list may have it without either.
                paused | self.presence.typed_at_press(self.home(window))
            },
        };
        if paused {
            self.user_took_over(cx);
        }
    }

    /// The mod whose field or terminal has the keyboard.
    fn types_in(&self, window: &Window, cx: &App) -> Option<String> {
        if let Some((wiring, _)) = self.inputs.focused(window, cx) {
            return Some(wiring.owner);
        }
        #[cfg(feature = "terminal")]
        if let Some((key, _)) = self.terminals.focused(window) {
            return Some(key);
        }
        None
    }

    /// The user's key does `action` for the mod `from`: agents at work in
    /// its view, or in the one that hears it, wait.
    pub(crate) fn agents_yield_to(&mut self, from: &str, action: &Action, cx: &mut Context<Self>) {
        if self.presence.is_empty() {
            return;
        }
        let mut paused = self.presence.typed(from);
        if let Action::Send { to: Some(to), .. } = action
            && let Some(to) = self.workspace.recipient(from, to)
        {
            paused |= self.presence.typed(&to);
        }
        if paused {
            self.user_took_over(cx);
        }
    }

    /// The user is where agents work, by a press or a key: those wait.
    pub(crate) fn user_took_over(&mut self, cx: &mut Context<Self>) {
        self.tidy_agents(FORGETS, cx);
        cx.notify();
    }

    /// Looks once, `after` that long, whether agents are done.
    fn tidy_agents(&self, after: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |app, cx| {
            cx.background_executor()
                .timer(after + Duration::from_millis(20))
                .await;
            let _ = app.update(cx, |app, cx| {
                if app.presence.tidy() {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::presence::{Presence, looks},
        moonframe_core::ViewAct,
        std::collections::BTreeSet,
    };

    #[test]
    fn helpers_keep_independent_live_targets_in_one_window() {
        let presence = Presence::default();
        let mut replies = Vec::new();
        let mut colors = BTreeSet::new();
        for (slot, name) in ["Reviewer", "Tester", "Writer"].iter().enumerate() {
            let who = format!("helper:{slot}:{name}:team");
            let appearance = looks::of(&who);
            assert_eq!(appearance.name, *name);
            assert!(colors.insert(appearance.color));
            replies.push(
                presence
                    .go(
                        &who,
                        ("window-3#shown", None),
                        (&format!("e{slot}"), Some(&ViewAct::Click)),
                        BTreeSet::new(),
                    )
                    .unwrap(),
            );
        }
        let agents = presence.agents.borrow();
        assert_eq!(agents.len(), replies.len());
        for (slot, agent) in agents.iter().enumerate() {
            let target = agent.target.as_ref().unwrap();
            assert_eq!(target.reference, format!("e{slot}"));
            target.tell.send(slot == 1).unwrap();
        }
        assert_eq!(
            replies
                .into_iter()
                .map(|r| r.recv().unwrap())
                .collect::<Vec<_>>(),
            [false, true, false]
        );
    }

    #[test]
    fn an_agent_never_seen_in_one_window_is_waited_for_in_the_next() {
        let presence = Presence::default();
        let go = |home: Option<u64>| {
            let view = ("tool", home.map(Into::into));
            presence.go("roams", view, ("e0", None), BTreeSet::new())
        };
        assert!(go(None).is_some());
        assert!(go(None).is_none(), "nobody watches that window");
        assert!(go(Some(7)).is_some(), "another may well be watched");
        assert!(go(Some(7)).is_none());
    }
}
