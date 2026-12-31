# Replay: your day in Simple, played again

Status (2026-12-30): the prototype records Simple and films it, behind the
`replay` Cargo feature of a macOS build, which no release has. The header bar has
its button and the red pill with the time (picked from
`design/simple-replay/header.luau`). The player's look is picked too, and not
built: `design/simple-replay/mockups.luau`.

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

## A clip and a day

| | Clip | Day |
| --- | --- | --- |
| For | Showing somebody how you do something | Yourself |
| Chat text | In the recording, as it showed | Left out, and found in the history again |
| Answers, pointer | Every update, every move | Once a second, 20 places a second |
| Film | As fast as it was, 60 pictures a second, with animations | 10 times faster, pauses cut |
| Afterwards | The recording is deleted once its film is made | Kept |

A clip's film is as smooth however long it takes to make: animations go by the
film's own clock, one sixtieth of a second a picture. It ends at the click that
opened the button's panel, so that stopping is not in it; a pause is cut the same
way.

A day's film cuts what is between two things that happened: a click, a key, a
mod's change, an answer. A provider's data alone is none of those. Memory, usage
and the clock change every few seconds with nobody there, so counting them would
leave no pause to cut. They still change in the film: what they came to by then
shows when it goes on.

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
- **Recording**: a red pill with the time in the header bar. A click on it offers
  Pause and Stop, and later Forget the last hour. The shell draws it from what
  the host says (`app.recording`), not the plugin, so nothing can record without
  it showing. Only the shell may ask (`app:record`).

The prototype is not a plugin yet: a build that can record has the button.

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
- A deleted chat is gone from the replay too. A message is found by a mark of
  all of it that showed; one that is nowhere shows "This message is no longer in
  your chats."
- What an agent thought, the commands it ran, their output and its questions are
  in no history, so a day shows only that there were some: "Ran a command".
- .mp4 on macOS only at first.
- A day still holds what the user typed in text fields, chats' titles and what
  mods keep in their own state (such as what a search of the chats found). A
  deleted chat must take those with it too.
- A clip's recording holds the chat text, so it goes with its film, made or
  not. Quitting while a clip is recorded drops the clip; quitting while its film
  is made still gives the film. What a crash leaves is deleted at the next start.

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

## What the prototype measured

One scripted session of 42.6 s in Simple (three prompts, streamed answers, a
window the agent wrote, scrolling), on a busy Mac, 2026-12-30:

- **Size:** 15 KB packed, about 1.2 MB an hour. A real day may differ.
- **Cost while recording:** 383 values took the main thread 4.9 ms in all.
- **Offscreen in a release build:** works. The film took 63 s at 1x and 10 s at
  4x, at 2360x1576. Most of it was not drawing. Once the system's encoder hung
  and the film never ended; the same film worked when made again.
- **Fidelity:** 20 pictures compared, 0.39% of pixels apart on average, all of
  the messages' text found. Simple does not save chats with a scripted agent,
  so their text was put in the test's history by hand: not yet tried with a
  real agent's.
- **Apart:** the scroll bar stays shown, the app's own notices (a failed
  provider) are missing, a map's route came slightly early, and a chat was a few
  pixels off in the middle of a scroll.

Clips, the same day, recorded and stopped with the header bar's own buttons:

- **Cost while recording:** 427 values took the main thread 2.56 ms in all over
  16.3 s. Across the runs the longest one took from 0.01 to 1.96 ms.
- **Film:** 31.6 s at 60 pictures a second took 36 s to make, at 2360x1576, in
  17 MB. It is made in a process of its own, which takes about 410 MB while it
  runs; the app stays at 224 MB.
- **Cut:** 16.3 s with a pause and a stop came out as 13.3 s, without the
  controls.
- **Maps:** the tiles come from the disk and the routes from the recording, so
  the film shows the real ones without asking for anything.
- `replay check` draws a map coarser than the window did: it draws at one pixel
  a point, for which the window kept no tiles. A film draws at two.
