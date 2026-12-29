# Agents

A live map of every session Claude Code, Codex, and Pi had over the last week in
[Simple](../../../apps/simple) or elsewhere: sized by work time, grouped by
project, joined to who started whom, with timeline playback, search, and
**Carry On Here**.

It comes with Simple, turned on. Open it from **View → Agents** (and pin it to
the activity bar if you like), or turn it off in **Settings… → Plugins** to
hide the map. [Agent Talk](../agent-talk) can still use `runs` if enabled.

- `mods/agents`: guarded `activity` mod driving `ui.agent_map`.
- `components/agents-found.luau`: search results sidebar for the map.
- `providers/runs`: starts the native `runs` provider (`crates/moonframe-runs`).
- `providers/past`: starts the native `past` provider (`crates/moonframe-past`)
  for **Carry On Here** even when Past Chats is turned off.
