//! `ui.agent_map { show = "list" }`: what the agents said to each other, as
//! moonframe-agent-map's `TalkView` lists and replays it. All of it happens
//! there; the mod gives the text and keeps the filters. With `show = "flow"`
//! the same view replays who sent events to whom.

use {
    super::text,
    crate::hosted::Messenger,
    gpui_kit::*,
    moonframe_agent_map::{
        Flow, Talk,
        talk::{GROUPS, Group, Shown},
        view::{TalkEvent, TalkView},
    },
    moonframe_core::Data,
    std::sync::Arc,
};

enum Read {
    Talk(Arc<Talk>),
    Flow(Arc<Flow>),
}

pub(super) struct TalkHost {
    view: Entity<TalkView>,
    /// What the mod last gave, so it is read once.
    data: Data,
    /// It is a flow, not a list.
    flows: bool,
    /// Something was read: until then a flow would look like an empty list.
    given: bool,
    hidden: Data,
    reading: Option<Task<()>>,
    pub(super) problem: Option<String>,
    _events: Subscription,
}

impl TalkHost {
    pub(super) fn new(messenger: Messenger, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let view = cx.new(TalkView::new);
            let events = cx.subscribe(&view, move |host: &mut Self, _, event: &TalkEvent, _| {
                let TalkEvent::Shown(shown) = event;
                // The props will say so too.
                host.hidden = names(*shown);
                messenger.send(Data::map([("hidden".to_owned(), host.hidden.clone())]));
            });
            Self {
                view,
                data: Data::Nil,
                flows: false,
                given: false,
                hidden: Data::Nil,
                reading: None,
                problem: None,
                _events: events,
            }
        })
    }

    /// What to draw, once there is.
    pub(super) fn shown(&self) -> Option<AnyView> {
        (self.given || !self.flows).then(|| self.view.clone().into())
    }

    pub(super) fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        let get = |key: &str| props.get(key).cloned().unwrap_or(Data::Nil);
        let hidden = get("hidden");
        if hidden != self.hidden {
            self.view
                .update(cx, |view, cx| view.set_shown(shown(&hidden), cx));
            self.hidden = hidden;
        }
        let flows = get("show").as_str() == Some("flow");
        let data = get(if flows {
            "flow"
        } else {
            "talk"
        });
        if data != self.data || flows != self.flows {
            self.flows = flows;
            self.read(&data, cx);
            self.data = data;
        }
    }

    fn read(&mut self, data: &Data, cx: &mut Context<Self>) {
        let Some(text) = text(data) else {
            return;
        };
        let flows = self.flows;
        let read = cx.background_spawn(async move {
            Ok(if flows {
                Read::Flow(Arc::new(Flow::read(&text)?))
            } else {
                Read::Talk(Arc::new(Talk::read(&text)?))
            })
        });
        self.reading = Some(cx.spawn(async move |host, cx| {
            let read: Result<Read, String> = read.await;
            let _ = host.update(cx, |host, cx| {
                match read {
                    Ok(read) => {
                        host.problem = None;
                        host.given = true;
                        host.view.update(cx, |view, cx| match read {
                            Read::Talk(talk) => view.set_talk(talk, cx),
                            Read::Flow(flow) => view.set_flow(flow, cx),
                        });
                    },
                    Err(problem) => host.problem = Some(problem),
                }
                cx.notify();
            });
        }));
    }
}

/// The group's name in `hidden`.
fn name(group: Group) -> &'static str {
    match group {
        Group::Talk => "talk",
        Group::Control => "control",
        Group::Chats => "chats",
        Group::Shared => "shared",
        Group::Own => "own",
        // One a later Moonkit reads, which has no filter here.
        _ => "other",
    }
}

/// The user's side of the messages, as `hidden` calls it.
const YOU: &str = "you";

fn names(shown: Shown) -> Data {
    let hidden = GROUPS.iter().filter(|group| !shown.has(**group));
    let hidden = hidden.map(|group| name(*group));
    let you = shown.between.then_some(YOU);
    Data::List(
        hidden
            .chain(you)
            .map(|name| Data::String(name.to_owned()))
            .collect(),
    )
}

fn shown(hidden: &Data) -> Shown {
    let mut shown = Shown::default();
    let Data::List(names) = hidden else {
        return shown;
    };
    let has = |name: &str| names.iter().any(|one| one.as_str() == Some(name));
    for group in GROUPS.iter().filter(|group| has(name(**group))) {
        shown.toggle(*group);
    }
    shown.between = has(YOU);
    shown
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use {
        super::{Data, Flow, Group, Shown, Talk, TalkView, names, shown},
        gpui_kit::{AppContext as _, TestAppContext},
        std::sync::Arc,
    };

    #[test]
    fn what_is_hidden_comes_back_the_same() {
        let mut one = Shown::default();
        assert_eq!(names(one), Data::List(Vec::new()));
        one.toggle(Group::Own);
        one.between = true;
        assert_eq!(shown(&names(one)), one);
        assert_eq!(shown(&Data::Nil), Shown::default());
    }
    fn day(messages: &str) -> Arc<Talk> {
        let text = format!(r#"{{"from":0,"at":9,"agents":[],"messages":[{messages}]}}"#);
        Arc::new(Talk::read(&text).unwrap())
    }

    /// The filters are changed while the messages just given are worked out.
    #[gpui_kit::test]
    fn a_filter_does_not_lose_what_came_with_it(cx: &mut TestAppContext) {
        let view = cx.new(TalkView::new);
        view.update(cx, |view, cx| view.set_talk(day(""), cx));
        cx.run_until_parked();
        let said =
            r#"{"id":"1","at":1,"from":"user","to":"user","kind":"prompt","words":"silent"}"#;
        view.update(cx, |view, cx| {
            view.set_talk(day(said), cx);
            view.set_shown(shown(&Data::List(vec![Data::String("own".to_owned())])), cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert_eq!(view.talk().lines.len(), 1));
    }

    /// Nothing moves in a flow until an event comes that was not there before.
    #[gpui_kit::test]
    fn a_new_event_is_seen_to_come(cx: &mut TestAppContext) {
        let flow = |events: &str| {
            let text = format!(
                r#"{{"from":0,"at":100,"streams":[{{"name":"a/b","by":"a"}}],"follows":[],"events":[{events}]}}"#
            );
            Arc::new(Flow::read(&text).unwrap())
        };
        let view = cx.new(TalkView::new);
        let mut show = |events: &str| {
            view.update(cx, |view, cx| view.set_flow(flow(events), cx));
            cx.run_until_parked();
            view.read_with(cx, |view, _| view.is_moving())
        };
        assert!(!show("[0,1,98]"));
        assert!(!show("[0,1,98]"));
        assert!(show("[0,1,98],[0,2,99]"));
    }
}
