# Memories

What you, or an agent you asked, wanted kept for later chats: behind the brain
in [Simple](../../../apps/simple)'s header. It comes with Simple, turned on. Turn
it off in **Settings… → Plugins** to remove the brain, the agents' memory tools,
the learning dialogs and what new chats are told. Weekly learning stops too.
Your memories stay on disk for your other Moonframe apps and for when you
turn Memories back on.

- Search your memories, correct them in place, and forget them (**Undo** brings
  one back).
- Pin one and every new chat is told it with its first prompt. Agents search the
  others when they need them.
- What an agent saves waits for you to **Keep** it. The brain has a dot when one
  saved another since you last looked.
- **Learn from my past chats** in Earlier Chats or under the brain suggests
  memories from past conversations. Choose which agents and projects to
  include, review the suggestions and decide what to keep. You can opt in to
  weekly checks or choose individual chats yourself.

`mods/memories` draws the [header panel](../../../docs/plugins.md#an-icon-in-simples-header).
Simple's shell mounts `components/learn-*` so it can read the selected chats
and ask an agent for suggestions in chats without tools. The plugin includes
the native providers `memories` for storage and `past` for reading chats.
Learning works even when Agents and Past Chats are both off.
