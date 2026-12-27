# What agents say to each other, with a replay

Status (2026-12-26): step 1 is a pull request,
[moonkit#4](https://github.com/moonframehq/moonkit/pull/4). Step 2, the List, is
built here and pins that commit. The look is agreed on mockups:
`design/simple-agent-talk/mockups.luau` (`film.sh` draws the replay as a film),
and `real-day.luau` for the Map and the Lanes at the size of a real day.

Your chats, the sub-agents they started and every message between them, as a
**Map**, as **Lanes** and as a **List**, all moved by one replay bar over the
last 24 hours. It is a plugin in Simple's activity bar, and the same code shows
in Sheprd.

## Decisions

| Question | Decision |
| --- | --- |
| Where in Simple | A plugin, Agents, with an icon in the activity bar. Off until turned on. |
| Shared how | Rules in a Moonkit crate, drawing in a Moonframe crate. Not Luau components: Sheprd opens its classic window by default, which has no Luau. |
| Which view | All three, one switch. Opens on Map. |
| One agent view | Yes. The plugin replaces View > Agents (`mods/agents`): the Map over 7 days is what its bubbles showed. |
| What shows | Every interaction, all on at first. Filters hide a group. |

## The parts

| Part | Where | Holds | Used by |
| --- | --- | --- | --- |
| `moonkit-agent-talk` | moonkit, new | Agents, every kind of interaction, reading them out of a log line, the replay's clock. No files, threads or UI | both |
| `moonframe-agent-map` | here, grows | Layout of Map, Lanes and List; with `view`, the GPUI views and the replay bar | both |
| `moonframe-runs` | here, grows | Finds, reads and watches the logs for Moonframe | Simple |
| `ui.agent_map` | here, grows | `show = "map" \| "lanes" \| "list"`; the Map over days draws today's bubbles | any Moonframe app |
| `examples/plugins/agent-talk` | here, new | The plugin: asks for the words, keeps the filters | Simple |
| `sheprd-traces` | Sheprd, grows | Gives the messages from the logs it reads already | Sheprd |

Why this split:

- Moonkit holds "state and rules, no UI", and its rule is that two apps use a
  crate and drop their own copies. Moonframe (`moonframe-runs/src/logs`) and
  Sheprd (`sheprd-traces/src/parse`) each read Claude's, Codex's and Pi's logs.
  The new reading of messages is written once, there. The rest of both readers
  stays as it is.
- `moonframe-agent-map` already has the board, a timeline, playing without Luau
  and a build without `view`. Sheprd takes `moonframe-diagram` the same way
  today: a git `rev`, its `view` feature on the desktop, its layout alone in
  `sheprd-fleet-ffi` for the phones.
- The List is Rust too, or Sheprd would write its own.

## `moonkit-agent-talk`

As built (its documentation says the rest):

- `Reader::new(App)`, one for each log, and `line(&[u8]) -> Vec<Event>`. It only
  reads; an app can use many threads, and change an event before it pushes it.
- `Event`: an `Agent`, a `Message`, or `Found`, who an address is. Sheprd pushes
  its own for what no log says: the chat in a pane, a permission.
- `Talk::push` keeps what was heard, in any order. `Talk::transcript()` sorts it
  and works out who is who: a started chat by its folder, two sessions that write
  to each other by the words both logs hold.
- `Transcript::moment(at)`: how many messages were said, and who waits on whom.
- `Replay`: playing time to real time and back, with quiet hours folded.
- Words are cut to 280 characters, which `cut` says. They may be `Sealed`.
- `UnixMillis` moved to a crate of its own, `moonkit-time`, which
  `moonkit-schedule` exports as before.

### Every kind of interaction

| Group | Kind | From, to | Found in |
| --- | --- | --- | --- |
| Talk | Prompt | you, chat | a user turn that no tag marks as the app's |
| Talk | Reply | chat, you | the last words of a turn |
| Talk | Task | agent, sub-agent | Claude `Agent`; Codex `spawn_agent`, `followup_task` |
| Talk | Answer | sub-agent, agent | Claude's `Agent` result or a later notification; Codex `agent_message` |
| Talk | Question | agent, you | `AskUserQuestion`; Codex `request_user_input_async` |
| Talk | Message | agent, agent | `SendMessage`; Codex `send_message` |
| Control | Permission | agent, you | asked, allowed or denied |
| Control | Plan | agent, you | a plan waiting for a yes |
| Control | Stop | you or agent, agent | an interrupted turn, `TaskStop`, Codex `turn_aborted` |
| Control | Failure | sub-agent, agent | ended with an error |
| Chats | Start | chat, chat | `sheprd chat new`, `worktree create --agent` |
| Chats | Report | chat, chat | the prompt Sheprd wakes a chat with |
| Chats | Typed | chat, chat | `herdr pane run`, `herdr agent` |
| Chats | Goes on | chat, chat | a chat carried on from another (`after`) |
| Shared | Board, memory, lock | agent, the thing | `board_change`, `sheprd memory add`, `sheprd lock claim` |

- Colour is by group and an icon by kind: fifteen colours could not be told
  apart. The filters in the toolbar are the legend.
- In the Map a shared thing is a small square between those who touch it, so two
  agents on one board are seen to meet there.
- An agent woken by its own background command or monitor is not talking to
  anyone. It is a tick on its lane, with no line.
- When the log does not say which kind it is, it is a Message. Never guessed
  from the words.

### What the logs hold

Read with step 1's example over a week of real logs:

- **Most is you and one chat.** Prompts and replies are most of it, then wake-ups
  and uses of shared things. The Map must not let them drown what is said between
  agents: draw lines to you thin, and give "only between agents" a filter of its
  own.
- **Few sub-agents, but chats do write to each other**, mostly one that leads
  several others. Chats run as programs by another, to try something out, come in
  tens: they need folding into one ("ran 12 sessions").
- **Codex hides tasks and messages, not final answers.** Who, to whom, when and
  which kind are readable for all of them.
- **Notifications are mostly not agents.** Nearly all to Claude are
  for background commands and monitors. They must be told apart by what
  they are for, or the Map fills with noise.
- Permissions leave little in the logs: a no, and no trace of a yes. In Sheprd
  and Simple the app knows them and can `push` them. Elsewhere only a no shows.
- Sheprd's reports arrive as prompts, among words its own notes add. The sure
  source is Sheprd itself; from the log it is a best effort.
- A sub-agent's name is its `description` ("Find the search index"), not
  "Explorer". Map labels need two lines or a cut.
- Pi was not looked at.

### What a real day looks like

Seen by putting one in the mockup (`real-day.py`): hundreds of messages in a few
dozen chats.

- **No chat had a title in its log.** They are called by what the user typed
  first, as on today's map; a worktree's folder name says nothing.
- **It is a star around you**, and what agents have in common is the memory.
  Lines to you are thin and fade in three hours; the coloured ones are between
  agents, and to a shared thing.
- **Only chats heard of lately have a name on the Map.** Even so names collide:
  step 4 has to place them, not only put them under their disc.
- **Lanes: a bar from a prompt to its reply**, a tick for a wake-up, and arrows
  only between agents and to shared things, which have the last lanes.
- Words are Markdown, and Sheprd's have marks of their own (`:big[…]`): both are
  taken out.

## Speed

- No file is read on the main thread: `moonframe-runs` has threads for it, and
  after the first read only what was added is read.
- Playing runs in Rust, with no Luau per frame. It draws only while playing, or
  while a live message is on its way; otherwise nothing.
- Lanes and List draw what shows, not the whole day.
- Goal: 8.33 ms a frame with 200 agents and 5,000 messages. A benchmark beside
  `agent_map/bench.rs` measures it, with before and after in each PR.
- Reading a week of logs, over a gigabyte, takes 1.5 s on one thread, and working
  out who said what a few milliseconds. After that only new lines are read.

## Privacy

- Off by default. Turning it on says: "Reads what your coding agents said on
  this computer". Only this plugin is answered (`readers` in `providers/runs`), as
  Commonplace's notes are.
- Nothing is copied, sent or published to other mods. Text stays out of the
  mod's saved state.

## Steps

Each is a pull request that can be used alone.

1. **moonkit** (built): `moonkit-agent-talk` with every kind above for Claude and Codex,
   tests on made-up logs, and an example that prints the last 24 hours with a
   count for each kind: the check on real data.
2. **Moonframe, List** (built): `moonframe-runs` gives the messages, `moonframe-agent-map`
   draws the List with its sequence, the filters and the replay bar, and the
   plugin shows it.
3. **Moonframe, Lanes**.
4. **Moonframe, Map**: live and replay, shared things, and 7 days as bubbles.
   `mods/agents` and View > Agents go away in the same pull request.
5. **Sheprd, desktop**: `sheprd-traces` uses the Moonkit reader; the view opens
   as a page of its own. Sheprd pushes what it knows for sure: chats started,
   reports, permissions.
6. **Sheprd, phones**: later. The layout without `view` goes through
   `sheprd-fleet-ffi`, drawn natively, starting with the List.

Pi joins once its logs are looked at. Steps 2 to 4 pin a Moonkit commit, step 5
pins a Moonframe one, so nothing waits for a release.

## Risks

- The logs are private formats that change. A line that is not understood is
  skipped and counted, never an error, and the count shows in the example.
- Sheprd must stay on the `gpui` and `gpui-kit` Moonframe uses, as it already
  must for diagrams.
- Sheprd also shows agents on other computers. Its traces already sync between
  hosts; whether message text may travel with them is a decision for step 5.
