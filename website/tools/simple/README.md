# The live Simple

<https://moonframe.dev/simple/> runs Simple's windows in the page, with a
stand-in for its agent. Visitors pick a request or type one, use the window it
gets, and ask for changes. No model runs: `site/simple/live/agent.js` matches
the words and edits the window's Luau file, which the page then runs, and says
so when it doesn't understand. The windows are real files on the components in
`app/components`, with what an edit changes in tables and constants at the top.

| File | |
| --- | --- |
| `scenes.json` | the chats the page offers, with their requests and answers |
| `windows/*.luau` | the windows: one a scene, and the ones for typed requests |
| `app.luau` | what the app's `places` provider would find: the trip's photos and words |
| `prelude.luau`, `postlude.luau` | `ui`, `use`, `component` and `mod` for the page |
| `build.py` | puts those and the components used in `site/simple/live/` |
| `test.mjs` | runs each window, uses each control, and talks to the agent; `-v` prints the chats |
| `montage.py` | the cover picture, from the page's pictures |

After changing a window, a scene, the agent, or a component one uses (CI
checks both):

```sh
python3 website/tools/simple/build.py
node website/tools/simple/test.mjs
```

To teach the agent a request, add it to its window's entry in `EDITS` (or to
`opening` for a new window) and to `CHATS` in `test.mjs`.

The film and pictures (`site/simple/tour.*`, `*.webp`) are the real app with
scripted replies. For a new take, encode the film, take the pictures from its
frames, turn its `.srt` into `tour.vtt`, and set `duration` in `apps.json`:

```sh
ffmpeg -i TAKE.mp4 -r 30 -c:v libx264 -preset slow -crf 25 -pix_fmt yuv420p \
  -c:a aac -b:a 96k -ac 1 -movflags +faststart website/site/simple/tour.mp4
```

In `site/simple/live/`, `worker.js` runs the bundle in the Luau VM away from
the page, `draw.js` draws the tree it returns, and `live.js` is the chat.
`map.js` is `ui.map` over one picture of the coast,
so a visitor's browser asks no other server for tiles, routes or photos.
`draw.js` knows only the elements and style keys these windows use: a window
with others needs them added there.

`trip/` has that picture (OpenStreetMap's tiles, © OpenStreetMap
contributors, ODbL), the road and its driving times from
routing.openstreetmap.de, and photos from Wikimedia Commons, each under the
license its card names (`app.luau` links its page). `windows/code.luau` holds
part of the diff of pull request #601, and nothing in it runs git.

`luau.js` and `luau.wasm` are Sheprd's build of the Luau VM, copied as they are
from `crates/sheprd-relay/src/viewer/assets` in
[sheprd-labs/sheprd](https://github.com/sheprd-labs/sheprd) (Apache-2.0);
`scripts/build-share-luau.sh` there builds them. Luau is MIT licensed,
© Roblox Corporation and Lua.org, PUC-Rio. That VM only lets Sheprd's own
elements out as a view, so the tree leaves as JSON in the data of a `send`.
