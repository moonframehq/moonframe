# Replay: your day in Simple, played again

Status (2026-12-30): the prototype (step 1) records Simple, behind the `replay`
Cargo feature of a macOS build; drawing it again is being tried out. The
player's look is picked: `design/simple-replay/mockups.luau`.

A day of work played again as it looked: the window, your pointer and clicks,
and replies streaming at their own pace, at any speed, saved as an .mp4.

## Decisions

| Question | Decision |
| --- | --- |
| Video of the screen? | No. What the views are drawn from is kept, and drawn again. |
| Run the clicks again? | No. What each one changed is kept: a click may depend on Git or a search. |
| Chat text | Not copied. The replay names the chat and message, and streams the saved text again. |
| Network | None. The player has no providers and no agents, so nothing in it can act. |
| When it records | Only after you press Start. The plugin being on records nothing by itself. |
| While it records | The header bar says so, for as long as it does. |
| Look | The window as large as it goes, over one bar; a button opens a list of moments. |

Proposed, not agreed yet: the video blurs chat text and names unless told not
to; the format lives in Moonkit, so that Sheprd can use it.

## What is recorded

| Track | Holds |
| --- | --- |
| Chats | Chat and message; when it was sent, began and ended; tokens; characters shown, once a second |
| You | Clicks (time, place, control), typing, scrolling; the pointer 10 times a second while it moves |
| State | What changed in each mod's state |
| Providers | What changed in the data on screen, without chat text |
| Window | Size, theme, and which version of the app's Luau was running |

A full copy now and then lets the player go to any moment without playing all
before it. It holds no chat text either.

Characters shown, not only tokens a second: an average loses the pauses while
an agent thinks or runs a tool. Tokens a second follow from it.

## Starting and stopping

- **Plugin off**: no recorder, no writer thread, no files. Turning it off while
  it records stops the recording first.
- **Plugin on, not started** (as installed): a Start button, and nothing kept.
- **Recording**: a red dot and the time in the header bar. A click on it offers
  Pause, Stop and Forget the last hour. The shell draws it from what the host
  says, not the plugin, so nothing can record without it showing.

Proposed, so that recordings nobody watches do not pile up:

- A recording ends when Simple quits. "Record every day" is a setting, off.
- One never opened is deleted after 7 days, after a word about it the day
  before. One opened or marked as kept stays.
- All together stay under a size you set. At that size recording stops and says
  so; it never deletes a kept one to make room.

## What is there already

- `moonframe-activity` (Tailor) logs the names of actions with their times. It
  promises to keep no content, so the replay has a store of its own.
- `moonframe-chat`'s history keeps messages in order, with no time for each,
  and no tool calls or permissions.
- `moonframe history` keeps versions of the app's folder.
- `presence` draws an agent's pointer and the ring of its click.
- `moonkit-agent-talk`'s `Replay` turns playing time into real time and folds
  quiet hours.
- `movie.rs` writes H.264 on macOS, without sound; `agent_map/film.rs` makes a
  film with it off the main thread.
- Drawing a window offscreen needs the `capture` feature, which is for
  development only.

## The parts

- **Host** (Moonframe): the recorder, the store and the player's window. A
  plugin sees neither the pointer nor other mods' state.
- **Shell** (Simple): the mark in the header bar while the host records.
- **Plugin** (Simple): Start and Stop, the days kept, and the player's controls.

## Limits

- Days before it was turned on cannot be replayed.
- Web pages, terminals and video are drawn outside these views: a placeholder
  at first.
- A deleted chat is gone from the replay too: "chat deleted".
- .mp4 on macOS only at first.

- The prototype's log still holds the user's own prompts, from text fields, chat
  titles and mods' state. A deleted chat must take those with it too.

## Privacy

Local only, and only while the header bar says so. Pause, forget the last hour,
forget a day, and old days deleted on their own. Fields marked secret are never kept. Other mods cannot read it.

## Speed

Recording never waits: a bounded channel to a writer thread, as Tailor's log.
Frame times before and after go in the pull request. While nothing plays, the
player draws nothing.

## Steps

1. **Prototype**: record 10 minutes, replay them with streamed replies, save an
   .mp4. It answers the open questions below before anything else is built.
2. **Recorder**: the tracks above, times for messages, the store, retention,
   Start and Stop, and the mark in the header bar.
3. **Player**: the window, the bar, speeds, quiet hours, moments.
4. **Video**: length, shape, clock, pointer, blur.

## Open questions

- How big is an hour? Provider data (usage, Git) is the unknown.
- Can a shipped build draw offscreen, and how long does a one-minute film take?
- Does a view drawn again from its recorded inputs match the first, in fields,
  scrolling and hover, which the host keeps and not the mod?
