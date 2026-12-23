# The live Simple

<https://moonframe.dev/simple/> runs Simple's windows in the page. Visitors
pick a request, use the window it gets, and send a follow-up that changes it.
The requests and answers are written in `scenes.json`; the windows are real
Luau files on the components in `app/components`.

| File | |
| --- | --- |
| `scenes.json` | each chat's requests and answers |
| `windows/*.luau` | its window, written by Claude from the brief Simple gives its agent; `{step}` is how many requests it has had |
| `prelude.luau`, `postlude.luau` | `ui`, `use`, `component` and `mod` for the page |
| `build.py` | puts those and the components used in `site/simple/live/windows.txt` |
| `test.mjs` | runs each window and uses each control |
| `cover.mjs`, `montage.py` | the cover picture, from the live windows and `trip.png` |

After changing a window, a scene, or a component one uses (CI checks both):

```sh
python3 website/tools/simple/build.py
node website/tools/simple/test.mjs
```

In `site/simple/live/`, `worker.js` runs the bundle in the Luau VM away from
the page, `draw.js` draws the tree it returns, and `live.js` is the chat.
`draw.js` knows only the elements and style keys these windows use: a window
with others needs them added there.

`luau.js` and `luau.wasm` are Sheprd's build of the Luau VM, copied as they are
from `crates/sheprd-relay/src/viewer/assets` in
[sheprd-labs/sheprd](https://github.com/sheprd-labs/sheprd) (Apache-2.0);
`scripts/build-share-luau.sh` there builds them. Luau is MIT licensed,
© Roblox Corporation and Lua.org, PUC-Rio. That VM only lets Sheprd's own
elements out as a view, so the tree leaves as JSON in the data of a `send`.
