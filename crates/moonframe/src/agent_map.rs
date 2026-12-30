//! `ui.agent_map`: moonframe-agent-map's view, kept by mod and `id` like any
//! hosted view. The mod gives the board as JSON text and what it chose (the
//! grouping, the days, a pick) as props, and hears as messages what to show
//! beside the map. The playhead and the camera stay in the view, so moving
//! them runs no Luau but for the lists beside it, a few times a second.
//!
//! Props and messages: `AgentMapProps` and `AgentMapNow` in
//! `types/moonframe.d.luau`. `stale` is for a provider that says when it has
//! more: the view sends `{ look = stale }` once for each new one, and only
//! while it is drawn, so a map no one sees asks for nothing.
//!
//! With `show = "list"` it is what the agents said to each other instead
//! ([`talk`]).

mod talk;

// keep-sorted start
#[cfg(all(test, unix, feature = "capture"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod bench;
mod film;
#[cfg(test)]
mod tests;
// keep-sorted end

use {
    crate::hosted::{HostView, Messenger, Registry, ViewInit},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_agent_map::{
        Board, Group,
        find::Find,
        summary::Row,
        view::{AgentMapView, MapEvent, Now},
    },
    moonframe_core::Data,
    std::sync::Arc,
    talk::TalkHost,
};

/// Registers the view as `agent_map`, which `ui.agent_map` names.
pub(crate) fn register(registry: &mut Registry) {
    registry.insert("agent_map", AgentMapHost::new);
}

pub(crate) struct AgentMapHost {
    view: Entity<AgentMapView>,
    messenger: Messenger,
    /// The board as the mod last gave it, so it is read once.
    data: Data,
    /// Reading the last one, off the UI thread.
    reading: Option<Task<()>>,
    problem: Option<String>,
    /// The last `camera` asked, by its `seq`, and the last `stale` told.
    camera: Option<Data>,
    stale: Option<Data>,
    selected: Data,
    /// The search as the mod last gave it.
    find: Data,
    playing: Option<bool>,
    /// What shows instead of the map, once `show` asked for it.
    talk: Option<Entity<TalkHost>>,
    listed: bool,
    /// The film being made or the last one made.
    film: Option<film::Making>,
    _events: Subscription,
}

impl AgentMapHost {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.new(AgentMapView::new);
        let messenger = init.messenger();
        let events = cx.subscribe(&view, |host: &mut Self, _, event: &MapEvent, _| {
            // What the view did by itself, the props will say too.
            match event {
                MapEvent::Selected(id) => {
                    host.selected = id.clone().map_or(Data::Nil, Data::String);
                },
                MapEvent::Playing(on) => host.playing = Some(*on),
                MapEvent::Now(_) => {},
            }
            host.messenger.send(message(event));
        });
        let mut host = Self {
            view,
            messenger,
            data: Data::Nil,
            reading: None,
            problem: None,
            camera: None,
            stale: None,
            selected: Data::Nil,
            find: Data::Nil,
            playing: None,
            talk: None,
            listed: false,
            film: None,
            _events: events,
        };
        host.set_props(init.props(), cx);
        host
    }

    /// Starts the film asked for by a new `seq`; one no longer asked for stops.
    fn shoot(&mut self, film: &Data, cx: &mut Context<Self>) {
        let Some(asked) = film::Asked::read(film) else {
            self.film = None;
            return;
        };
        if self.film.as_ref().is_some_and(|film| film.seq == asked.seq) {
            return;
        }
        if !asked.may(self.messenger.owner()) {
            let problem = "`to` is a file the user just picked to save to (`app:pick`)";
            let problem = film::told(&asked.seq, "error", problem.into());
            return self.messenger.send(problem);
        }
        let film = self.view.read(cx).film(asked.names, cx);
        self.film = Some(film::make(asked, film, self.messenger.clone(), cx));
    }

    fn read(&mut self, data: &Data, cx: &mut Context<Self>) {
        let Some(text) = text(data) else {
            return;
        };
        let read = cx.background_spawn(async move { Board::read(&text) });
        self.reading = Some(cx.spawn(async move |host, cx| {
            let board = read.await;
            let _ = host.update(cx, |host, cx| {
                match board {
                    Ok(board) => {
                        host.problem = None;
                        host.view
                            .update(cx, |view, cx| view.set_board(Arc::new(board), cx));
                    },
                    Err(problem) => host.problem = Some(problem),
                }
                cx.notify();
            });
        }));
    }
}

