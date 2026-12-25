//! Agents at work in a window, as its user sees them. Before an agent's act
//! is done its pointer goes to the element, which comes into view and is
//! outlined; a pill says who is at work, with Pause and Stop. The system's
//! pointer never moves.
//!
//! The app draws all of it over the window, so that no mod can hide or fake
//! it. The agent's own thread waits meanwhile (see `agent_access`), never
//! the window's; in a window that is not drawn nothing is waited for. With
//! no agent at work the window does nothing for this.

mod held;
mod layer;
mod looks;

pub(crate) use {
    held::{Hold, may_act},
    looks::{COLORS, CURSORS, pick},
};

use {
    crate::render::spots::{Spot, Wanted},
    gpui_kit::*,
    moonframe_core::{Acting, ViewAct, Workspace, agent_mod},
    std::{
        cell::{Cell, RefCell},
        collections::BTreeSet,
        rc::Rc,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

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
/// How much of a view's top or foot the pill takes.
const PILL_ROOM: Pixels = px(68.);
/// How many frames an element not drawn yet is looked for in.
const LOOKS_FOR: u32 = 2;

/// The agents at work in one window.
#[derive(Clone, Default)]
pub(crate) struct Presence(Rc<RefCell<Vec<Agent>>>);

struct Agent {
    /// The window of its chat.
    who: String,
    /// The mod whose view it works in.
    of: String,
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
    /// When it last began or did anything.
    seen: Instant,
}

struct Target {
    reference: String,
    act: ViewAct,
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
    /// What the field holds that a key would send.
    pub(crate) typed: Option<String>,
}

impl Presence {
    /// Has the agent `who` go to an element of the mod `of`'s view. `None`
    /// when the last one it went to was never drawn, as in a hidden window:
    /// nobody is watching.
    fn go(
        &self,
        who: &str,
        of: &str,
        (reference, act): (&str, &ViewAct),
        reaches: BTreeSet<String>,
    ) -> Option<mpsc::Receiver<bool>> {
        let mut agents = self.0.borrow_mut();
        let now = Instant::now();
        let at = agents.iter().position(|agent| agent.who == who);
        let at = at.unwrap_or_else(|| {
            agents.push(Agent {
                who: who.to_owned(),
                of: of.to_owned(),
                target: None,
                glide: None,
                outlined: None,
                area: None,
                pill: Rc::default(),
                pill_on_top: false,
                acted: None,
                seen: now,
            });
            agents.len() - 1
        });
        let agent = &mut agents[at];
        if agent.of != of {
            agent.of = of.to_owned();
            agent.glide = None;
            agent.area = None;
        }
        agent.seen = now;
        agent.outlined = None;
        let undrawn = agent.target.is_some();
        let (tell, told) = mpsc::channel();
        agent.target = Some(Target {
            reference: reference.to_owned(),
            act: act.clone(),
            reaches,
            spot: Spot::revealed(),
            area: Spot::default(),
            frames: 0,
            tell,
        });
        (!undrawn).then_some(told)
    }

    /// The nodes the next frame notes the place of: none, unless an agent
    /// is on its way to one.
    pub(crate) fn wanted(&self, workspace: &Workspace) -> Wanted {
        let agents = self.0.borrow();
        let mut wanted = Wanted::new();
        for agent in agents.iter() {
            let Some(target) = &agent.target else {
                continue;
            };
            let reaches = |owner: &str| target.reaches.contains(agent_mod(owner));
            let found = workspace.view_target(&agent.of, &reaches, &target.reference, &target.act);
            if let Ok(found) = found {
                wanted.push((std::ptr::from_ref(found.node), target.spot.clone()));
                wanted.push((std::ptr::from_ref(found.root), target.area.clone()));
            }
        }
        wanted
    }

    /// After everything of a frame is laid out: sends pointers to where it
    /// put their elements, and tells those that wait. Whether to draw again.
    fn settle(&self, still: bool) -> bool {
        let mut again = false;
        for agent in self.0.borrow_mut().iter_mut() {
            let Some(target) = &mut agent.target else {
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
                let to = point(
                    shown.left() + INTO.min(shown.size.width / 2.),
                    shown.center().y,
                );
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
        again
    }

    /// The agent `who` did what it went there for.
    fn acted(&self, who: &str) {
        let now = Instant::now();
        for agent in self.0.borrow_mut().iter_mut() {
            if agent.who == who {
                agent.acted = agent.outlined.is_some().then_some(now);
                agent.seen = now;
            }
        }
    }

    /// Forgets the agents that are done; whether any went.
    fn tidy(&self) -> bool {
        let now = Instant::now();
        let mut agents = self.0.borrow_mut();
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
                None => past < LINGERS,
            }
        });
        agents.len() != before
    }

    /// Pauses those `is` says are where the user is; one paused already stays
    /// so for longer. Whether any was.
    fn pause(&self, is: impl Fn(&Agent) -> bool) -> bool {
        let mut paused = false;
        for agent in self.0.borrow_mut().iter_mut() {
            let there = match held::of(&agent.who) {
                None => agent.seen.elapsed() < LINGERS,
                Some(hold) => hold == Hold::Paused,
            };
            if there && is(agent) {
                held::set(&agent.who, Some(Hold::Paused));
                agent.seen = Instant::now();
                paused = true;
            }
        }
        paused
    }

    /// The user pressed at `position`.
    pub(crate) fn pressed(&self, position: Point<Pixels>) -> bool {
        self.pause(|agent| {
            agent.area.is_some_and(|area| area.contains(&position))
                && !agent
                    .pill
                    .get()
                    .is_some_and(|pill| pill.contains(&position))
        })
    }

    /// The user typed in a field of the mod `owner`.
    pub(crate) fn typed(&self, owner: &str) -> bool {
        self.pause(|agent| agent_mod(owner) == agent_mod(&agent.of))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }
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
        let told = self.presence.go(who, &name, (reference, act), may);
        cx.notify();
        Ok((plan, told))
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
            .view_target(&name, &reaches, reference, act)?;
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
            acting: target.acting,
            asks: target.asks,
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
        if self.agent_plan(asked, reference, act, cx).as_ref() != Ok(plan) {
            return Err(
                "the view changed on the way there, and nothing was done: look again".to_owned(),
            );
        }
        self.do_acting(plan.acting.clone(), window, cx)?;
        self.presence.acted(who);
        self.tidy_agents(LINGERS, cx);
        cx.notify();
        Ok(())
    }

    /// Lets an agent go on, or not, as the pill says.
    fn hold_agent(&mut self, who: &str, hold: Option<Hold>, cx: &mut Context<Self>) {
        held::set(who, hold);
        for agent in self.presence.0.borrow_mut().iter_mut() {
            if agent.who == who {
                agent.seen = Instant::now();
            }
        }
        let after = if hold == Some(Hold::Paused) {
            FORGETS
        } else {
            LINGERS
        };
        self.tidy_agents(after, cx);
        cx.notify();
    }

    /// A key was pressed: agents at work where it is typed wait.
    pub(crate) fn agents_yield(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.presence.is_empty() {
            return;
        }
        let field = self.inputs.focused(window, cx);
        if field.is_some_and(|(wiring, _)| self.presence.typed(&wiring.owner)) {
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
