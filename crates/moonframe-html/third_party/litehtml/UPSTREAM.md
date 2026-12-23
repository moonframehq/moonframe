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

## Moonframe patches

Marked with a `Moonframe:` comment:

6. `src/document.cpp`: Measure the tree gumbo built without recursion and
   refuse one deeper than 1,024 levels or larger than 131,072 nodes before
   `create_node`, layout and drawing recurse over it.
7. `include/litehtml/css_parser.h`, `src/css_parser.cpp`: Stop nesting CSS
   blocks and functions at 32 levels and skip the rest of a deeper one flat,
   so neither the parser nor the token tree it builds recurses without
   bound.
8. `src/style.cpp`: Give each property's `var()` substitution a budget:
   64 levels (values within values, variables within variables), 4,096
   evaluations (failed ones and fallbacks included) and 16,384 inserted
   tokens counted with all nested in them. A spent budget stops at once
   without trying fallbacks, so chained, doubling or fallback-heavy
   variables cannot recurse without bound or grow exponentially.
9. `src/gumbo/src/gumbo.h`, `src/gumbo/src/parser.c`: Stop a parse after
   262,144 nodes (clones of formatting elements included) and mark its
   output `truncated`, which `document.cpp` refuses; keep at most 32 active
   formatting elements after the last scope marker, so reconstructing them
   cannot clone without bound.
10. `src/document.cpp`, `src/style.cpp`, `include/litehtml/style.h`: Refuse
    a parse gumbo stopped early (or without a root) before reading it, and
    give all `var()` substitution in a document a shared budget of 4 Mi
    tokens (a long string, name or number costing by its bytes), each copied value and
    argument list charged first, and none copied once it is spent. `src/gumbo/src/parser.c` also stops
    once clones have copied 8 MiB of attributes, copying none past it.
11. `src/render_inline_context.cpp`: Compare inline widths by value at line
    breaks and at the end of the context. MSVC 14.52 emitted an invalid
    pointer dereference for the nested maximum followed by pixel addition
    in Windows builds. Preserve the zero floor and pixel comparisons.