impl HostView for AgentMapHost {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        let get = |key: &str| props.get(key).cloned().unwrap_or(Data::Nil);
        let stale = get("stale");
        if stale != Data::Nil && self.stale.as_ref() != Some(&stale) {
            self.messenger
                .send(Data::map([("look".to_owned(), stale.clone())]));
            self.stale = Some(stale);
        }
        self.listed = matches!(get("show").as_str(), Some("list" | "flow"));
        if self.listed {
            let messenger = &self.messenger;
            let talk = self
                .talk
                .get_or_insert_with(|| TalkHost::new(messenger.clone(), cx));
            return talk.update(cx, |talk, cx| talk.set_props(props, cx));
        }
        let data = get("data");
        if data != self.data {
            self.read(&data, cx);
            self.data = data;
        }
        let selected = get("selected");
        let picked = (selected != self.selected).then(|| selected.as_str().map(str::to_owned));
        self.selected = selected;
        let find = get("find");
        let searched = (find != self.find).then(|| search(&find));
        self.find = find;
        let playing = matches!(get("playing"), Data::Bool(true));
        let played = self.playing.replace(playing) != Some(playing);
        let camera = get("camera");
        let seq = camera.get("seq").cloned();
        let camera = (seq.is_some() && seq != self.camera).then_some(camera);
        if camera.is_some() {
            self.camera = seq;
        }
        self.view.update(cx, |view, cx| {
            let group = get("group");
            view.set_group(
                group.as_str().and_then(Group::named).unwrap_or_default(),
                cx,
            );
            view.set_days(number(&get("days")).map_or(2, |days| days as i64), cx);
            view.set_only(get("only").as_str().map(str::to_owned), cx);
            if let Some(find) = searched {
                view.set_find(find, cx);
            }
            if let Some(picked) = picked {
                view.set_selected(picked, cx);
            }
            view.set_speed(number(&get("speed")).unwrap_or(1.0));
            if played {
                view.play(playing, cx);
            }
            if let Some(camera) = camera {
                let asked = |key: &str| matches!(camera.get(key), Some(Data::Bool(true)));
                if asked("live") {
                    view.live(cx);
                }
                if asked("fit") {
                    view.fit(cx);
                }
                if let Some(by) = camera.get("zoom_by").and_then(number) {
                    view.zoom_by(by as f32, cx);
                }
            }
        });
        // Of what it shows now.
        self.shoot(&get("film"), cx);
    }
}

impl Render for AgentMapHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let talk = self.talk.as_ref().filter(|_| self.listed);
        let (view, problem) = match talk {
            Some(talk) => {
                let talk = talk.read(cx);
                (talk.shown(), talk.problem.clone())
            },
            None => (Some(AnyView::from(self.view.clone())), self.problem.clone()),
        };
        let theme = cx.theme();
        let problem = problem.map(|problem| {
            div()
                .absolute()
                .top_2()
                .left_2()
                .text_sm()
                .text_color(theme.danger)
                .child(problem)
        });
        div()
            .relative()
            .size_full()
            .children(view)
            .children(problem)
    }
}

/// Text as a mod gives it: whole, or its parts in a list.
fn text(data: &Data) -> Option<String> {
    match data {
        Data::String(text) => Some(text.clone()),
        Data::List(parts) => Some(parts.iter().filter_map(Data::as_str).collect()),
        _ => None,
    }
}

/// The `find` a mod gives: `{ words, said? }`.
fn search(data: &Data) -> Option<Find> {
    let said = match data.get("said") {
        Some(Data::List(ids)) => ids.as_slice(),
        _ => &[],
    };
    let said = said.iter().filter_map(Data::as_str).map(str::to_owned);
    Find::new(data.get("words")?.as_str()?, said)
}

