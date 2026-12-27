//! `ui.agent_map { show = "list" }`: what the agents said to each other, as
//! moonframe-agent-map's `TalkView` lists and replays it. All of it happens
//! there; the mod gives the text and keeps the filters.

use {
    super::text,
    crate::hosted::Messenger,
    gpui_kit::*,
    moonframe_agent_map::{
        Talk,
        talk::{GROUPS, Group, Shown},
        view::{TalkEvent, TalkView},
    },
    moonframe_core::Data,
    std::sync::Arc,
};

pub(super) struct TalkHost {
    pub(super) view: Entity<TalkView>,
    /// What the mod last gave, so it is read once.
    data: Data,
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
                hidden: Data::Nil,
                reading: None,
                problem: None,
                _events: events,
            }
        })
    }

    pub(super) fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        let get = |key: &str| props.get(key).cloned().unwrap_or(Data::Nil);
        let hidden = get("hidden");
        if hidden != self.hidden {
            self.view
                .update(cx, |view, cx| view.set_shown(shown(&hidden), cx));
            self.hidden = hidden;
        }
        let data = get("talk");
        if data != self.data {
            self.read(&data, cx);
            self.data = data;
        }
    }

    fn read(&mut self, data: &Data, cx: &mut Context<Self>) {
        let Some(text) = text(data) else {
            return;
        };
        let read = cx.background_spawn(async move { Talk::read(&text) });
        self.reading = Some(cx.spawn(async move |host, cx| {
            let talk = read.await;
            let _ = host.update(cx, |host, cx| {
                match talk {
                    Ok(talk) => {
                        host.problem = None;
                        host.view
                            .update(cx, |view, cx| view.set_talk(Arc::new(talk), cx));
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
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use super::{Data, Group, Shown, names, shown};

    #[test]
    fn what_is_hidden_comes_back_the_same() {
        let mut one = Shown::default();
        assert_eq!(names(one), Data::List(Vec::new()));
        one.toggle(Group::Own);
        one.between = true;
        assert_eq!(shown(&names(one)), one);
        assert_eq!(shown(&Data::Nil), Shown::default());
    }
}
