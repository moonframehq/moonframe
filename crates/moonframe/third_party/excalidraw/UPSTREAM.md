# Vendored Excalidraw

- **Upstream repository:** https://github.com/excalidraw/excalidraw
- **Version:** `@excalidraw/excalidraw` 0.18.1 from npm; it and every package
  under it are pinned, with their hashes, in `package-lock.json`
- **License:** MIT. `LICENSES.txt` has it with those of every package and
  font in the bundle. `licenses/` keeps the ones their packages leave out.

`dist/` is what the app is built with; nothing is loaded from the network.
`src/` is ours: the page around the editor, and how a mod's elements and the
user's drawing come together (`merge.js`).

`just excalidraw` builds `dist/` and `LICENSES.txt` again and runs the tests
of `merge.js`. `dist/SHA256SUMS` are the sums of the files unpacked.

## What the build changes

- One classic script, as the page may load no module, worker or font. The
  fonts are bytes in `fonts.js`, which `boot.js` hands over in place of their
  addresses.
- `LaserTrails.onFrame` ends when nobody shares the drawing. Upstream it asks
  for a frame forever, so an idle drawing would wake 60 times a second. The
  build fails when the patch no longer fits.
- Left out: Mermaid import, every language but English, and the fonts
  Xiaolai (Chinese, 12 MB), Liberation Sans and Assistant.