fn number(data: &Data) -> Option<f64> {
    match data {
        Data::Integer(number) => Some(*number as f64),
        Data::Number(number) => Some(*number),
        _ => None,
    }
}

fn message(event: &MapEvent) -> Data {
    let one = |key: &str, value: Data| Data::map([(key.to_owned(), value)]);
    match event {
        MapEvent::Now(at) => one("now", now(at)),
        MapEvent::Selected(id) => {
            let id = id.clone().map_or(Data::Bool(false), Data::String);
            one("selected", id)
        },
        MapEvent::Playing(on) => one("playing", Data::Bool(*on)),
    }
}

fn map<const N: usize>(entries: [(&str, Data); N]) -> Data {
    Data::map(entries.map(|(key, value)| (key.to_owned(), value)))
}

fn count(number: usize) -> Data {
    Data::Integer(i64::try_from(number).unwrap_or(i64::MAX))
}

fn row(now: &Now, row: &Row, times: Option<usize>) -> Data {
    let agent = &now.board.agents[row.agent];
    let text = |text: &str| Data::String(text.to_owned());
    let color = now.colors.get(&agent.project);
    map([
        ("id", text(&agent.id)),
        ("title", text(&agent.title)),
        ("project", text(&agent.project)),
        ("app", text(&agent.app)),
        ("host", text(&agent.host)),
        ("color", color.map_or(Data::Nil, |color| text(color))),
        ("working", Data::Bool(row.stand.working)),
        ("since", Data::Integer(row.stand.since)),
        ("count", times.map_or(Data::Nil, count)),
    ])
}

fn now(now: &Now) -> Data {
    let rows = |rows: &[Row]| Data::List(rows.iter().map(|one| row(now, one, None)).collect());
    let summary = &now.summary;
    let groups = summary.groups.iter().map(|group| {
        // Only a project has a color of its own.
        let color = now.colors.get(&group.key).cloned();
        map([
            ("key", Data::String(group.key.clone())),
            ("color", color.map_or(Data::Nil, Data::String)),
            ("seconds", Data::Integer(group.seconds)),
            ("working", count(group.working)),
        ])
    });
    let detail = now.detail.as_ref().map_or(Data::Nil, |detail| {
        let with = detail.with.iter();
        let with = with.map(|(other, times)| row(now, other, Some(*times)));
        map([
            ("row", row(now, &detail.row, None)),
            ("seconds", Data::Integer(detail.seconds)),
            (
                "started",
                Data::String(moonframe_agent_map::time::clock(
                    now.board.from + detail.started * 1000,
                )),
            ),
            ("messages", count(detail.messages)),
            (
                "parent",
                detail
                    .parent
                    .as_ref()
                    .map_or(Data::Nil, |parent| row(now, parent, None)),
            ),
            ("children", rows(&detail.children)),
            ("children_count", count(detail.children_count)),
            ("with", Data::List(with.collect())),
        ])
    });
    let found = now.found.as_ref().map_or(Data::Nil, |found| {
        let id = |agent: &usize| Data::String(now.board.agents[*agent].id.clone());
        let unlisted = found.unlisted.iter().map(id);
        map([
            ("titled", rows(&found.titled)),
            ("titled_count", count(found.titled_count)),
            ("said", rows(&found.said)),
            ("said_count", count(found.said_count)),
            ("unlisted", Data::List(unlisted.collect())),
        ])
    });
    map([
        (
            "clock",
            Data::String(moonframe_agent_map::time::clock(now.at)),
        ),
        ("live", Data::Bool(now.live)),
        ("working_count", count(summary.working_count)),
        ("working", rows(&summary.working)),
        ("recent", rows(&summary.recent)),
        ("groups", Data::List(groups.collect())),
        ("seconds", Data::Integer(summary.seconds)),
        ("detail", detail),
        ("found", found),
    ])
}
