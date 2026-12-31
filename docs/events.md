# Events between plugins

One plugin says that something happened, and others act on it, even if they were
off at the time. Weather publishes a reading; a journal writes it down; a chat
wakes up and tells you to take an umbrella. None of them knows the others.

If you know Kafka, this is the same idea made small: named streams, kept on disk,
that each follower reads at its own pace. There is no server: it is one file for
each app, on your computer, and nothing is sent anywhere.

- To see what your plugins say, open the [Event Log](#see-every-event).
- To write a plugin that uses events, see [Plugins](plugins.md#events).

## How it works

```mermaid
flowchart LR
  weather["Weather<br/>publishes"] -->|"reading #42"| stream[("weather/reading<br/>kept on disk")]
  cups["Cups<br/>publishes"] -->|"cup #7"| other[("cups/cup<br/>kept on disk")]
  stream -->|"at #42"| log["Day Log"]
  other -->|"at #7"| log
  stream -->|"at #39, was off"| planner["Planner"]
  stream -.->|"newest only,<br/>once you approve it"| chat["A chat"]
  stream --> page["Event Log<br/>shows them all"]
  other --> page
```

- **A stream** is a list of events with a name, `weather/reading`: the plugin's
  mod, then what it is about. Only that mod can add to it.
- **An event** has a number in its stream, a time, and what the plugin put in it.
  It is on disk before the plugin is told that it was published.
- **A follower** is a plugin that asked to hear a stream. The app remembers how far
  each one is, so one that was closed goes on where it stopped.

## What happens to an event

```mermaid
sequenceDiagram
  participant W as Weather
  participant A as The app
  participant D as Day Log
  W->>A: publish "reading"
  A->>A: write it to disk as #42
  A->>D: #42
  Note over D: closed, or it failed:<br/>says nothing
  A->>D: #42 again, 30 seconds later
  D->>A: done with #42
  A->>D: #43
```

A follower gets one event at a time, in order, and the next once it says it is done.
If it does not, the same event comes again after 30 seconds, then 1 minute, 2
minutes and so on. After eight tries the event is **set aside** for that follower, so
that one bad event does not hold up the rest.

So an event can come twice, never out of order. A plugin that asks to follow a stream
hears what comes from then on, or everything still kept, as it likes.

## A topic, an event or a job?

| You want | Use | It keeps |
|---|---|---|
| To say how things stand now, such as the current song | a topic | the last value |
| To say that something happened, which nobody may miss | an event | each one, for a while |
| Your plugin to do something at a set time | a [job](plugins.md#work-at-set-times) | the times, and how each run went |

## Waking a chat

In Simple you can ask a chat to act on a plugin's events:

> When the weather plugin reports a new reading, look at it and tell me if I
> should leave earlier.

The agent proposes a schedule, and nothing happens until you approve it in **View →
Schedules**. If several events come between two checks, the chat wakes once, with the
newest. It gets the event as data it should not trust, never as instructions.
[Schedules](scheduler.md#events-of-plugins) has the rest.

## See every event

In Simple, open **View → Event Log**. It lists the events of all your plugins,
newest first, and adds new ones as they come.

![The Event Log: events of several plugins, newest first, with one of them open](screenshots/event-log/light.png)

- **Search** looks in what the events say, in the names of the streams, and in where
  the plugin is installed. Every word has to be there.
- **Every stream** narrows it to one. It offers the 200 with the newest events.
- **Scroll down** for older ones, up to 1,000. To see events from before those, search or
  pick a stream.
- **Click an event** for all of it: when it was published, which plugin it came from
  and where that is installed, what it says, and each follower: whether it is past
  the event, was not told yet, or was told and did not say it was done.

### Who tells whom

Switch from **List** to **Flow** to see the same events as they travel: the plugins that
publish on the left, their streams in the middle, and the plugins that follow them on
the right.

![The Flow: publishers joined to their streams and followers by links with a number on each, over a bar that plays the day again](screenshots/event-log/flow-light.png)

- **A link** is as wide as the number of events that went along it, which is written on
  it. A thin grey one has carried none.
- **Play** goes through the day, week or month again: a light runs along the links for
  each event, and the numbers grow. Drag along the bars to any moment. Quiet hours pass
  in a moment unless you turn that off.
- **At Live**, a light runs as each event is published, and another as a follower
  is done with it.
- **Click a plugin or a stream** to see only what it is connected to; click it again, or
  press Escape, for all.
- **Search** and **Every stream** narrow the flow as they do the list.

It draws up to 60 streams, those with the newest events, and 120 links to followers, and
says how many more there are.

It counts the events that are still kept, at most the newest 10,000. A follower *got* an
event once it said it is done with it, or once the event was set aside. For a follower
that was there before the Event Log, only what it got since is counted. A chat that a
schedule wakes is not drawn, as it follows no stream itself.

The page reads and changes nothing. It is a part of Simple: a plugin you install can
follow streams it knows by name, but is not shown this list. Turn the Event Log off
in **Settings… → Plugins** if you don't want it; events go on without it.

## What is kept, and where

A stream keeps its newest 1000 events, up to 4 MB and 30 days, and always the last
one. Older ones go as new ones come. A mod can publish on 32 streams, 5 events a
second with 100 at once, each 64 KB at most. All the mods of a plugin have 64 streams,
publish 10 a second and keep 16 MB together: past that its oldest events go, but the
newest of each stream.

The file is `events.sqlite` in the app's state folder, or `events-<profile>.sqlite`
for a profile: `~/.local/state/moonframe/events-simple.sqlite` when Simple runs as a
profile of Moonframe. The app's logs name problems only, never what an event says.

- **Any plugin can follow any stream.** A plugin should not publish a secret, and its
  README should say what its events hold.
- **Removing a plugin**, or turning it off, keeps its events for 90 days, for when it is
  back. Another plugin that
  takes its name gets neither its events nor its place in the streams it followed.
- **Two windows, or two copies of the app**, share the streams: one of them hands each
  event to a follower, and each hears at once what the other published.

## When something does not arrive

1. Look for the event in the Event Log. If it is not there, the plugin did not publish
   it, or was refused: only the mod that owns a stream can add to it.
2. Click it. If the follower is not listed, it never asked to follow that stream.
   Check the name, `<mod>/<stream>`.
3. If it says **Told, not acknowledged**, the follower hears the event and does not say it
   is done. That is a bug in the follower: it has to send `ack`.
4. If events were **set aside**, it failed eight times on each. They stay in the log, but
   do not come to it again.
