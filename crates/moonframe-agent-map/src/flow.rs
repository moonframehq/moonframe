//! Who sends events to whom, as a provider writes it: streams, the mods that
//! publish on them and those that follow them, and each event by its stream and
//! time. It is played as a [`Talk`] in which publishers speak to streams.

use {
    crate::talk::{Kind, Line, Person, Role, Talk},
    serde::Deserialize,
    std::{collections::HashMap, sync::Arc},
};

/// The end of the year 9999, in seconds since 1970.
const LATEST: i64 = 253_402_300_799;

/// What is drawn of a text at most, as each takes its part of every frame: the
/// first streams and follows it has, and the newest events.
pub const MOST_STREAMS: usize = 60;
pub const MOST_FOLLOWS: usize = 120;
const MOST_EVENTS: usize = 10_000;

#[derive(Deserialize)]
struct Written {
    /// Seconds since 1970, as all its times.
    from: i64,
    at: i64,
    streams: Vec<Stream>,
    follows: Vec<Follow>,
    /// The stream by its index, the event's number there, and when.
    events: Vec<(usize, i64, i64)>,
    /// Streams, and followers of those here, that were too many to write.
    #[serde(default)]
    left_out: [usize; 2],
}

#[derive(Deserialize)]
struct Stream {
    name: String,
    by: String,
    #[serde(default)]
    package: String,
}

#[derive(Deserialize)]
struct Follow {
    stream: usize,
    name: String,
    #[serde(default)]
    package: String,
    /// It was told of the events after `start`, up to `seen`.
    start: i64,
    seen: i64,
    /// Those it was told of and never dealt with.
    #[serde(default)]
    aside: i64,
}

/// Where a [`Node`] stands: publishers, streams, followers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    From,
    Stream,
    To,
}

/// A mod that publishes or follows, or a stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: Arc<str>,
    /// The package it comes from; empty for one of the app's or the user's own.
    pub package: Arc<str>,
    pub side: Side,
    /// Events set aside for a follower since it follows.
    pub aside: i64,
}

/// What went from a publisher to its stream, or from a stream to a follower.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Both by their index in [`Flow::nodes`].
    pub from: usize,
    pub to: usize,
    /// When each event went along it, in order, in milliseconds since 1970.
    pub times: Vec<i64>,
    /// The newest of them, by its number in the stream.
    pub newest: i64,
    /// The numbers it carries: those after the first, up to the last.
    carries: (i64, i64),
}

impl Link {
    /// How many events went along it by `at`.
    pub fn count(&self, at: i64) -> usize {
        self.times.partition_point(|time| *time <= at)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    /// The events, each from its publisher to its stream. Its people are
    /// [`Flow::nodes`].
    pub talk: Arc<Talk>,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// The nodes of each [`Side`], from top to bottom.
    pub columns: [Vec<usize>; 3],
    /// How many streams, and followers of those drawn, were too many.
    pub left_out: [usize; 2],
    /// Each event's number in its stream, by its line.
    numbers: Vec<i64>,
}

impl Flow {
    pub fn read(text: &str) -> Result<Self, String> {
        let written: Written = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Ok(Self::new(written))
    }

