# Simple: chats on your other machines

A chat in Simple whose agent runs on another of the user's computers, or on a
remote VM, started, watched and carried on from the same window. Two pull
requests: the chats, then tools of this computer for a remote agent.

## Transport

Sheprd's own, as `sheprd-client` and `herdr-chat-protocol` (already
dependencies of `moonframe-chat`) have it. Nothing new goes over the wire.

- **Which machines**: the hosts saved in Sheprd (`load_saved_hosts`). Sheprd's
  `host list --json` says which route to each works now (SSH, or a relay), when
  Sheprd runs; without it the saved address is used. Relay hosts go through the
  installed Sheprd's `sheprd-remote-control relay-connect`, as in Sheprd.
- **Commands** (which agents are there, start, end, read the window) are short
  `/bin/sh` scripts over the host's one shared SSH login
  (`shared_script_command`), so a security key is asked for once per host.
- **The conversation** is a stream of `sheprd-acp multiplex`: one channel per
  host for all its chats. A channel for each chat would meet sshd's
  `MaxSessions`. The bytes are the attach protocol `link.rs` speaks already.
- `sheprd chat new --host` is not used: it needs Sheprd's window open, makes a
  space in it, and answers a pane instead of the chat's endpoint.

The chat program is started detached, with an endpoint id chosen here and saved
first. An answer lost with the connection so never leaves a chat nobody knows:
asking again finds the same one. Nothing is installed on a host. One without
Sheprd says so.

`[settings] machines = [{ id, name, command }]` in `providers/chat` adds a
machine reached by a command that runs a script (`ssh box`, `docker exec -i
box`). The tests use it, with a second state folder as the "remote" computer.

## Staying connected

| What happens | What the chat does |
|---|---|
| The connection drops | `reconnecting`; tried again after 1 s, doubling to 60 s, with the cursor it reached |
| The computer slept | noticed by the clock's jump; every remote chat connects anew at once |
| The app is started again | attached from its record; what was said shows from the local history meanwhile |
| The host is off | the chat says so by name and stays readable; prompts wait, as many as a starting chat holds |
| The host refuses the sign-in | said plainly, and not tried again until the user opens the chat |
| The host restarted | the chat program is gone: `ended`, with Resume, which continues the agent's session there |

Closing a chat ends its program there. If the host is off, that is kept in the
records and done when it is next reached.

## Records

- `<profile>.json`: `host = { id, name }` on a chat, absent for a local one.
  `cwd` is then a path there. `leaving` lists programs still to end.
- `<profile>.sqlite`: a table of its own, `hosts (chat, id, name)`. The schema's
  version stays, as an older Simple refuses a newer one and would lose its
  history.
- `app.chat.chats[n].host = { id, name, away?, mod? }`, nil when local. `away`
  is why it can't be reached now, `mod` the window's.
- `app.chat.hosts = [{ id, name, state, error?, agents, controls }]`, filled in
  as the user picks a machine (`{ look_host = id }`), never by polling.

## The window

The agent writes `main.luau` in its own folder there. This computer *reads* it:
after a turn, and after a tool that wrote, one script answers with the files,
or "same". They go to `mods/window-<n>/remote/<key>/` in the profile, and nowhere
else: only `<name>.luau` and `components/<name>.luau`, plain names, UTF-8, at
most 64 files and 4 MiB, no link followed on either side. The host never opens
a connection to this computer and never names a path here.

It runs **confined**, as a window someone sent (`received:<id>`): no shell, no
web page, no file or remote picture, no provider, nothing of `app` but the
window's size and theme. A local agent's window may open a terminal, so an
unconfined one from a remote host would be a shell on this computer.

What works without more: maps, tables, charts, checklists, boards, diagrams,
forms with saved state. What does not, and the remote agent's brief says so:
`project-window`, `folder-window`, mail, calendars, feeds, chats, panes, tabs,
versions, saved UIs, and the app's own tools and check command.

## Security

- A host is less trusted than an agent here. All it sends is chat protocol,
  drawn as any chat, and the window's files, checked as above.
- Its agent gets none of the app's MCP servers, accounts, memories or schedules.
- Edits of its own window are allowed there without asking, once a script there
  said that no file the edit names is a link. All else asks. What an answer allows happens on that host only.
- Files attached to a prompt are copied to the host, as the user attached them
  to that chat.
- Host keys are checked by Sheprd's rules; one never seen is not accepted here.

## Second pull request: tools of this computer

An MCP server Simple offers the remote agent, over the same login. Off by
default; turned on per chat, by the user, on this computer. First tools: `look`
at the chat's own window (what it shows, its errors), and `read_file` /
`list_folder` in folders the user picked for that chat. Each call asks, unless
the user allowed that tool in that chat. No shell, no writing. Not started until
the first is open.

## Tests

- Unit: the start, end and window scripts run by a local `/bin/sh`; names and
  sizes a host may not send; the retry schedule; records there and back.
- `tests/peer.rs`: a simulated host behind `machines`, with its connection cut,
  its program killed, and the app started again.
- For real: a Sheprd VM over SSH.
