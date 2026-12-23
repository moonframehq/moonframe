# The live Simple

<https://moonframe.dev/simple/> runs Simple's windows in the page. Visitors
pick a request, use the window it gets, and send a follow-up that changes it.
They are the examples the app itself ships, in
`examples/simple/examples/<id>/`, so there is one copy of each: those whose
`example.json` has a `website` name show here. The windows are real Luau files
on the components in `app/components`.

| File | |
| --- | --- |
| `examples/simple/examples/<id>/example.json` | the chat's requests and answers, as `steps`; the app shows the first `shown` of them, the page all |
| `examples/simple/examples/<id>/window/main.luau` | its window, written by Claude from the brief Simple gives its agent; the build sets `STEP`, how many requests it has had, and `DRAGS`, which the app's confined windows can't |
| `prelude.luau`, `postlude.luau` | `ui`, `use`, `component` and `mod` for the page |
| `build.py` | puts those and the components used in `site/simple/live/windows.txt` |
| `test.mjs` | runs each window and uses each control |
| `cover.mjs`, `montage.py` | the cover picture, from the live windows and `trip.png` |

After changing a window, what was said, or a component one uses (CI checks both):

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