    fn new(written: Written) -> Self {
        let Written {
            from,
            at,
            mut streams,
            mut follows,
            mut events,
            mut left_out,
        } = written;
        let mut leave_out = |which: usize, many: usize| {
            left_out[which] = left_out[which].saturating_add(many);
        };
        leave_out(0, streams.len().saturating_sub(MOST_STREAMS));
        streams.truncate(MOST_STREAMS);
        follows.retain(|follow| follow.stream < streams.len());
        leave_out(1, follows.len().saturating_sub(MOST_FOLLOWS));
        follows.truncate(MOST_FOLLOWS);
        // A mod may give any text: no index past the streams, and no time that
        // the drawing could not count with.
        let at = at.clamp(0, LATEST);
        let from = from.clamp(0, at);
        events.retain(|(stream, _, time)| *stream < streams.len() && (from..=at).contains(time));
        events.sort_by_key(|(stream, number, time)| (*time, *stream, *number));
        events.drain(..events.len().saturating_sub(MOST_EVENTS));
        let mut flow = Self {
            left_out,
            ..Self::default()
        };
        let mut known = HashMap::new();
        let mut node = |nodes: &mut Vec<Node>, side: Side, name: &str, package: &str| {
            let key = (side, name.to_owned(), package.to_owned());
            *known.entry(key).or_insert_with(|| {
                nodes.push(Node {
                    name: name.into(),
                    package: package.into(),
                    side,
                    aside: 0,
                });
                nodes.len() - 1
            })
        };
        // The link that feeds each stream is the one at the stream's index.
        for stream in &streams {
            let from = node(&mut flow.nodes, Side::From, &stream.by, &stream.package);
            let to = node(&mut flow.nodes, Side::Stream, &stream.name, "");
            flow.links.push(Link::new(from, to, (i64::MIN, i64::MAX)));
        }
        // And those that leave it.
        let mut leave = vec![Vec::new(); streams.len()];
        for follow in &follows {
            // Not by the links, as those that leave come after the streams' own.
            let Some(leave) = leave.get_mut(follow.stream) else {
                continue;
            };
            let stream = flow.links[follow.stream].to;
            let to = node(&mut flow.nodes, Side::To, &follow.name, &follow.package);
            flow.nodes[to].aside = flow.nodes[to].aside.saturating_add(follow.aside);
            leave.push(flow.links.len());
            let carries = (follow.start, follow.seen);
            flow.links.push(Link::new(stream, to, carries));
        }
        let mut lines = Vec::with_capacity(events.len());
        for (stream, number, time) in events {
            let time = time.saturating_mul(1000);
            for link in std::iter::once(&stream).chain(&leave[stream]) {
                flow.links[*link].carry(number, time);
            }
            let Link { from, to, .. } = flow.links[stream];
            flow.numbers.push(number);
            lines.push(Line {
                id: format!("{stream}/{number}").into(),
                at: time,
                from,
                to,
                kind: Kind::Message,
                words: Arc::default(),
                sealed: false,
            });
        }
        let people = flow.nodes.iter().enumerate();
        let people = people.map(|(at, node)| Person {
            name: Arc::clone(&node.name),
            role: Role::Unknown,
            chat: at,
        });
        flow.talk = Arc::new(Talk::of(
            people.collect(),
            lines,
            from.saturating_mul(1000),
            at.saturating_mul(1000),
        ));
        flow.columns = flow.placed();
        flow
    }

    /// The busiest on top, and each beside those it hears from, so that few
    /// links cross.
    fn placed(&self) -> [Vec<usize>; 3] {
        let of = |side: Side| {
            let nodes = self.nodes.iter().enumerate();
            nodes
                .filter(move |(_, node)| node.side == side)
                .map(|(at, _)| at)
                .collect::<Vec<usize>>()
        };
        let sent = |node: usize| {
            let links = self.links.iter().filter(move |link| link.from == node);
            links.map(|link| link.times.len()).sum::<usize>()
        };
        let mut from = of(Side::From);
        from.sort_by_cached_key(|node| std::cmp::Reverse(sent(*node)));
        let beside = |node: usize, before: &[usize]| {
            let links = self.links.iter().filter(|link| link.to == node);
            let places = links.filter_map(|link| before.iter().position(|one| *one == link.from));
            let (sum, count) = places.fold((0, 0), |(sum, count), at| (sum + at, count + 1));
            // In thousandths, to sort by.
            sum * 1000 / count.max(1)
        };
        let mut streams = of(Side::Stream);
        let busy = |node: usize| {
            let link = self.links.iter().find(|link| link.to == node);
            std::cmp::Reverse(link.map_or(0, |link| link.times.len()))
        };
        streams.sort_by_cached_key(|node| (beside(*node, &from), busy(*node)));
        let mut to = of(Side::To);
        to.sort_by_cached_key(|node| beside(*node, &streams));
        [from, streams, to]
    }

    /// The links the event of `line` went along: first to its stream, then to
    /// each follower that was told of it.
    pub fn way(&self, line: usize) -> impl Iterator<Item = usize> + '_ {
        let stream = self.talk.lines.get(line).map(|line| line.to);
        let number = self.numbers.get(line).copied().unwrap_or_default();
        let links = self.links.iter().enumerate();
        links
            .filter(move |(_, link)| Some(link.to) == stream || Some(link.from) == stream)
            .filter(move |(_, link)| link.has(number))
            .map(|(at, _)| at)
    }

