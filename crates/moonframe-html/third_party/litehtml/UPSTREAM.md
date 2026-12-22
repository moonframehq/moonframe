# Vendored upstream litehtml

- **Upstream repository:** https://github.com/litehtml/litehtml
- **Commit:** `5906e0baa435ed038dd3a886f73ce47bbda4d1d8`
- **Licenses:**
  - `litehtml`: BSD-3-Clause (`LICENSE`)
  - `src/gumbo`: Apache-2.0 (`src/gumbo/LICENSE`)

## Clean-room Moonmail patches

Every local modification is marked with a `Moonmail:` comment:

1. `include/litehtml/document.h`, `src/document.cpp`: Track whether any CSS
   length evaluated viewport units (`vw`, `vh`, `vmin`, `vmax`) via
   `uses_viewport_units()` so width-only resize reuse knows when a full
   re-parse is required.
2. `include/litehtml/el_image.h`, `src/el_image.cpp`: Treat `load_image() == 0`
   as an unavailable image and render non-empty `alt` text inline using the
   element's computed font and color (for missing `cid:` or blocked remote
   images).
3. `include/litehtml/master_css.h`: Extend `<tr align="center">` centering rules
   to direct child tables and divs inside unaligned cells.
4. `include/litehtml/string_id.h`, `include/litehtml/types.h`,
   `src/media_query.cpp`: Support the `prefers-color-scheme: light | dark`
   media query feature so dark-mode email stylesheets evaluate accurately.
5. `src/string_id.cpp`: Store interned strings in `std::deque<std::string>`
   instead of `std::vector<std::string>` so references returned by `_s(id)`
   stay valid when another layout thread appends via `_id(...)`.
