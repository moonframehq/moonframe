# Memories

What you, or an agent you asked, wanted kept for later chats: behind the brain
in [Simple](../../../apps/simple)'s header. It comes with Simple, turned on. Turn
it off in **Settings… → Plugins** and it is gone: the brain, the agents' tools
and what new chats are told. Your memories stay on disk, for when you turn it
back on and for your other Moonframe apps.

- Search your memories, correct them in place, and forget them (**Undo** brings
  one back).
- Pin one and every new chat is told it with its first prompt. Agents search the
  others when they need them.
- What an agent saves waits for you to **Keep** it. The brain has a dot when one
  saved another since you last looked.

It has two parts: `mods/memories`, the panel, a mod of the region `header`
([docs/plugins.md](../../../docs/plugins.md#an-icon-in-simples-header)), and
`providers/memories`, which starts the Rust provider built into Moonframe
(`crates/moonframe-memories`).