    /// How many events a node sent, holds or was told of by `at`.
    pub fn count(&self, node: usize, at: i64) -> usize {
        let from = self.nodes[node].side == Side::From;
        let ours = |link: &&Link| {
            if from {
                link.from == node
            } else {
                link.to == node
            }
        };
        self.links
            .iter()
            .filter(ours)
            .map(|link| link.count(at))
            .sum()
    }

    /// Which link of `before` each of its links was.
    pub fn before(&self, before: &Self) -> Vec<Option<usize>> {
        let known = before.links.iter().enumerate();
        let known: HashMap<_, _> = known.map(|(at, link)| (before.ends(link), at)).collect();
        let links = self.links.iter();
        links
            .map(|link| known.get(&self.ends(link)).copied())
            .collect()
    }

    /// What a link joins, whatever else there is.
    fn ends(&self, link: &Link) -> [(&str, &str); 2] {
        [link.from, link.to].map(|node| {
            let node = &self.nodes[node];
            (&*node.name, &*node.package)
        })
    }

    /// The links with an event that went along them since `before`: one
    /// published since, or one its follower was done with since, however old.
    /// A search that finds more brings none.
    pub fn news(&self, before: &Self) -> Vec<usize> {
        // A follower is told a little after the event is published.
        let since = before.talk.at - RECENT;
        let links = self.links.iter().zip(self.before(before)).enumerate();
        let new = links.filter(|(_, (link, was))| {
            let was = was.map(|was| &before.links[was]);
            if let Some(was) = was
                && self.nodes[link.to].side == Side::To
            {
                return link.newest > was.carries.1;
            }
            link.times.last().is_some_and(|time| *time >= since)
                && was.is_none_or(|was| link.newest > was.newest)
        });
        new.map(|(at, _)| at).collect()
    }
}

/// How long before the last look an event may be from and still be news.
const RECENT: i64 = 5000;

impl Link {
    fn new(from: usize, to: usize, carries: (i64, i64)) -> Self {
        Self {
            from,
            to,
            times: Vec::new(),
            newest: 0,
            carries,
        }
    }

    fn has(&self, number: i64) -> bool {
        number > self.carries.0 && number <= self.carries.1
    }

