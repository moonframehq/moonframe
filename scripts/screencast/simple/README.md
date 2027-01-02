# The Simple film

A narrated tour of Simple, voiced in English by ElevenLabs' Eric. The app
is the real one, filmed in a virtual Mac. The agent is a script (`peer.py`), so
each take is the same and needs no model; say so where the film is published.

| File | What it is |
| --- | --- |
| `features/simple-tour.md` | The narration for each scene and the times of its follow-up lines. |
| `features/simple-tour.json` | What happens in each scene, by the same names in the same order, and how long it lasts (`hold`). |
| `cold.py`, `features/cold.txt` | The first seconds, before the opening: three agents at work in one window, and what is said. |
| `features/closing.txt` | What is said over the closing screen. |
| `peer.py`, `windows/`, `site/` | The scripted agent, the windows it writes, the bakery's page. |
| `logos/` | The logos of the opening screen, and their terms. |
| `wall.py` | The closing screen's wall of components. |
| `pills.py`, `pills.swift` | After the wall: what else Simple has, as pills that fill the screen. Count its themes and icons again before a film. |
| `ending.py` | The last screen: that Simple is open source, and where to get it. |
| `look.py`, `type.swift` | The film's colors, and its heavy titles, which `magick` can't draw. |
| `windows.py` | Photographs the opening grid's windows that are not in the film. |
| `together.py`, `features/together.txt` | Films the six desktops that play side by side, and what is said over them. |
| `narrate.py` | Places each voice clip and its subtitle relative to the start of the recorded scene. |
| `screens.py` | Adds the opening and closing screens and zooms in on the pinned factory. |
| `breaks.py` | Adds chapter breaks and inserts the six desktops and diagrams. |
| `cards.py` | Draws the release roles, local model setup and plugin architecture. |
| `logs.py` | Writes the made-up Claude Code and Codex sessions the map of agents and Agent Talk show. |
| `said.py` | What those agents say to each other. |
| `drag.c` | Types one key at a time on a US keyboard, drags in the guest, and draws the boxes and circles of the Draw It scene. |
| `prepare.sh` | Makes a virtual Mac ready. |
| `reset.sh` | Simple as on its first launch, before each take. |
| `make.sh` | Records, voices and adds the opening and closing screens. |

## Make it

