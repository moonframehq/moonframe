# Vendored Excalidraw

- **Upstream repository:** https://github.com/excalidraw/excalidraw
- **Version:** `@excalidraw/excalidraw` 0.18.1 from npm; it and every package
  under it are pinned, with their hashes, in `package-lock.json`
- **License:** MIT. `../web/LICENSES.txt` has it with those of every package and
  font in the bundle. `licenses/` keeps the ones their packages leave out.

`../web` is what the plugin shows; nothing is loaded from the network. `src/`
is ours: the page around the editor, and how a mod's elements and the user's
drawing come together (`merge.js`).

`just excalidraw` builds `../web` again and runs the tests of `merge.js`.

`overrides` in `package.json` holds three packages under it at versions without
known vulnerabilities (`npm audit`). Only `nanoid` is in the bundle; the others
belong to Mermaid, which is left out.

## What the build changes

- One classic script, as the page may load no module, worker or font. The
  fonts are bytes in `fonts.js`, which `boot.js` hands over in place of their
  addresses.
- `LaserTrails.onFrame` ends when nobody shares the drawing. Upstream it asks
  for a frame forever, so an idle drawing would wake 60 times a second. The
  build fails when the patch no longer fits.
- The Firebase settings of excalidraw.com's own sharing are emptied. Their key
  is public and the editor never reads it, but secret scanners report it. The
  build fails when a Google key is in the bundle.
- Left out: Mermaid import, every language but English, and the fonts
  Xiaolai (Chinese, 12 MB), Liberation Sans and Assistant.