    fn carry(&mut self, number: i64, time: i64) {
        if self.has(number) {
            self.times.push(time);
            self.newest = self.newest.max(number);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    const SEEN: &str = r#"{"from":0,"at":100,
        "streams":[{"name":"cups/cup","by":"cups"},{"name":"sky/reading","by":"sky","package":"p/sky"}],
        "follows":[
            {"stream":1,"name":"log","package":"p/log","start":1,"seen":2,"aside":1},
            {"stream":0,"name":"log","package":"p/log","start":0,"seen":9},
            {"stream":7,"name":"lost","start":0,"seen":9}],
        "events":[[1,3,30],[1,2,20],[1,1,10],[0,1,15],[4,1,15],[0,2,900]]}"#;

    fn seen() -> Flow {
        Flow::read(SEEN).unwrap()
    }

    fn names(flow: &Flow, column: usize) -> Vec<&str> {
        let nodes = flow.columns[column].iter();
        nodes.map(|at| &*flow.nodes[*at].name).collect()
    }

    #[test]
    fn it_counts_what_went_from_whom_to_whom_by_a_moment() {
        let flow = seen();
        assert_eq!(names(&flow, 0), ["sky", "cups"]);
        assert_eq!(names(&flow, 1), ["sky/reading", "cups/cup"]);
        assert_eq!(names(&flow, 2), ["log"]);
        let count = |column: usize, at: i64| flow.count(flow.columns[column][0], at);
        assert_eq!(
            (count(0, 9_000), count(0, 20_000), count(0, 100_000)),
            (0, 2, 3)
        );
        // It came after the first, and has yet to hear the third.
        assert_eq!((count(2, 10_000), count(2, 100_000)), (0, 2));
        assert_eq!(flow.nodes[flow.columns[2][0]].aside, 1);
    }

    #[test]
    fn an_event_goes_to_its_stream_and_to_those_told_of_it() {
        let flow = seen();
        let to = |line: usize| {
            let way = flow
                .way(line)
                .map(|link| &*flow.nodes[flow.links[link].to].name);
            way.collect::<Vec<_>>()
        };
        assert_eq!(to(0), ["sky/reading"]);
        assert_eq!(to(1), ["cups/cup", "log"]);
        assert_eq!(to(2), ["sky/reading", "log"]);
        assert_eq!(to(3), ["sky/reading"]);
        assert!(to(9).is_empty());
    }

    /// Any mod may draw one, with any text.
    #[test]
    fn a_text_that_makes_no_sense_draws_what_it_can() {
        // Past the streams, but not past the links there are by then.
        let text = SEEN.replace("\"stream\":7", "\"stream\":2");
        assert_eq!(Flow::read(&text).unwrap(), seen());
        let (least, most) = (i64::MIN, i64::MAX);
        for (from, at) in [(least, most), (most, least), (least, least), (most, most)] {
            let text = format!(
                r#"{{"from":{from},"at":{at},"streams":[{{"name":"a/b","by":"a"}}],
                "follows":[{{"stream":0,"name":"x","start":{least},"seen":{most},"aside":{most}}},
                    {{"stream":0,"name":"x","start":{most},"seen":{least},"aside":{most}}},
                    {{"stream":{},"name":"y","start":0,"seen":0}}],
                "events":[[0,{least},{least}],[0,{most},{most}],[0,1,0],[1,1,0]]}}"#,
                usize::MAX
            );
            let flow = Flow::read(&text).unwrap();
            assert_eq!(names(&flow, 2), ["x"]);
            assert!(flow.news(&flow).iter().all(|link| *link < flow.links.len()));
            for node in 0..flow.nodes.len() {
                flow.count(node, at);
            }
            for line in 0..=flow.talk.lines.len() {
                assert!(flow.way(line).all(|link| link < flow.links.len()));
            }
        }
    }

    /// It is drawn on the thread every window is.
    #[test]
    fn of_too_much_only_some_is_drawn_and_it_says_so() {
        let many = 5000;
        let streams = (0..many).map(|n| json!({ "name": format!("a/{n}"), "by": format!("m{n}") }));
        let follows = (0..many)
            .map(|n| json!({ "stream": 0, "name": format!("f{n}"), "start": 0, "seen": many * 9 }));
        let text = json!({
            "from": 0, "at": 1_000_000,
            "streams": streams.collect::<Vec<_>>(),
            "follows": follows.collect::<Vec<_>>(),
            "events": (0..many * 9).map(|n| (0, n, n)).collect::<Vec<_>>(),
        });
        let flow = Flow::read(&text.to_string()).unwrap();
        assert_eq!(flow.links.len(), MOST_STREAMS + MOST_FOLLOWS);
        assert_eq!(flow.left_out, [many - MOST_STREAMS, many - MOST_FOLLOWS]);
        assert_eq!(flow.talk.lines.len(), MOST_EVENTS);
        let last = flow.talk.lines.last().unwrap();
        assert_eq!(last.at, (many as i64 * 9 - 1) * 1000);
        assert_eq!(seen().left_out, [0, 0]);
        // With those that whoever wrote it left out already.
        let text = SEEN.replacen('{', r#"{"left_out":[3,4],"#, 1);
        assert_eq!(Flow::read(&text).unwrap().left_out, [3, 4]);
    }

    #[test]
    fn only_what_was_published_since_is_news() {
        let before = seen();
        assert!(before.news(&before).is_empty());
        let later = |event: &str, seen: &str| {
            let text = SEEN.replace("\"at\":100", "\"at\":110");
            let text = text.replace("[[1,3,30]", &format!("[{event},[1,3,30]"));
            Flow::read(&text.replace("\"seen\":2", seen)).unwrap()
        };
        let named = |flow: &Flow| {
            let links = flow.news(&before).into_iter().map(|at| &flow.links[at]);
            links
                .map(|link| flow.nodes[link.to].name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(named(&later("[1,4,105]", "\"seen\":2")), ["sky/reading"]);
        assert_eq!(named(&later("[1,4,105]", "\"seen\":4")), [
            "sky/reading",
            "log"
        ]);
        // One it is done with long after.
        assert_eq!(named(&later("[1,4,40]", "\"seen\":4")), ["log"]);
        // One a wider search brings back.
        let narrow = Flow::read(&SEEN.replace("[1,2,20],", "")).unwrap();
        assert!(before.news(&narrow).is_empty());
    }
}
