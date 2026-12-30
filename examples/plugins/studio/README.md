# Studio

A pure-Luau multi-surface creative workspace plugin for Simple, demonstrating
how to combine Simple's workspace primitives without writing any custom Rust or
Wasm provider:

- **Own left navigation** (`navigation = "own"`) with workspace sections,
  Projects from `provider:collections`, and named Agents (`Director`, `Editor`).
- **Own top workspace tabs** (`topbar = "own"`) inside Simple's top bar.
- **Editorial film review workshop** using built-in `clip-editor` with
  `review = true`, beat markers, optional comparison cut, and live `on_moment`
  / `on_comment` callbacks.
- **Multi-persona side chat & live context chips** via `tab.props.agents` and
  `simple/app-chat` `pin` updates.
- **Shared structured records** across all views and permitted agents via
  `provider:collections` (`moonframe-collections`).

## Try it

```sh
moonframe --profile simple mod link examples/plugins/studio
just test-plugins studio
```
