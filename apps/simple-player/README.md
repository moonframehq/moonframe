# The player's shell

What a window exported from Simple as a Mac app runs in
([plan](../../plans/moonframe-player.md)). It is no app to open by itself:
`just player-kit OUT` builds the executable (`crates/moonframe-player`) and
stages this shell beside Simple's style and the components below.

`[bundle] components` in `moonframe.toml` approves what an exported window may
`use`; what those import comes along. Add a component there once it needs no
provider and no computed import: the build refuses one that does. Keep a name
once it has shipped, as a window exported again still imports it.
