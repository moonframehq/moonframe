# Memory Usage

How much memory [Simple](../../../apps/simple) uses, in the line under the chat.
It comes with Simple, turned on. Turn it off in **Settings… → Plugins** and nothing
of it runs.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/memory-usage
```

- Click the figure for what it is made of: Simple itself, each chat's agent with
  all it started, and Simple's helpers (the small programs its plugins and
  connections run). The largest chat comes first.
- Agents keep running when Simple quits, and count again once it is back.
- With the sheet closed it looks every 30 seconds, and the figure changes only
  when the total moved by 2% or a chat came or went. Open, it looks every 2
  seconds.

The figures are each process's resident memory, as `ps` gives it, added up. Memory
that processes share counts once for each, so the total is a little high, and it
differs from Activity Monitor's Memory column, which also counts compressed
memory and graphics. Not counted: web pages on macOS (the system runs them apart
from the app), terminals kept by herdr-core or tmux, and chats on other computers.

It has two parts: `mods/memory-usage`, the figure and its sheet, and
`providers/footprint`, a bash script published as `app.footprint`. macOS and Linux.
