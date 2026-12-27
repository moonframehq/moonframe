# The Simple film

A nine minute tour of Simple, voiced in English by ElevenLabs' Eric. The app
is the real one, filmed in a virtual Mac. The agent is a script (`peer.py`), so
each take is the same and needs no model; say so where the film is published.

| File | What it is |
| --- | --- |
| `features/simple-tour.md` | The narration, a sentence per scene. Edit the words here. |
| `features/simple-tour.json` | What happens in each scene, and how long it lasts (`hold`). |
| `features/closing.txt` | What is said over the closing screen. |
| `peer.py`, `windows/`, `site/` | The scripted agent, the windows it writes, the bakery's page. |
| `logos/` | The logos of the opening screen, and their terms. |
| `wall.py` | The closing screen's wall of components. |
| `pills.py`, `pills.swift` | After the wall: what else Simple has, as pills that fill the screen. Count its themes and icons again before a film. |
| `ending.py` | The last screen: that Simple is open source, and where to get it. |
| `look.py`, `type.swift` | The film's colors, and its heavy titles, which `magick` can't draw. |
| `windows.py` | Photographs the opening grid's windows that are not in the film. |
| `together.py`, `features/together.txt` | Films the six desktops that play side by side, and what is said over them. |
| `breaks.py` | Puts the chapters' titles and the six desktops in the film. |
| `logs.py` | Writes the made-up Claude Code and Codex sessions the map of agents shows. |
| `drag.c` | Drags in the guest, and draws the boxes and circles of the Draw It scene. |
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
take again, in a few minutes. A sentence must end a second before its scene
does; it says which one is too long.

## Good to know

- Clicks are in the screenshot's pixels and drags in points (half of them).
  They hold for this display size, menu bar and Dock: after a change to
  Simple's layout, look at a screenshot of each scene before recording.
- The opening grid shows 16 windows, all different (`GRID` and `THEN` in
  `screens.py`): scenes of the film, by number, and windows photographed by
  `windows.py`. The closing's map and diagram are scenes too (`TILES` in
  `wall.py`). After adding or removing a scene, change their numbers. After
  changing a photographed window, run `windows.py SKILL_DIR NAME` again.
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
  in `closing.txt`.
- The news scene reads NASA's live feed (`windows/news.luau`) and opens its sixth
  article. Look at the feed right before recording and set that scene's last
  click to an article that starts with text: the reader leaves pictures blank.
  Rows are 184 pixels apart.
- "Studio", the other computer, is the same virtual Mac: `prepare.sh` adds it to
  Simple's machines, and `sheprd-acp.sh` answers there from `~/film/studio`. The
  sizes its window shows are made up, as are the sessions on the map of agents.
  The guest's own logs are neither read nor changed.
- The agent's pointer and the schedule it proposes are the app's own: `peer.py`
  calls the MCP tools an agent has (`moonframe-app`, `moonframe-scheduler`),
  which only the `chat-recording` build hands to a script. Turning schedules on
  adds a button to the header, so the scenes after it click further left.
- Close Finder's windows in the guest once by hand, then wait half a minute: it
  reopens those it last saved.
- A locked virtual Mac films its lock screen. Its display must stay awake:
  `prepare.sh` starts `caffeinate`, which ends when the Mac restarts.
- On a busy computer scenes run longer than their `hold`, and leave pauses.
