# Event Log

Every [event](../../../docs/events.md) your plugins send each other: what it says, where
it came from and who heard it.

[Simple](../../../apps/simple) ships with this plugin on. Open it with **View → Event
Log**. Search looks in what events say, their stream and where their plugin is
installed. Click an event for all of it.

**Flow** shows who tells whom, and how often: publishers, their streams and their
followers joined by links that grow as you play the day, week or month again. It needs a
build with the `agent-map` feature, as Simple has; without it there is only the list.

It reads only, and only while it is on screen. It is a part of Simple: linked or
installed as a plugin of yours, it is refused the events of other plugins.