It needs the `feature-screencast` skill, `ffmpeg`, `magick`, Swift (Xcode's tools), and
`ELEVENLABS_API_KEY` in the environment. The film is written to
`target/screencasts/default/elevenlabs-eric/`, which git ignores.

1. Make a virtual Mac in Sheprd with a 3200x1800 display, and reserve it:
   `sheprd machine claim NAME`. In its System Settings, choose Appearance >
   Dark. Allow Sheprd Agent to record the screen when macOS asks.
2. Build Simple with the `chat-recording` feature, as only that build lets a
   script answer in its chats, and put it in the virtual Mac:

   ```sh
   cargo build --release --locked -p moonframe-app --features chat-recording --target-dir target/rec
   target/rec/release/moonframe --user target/film-user app link apps/simple --yes
   MOONFRAME_USER=target/film-user MOONFRAME_BINARY=target/rec/release/moonframe \
       scripts/bundle-app.sh target/film simple
   scripts/screencast/simple/prepare.sh SKILL_DIR NAME target/film/Simple.app
   ```

   `target/film-user` is an empty profile: from your own, the plugins you
   turned on would be part of the app.
3. Build the Moonframe that draws the closing screen's components:
   `cargo build --release --locked -p moonframe-app --features capture`
4. `scripts/screencast/simple/make.sh SKILL_DIR NAME`

Changed only the words? `make.sh SKILL_DIR NAME --skip-record` voices the last
take again. Record again if the scene order or actions change.

Start each scene with an `en:` line. Set `voice_delay` in the JSON to wait
for a result before that line starts. Add lines such as `+8.8s: Here's the slider.`
to describe a result after the request. Times are seconds from the start
of the scene, measured before adding chapter breaks. Check each result in
the footage just before the corresponding line. `narrate.py` requires at
least a quarter second between readings and checks that the last one fits.

Chapter titles last 5.6 seconds. The background softens for a 2.75 second
pause, then the demo resumes under the title. The factory close-up follows
the pinned icon into a new chat. After shipping, the viewer sees the same
factory reopen with the fixes approved and dark mode in progress. Follow
Mika from that card to the team view. The release and agent map have
navigation marks without interrupting the demonstration.

## What the diagrams show

The local model card illustrates a setup outside the recording guest. See
[Pi local models](https://docs.earendil.com/pi/latest/models),
[OpenCode and Ollama](https://opencode.ai/docs/providers/#ollama),
[GGUF models in Ollama](https://huggingface.co/docs/hub/ollama) and
[Qwen Coder](https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF).
The example assumes Ollama is installed and running. The film does not
download a model, sign in to a service or send any chat data to it.

The plugin diagram shows one possible [WebAssembly provider](../../../docs/wasm-providers.md).
A [plugin](../../../docs/plugins.md) can also consist of just Luau.

## Good to know

- Clicks are in the screenshot's pixels and drags in points (half of them).
  They hold for this display size, menu bar and Dock: after a change to
  Simple's layout, look at a screenshot of each scene before recording.
- The opening grid shows 16 windows, all different (`GRID` and `THEN` in
  `screens.py`): scenes of the film, by name, and windows photographed by
  `windows.py`. The closing's map and diagram are scenes too (`TILES` in
  `wall.py`). After changing a photographed window, run
  `windows.py SKILL_DIR NAME` again.
- The six desktops are filmed once, into `target/film/together`, each window in
  four stages (`STAGE` in its file). After changing one, run
  `together.py SKILL_DIR NAME` again. The chapters are `BREAKS` in `breaks.py`,
  by the scene they come before.
- The closing screen's other tiles are drawn from the components' own demos in
  `app/components/demos`, each cut to the part `TILES` says: look at them
  again after a change to a demo.
- Two of its tiles say that components are only a start: `CHANGED` is what the
  chart turns into at "Change them", and `your-own.luau` is a UI no component
  draws, beside its code. The words `screens.py` waits for (`heard`) must stay
  in `closing.txt`. Check the final subtitle pauses in `screens.py` against
  the new recording whenever the closing changes.
- The news scene reads NASA's live technology feed (`windows/news.luau`). Look at
  it right before recording and set that scene's last click to an article that
  starts with text: the reader leaves pictures blank. The first row is at 360,
  and rows are 184 pixels apart.
- "Studio", the other computer, is the same virtual Mac: `prepare.sh` adds it to
  Simple's machines, and `sheprd-acp.sh` answers there from `~/film/studio`. The
  sizes its window shows are made up, as are the sessions on the map of agents.
  The guest's own logs are neither read nor changed.
- What Simple learns from past chats is asked for in those made-up sessions
  (`WANTS` in `logs.py`), and `peer.py` answers as an agent would, in the form
  Simple asks for. It does so only with an agent that lists a mode that just
  reads, which is why `sheprd-acp.sh` lists the peer's modes.
- The scene about Crew turns the plugin on through `moonframe-app`: the question
  over the window is the app's own, and the click on Yes answers it.
- The agent's pointer and the schedule it proposes are the app's own: `peer.py`
  calls the MCP tools an agent has (`moonframe-app`, `moonframe-scheduler`),
  which only the `chat-recording` build hands to a script. Turning schedules on
  adds a button to the header, and memories another, so the scenes after them
  click further left.
- An MCP server added in the guest stays for the next takes, as Sheprd keeps it
  (`~/.config/sheprd/mcp.toml`), and puts a button in the header that moves the
  others. The Connections scene shows how to enter the
  [X MCP server](https://docs.x.com/tools/mcp) and stops before Add.
  Signing in requires a registered client ID.
- Scenes are named, so they can be moved: `breaks.py`, `screens.py`, `wall.py`
  and `cold.py` find them by name. Clicks do not follow, though. Apps kept in the
  activity bar, and a plugin's button in the header move what comes after them, so rehearse every scene after the first
  one moved. The cover's time in `make.sh` is a moment of the finished film.
- Three chats work in the Ship 2.0 window at once (`together_in_it` in `peer.py`).
  The release diagram comes before the first request. Show each chat and
  its prompt as it starts. Each cursor belongs to a chat,
  so the film never claims one chat can launch three independent cursors.
  They wait for each other and for the window to be open, as an agent's pointer
  shows only in a window that is drawn. Each step starts with the seconds
  to wait after that chat's previous action, or after the window opens for
  its first step. Check both the cold open and the release scene after a
  timing change. The last test should finish before “Everything's ready.”
- Close Finder's windows in the guest once by hand, then wait half a minute: it
  reopens those it last saved.
- A locked virtual Mac films its lock screen. Its display must stay awake:
  `prepare.sh` starts `caffeinate`, which ends when the Mac restarts.
- On a busy computer scenes run longer than their `hold`, and leave pauses.
