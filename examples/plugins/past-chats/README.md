# Past Chats

Browse, search, filter, and carry on chats from [Simple](../../../apps/simple)
and other coding agents on this computer (Claude Code, Codex, Copilot, Gemini,
OpenCode, and Pi) inside any chat's window via `chats-window`.

It comes with Simple, turned on. Turn it off in **Settings… → Plugins** to
disable `chats-window`, the `own-chats` example mod, and its agent brief
(`providers/past` also stays available to the `agents` app while the Agents
plugin is on).

- `mods/own-chats`: guarded mod for the "Find any chat you had" example and the
  `chats-window` agent brief.
- `components/chats-*.luau`, `past-chats.luau`, `past-offer.luau`: the live
  chats table, filters, reader, and carry-on UI.
- `providers/past`: starts the native `past` provider (`crates/moonframe-past`).
