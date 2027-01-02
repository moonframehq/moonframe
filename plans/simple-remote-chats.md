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

## Optional worker for a new remote chat

In Simple, choose another computer beside the agent. Leave **Worker ID** empty
for an ordinary chat, or type one exact ID from the chat host's
`$HOME/.config/simple/targets.json` before sending the first prompt. Changing
computers clears the field. IDs are case-sensitive and match
`[A-Za-z0-9][A-Za-z0-9_-]{0,63}`. The saved ID stays visible above the composer.
Start a new chat to choose a different worker.

The agent, its normal tools and typed `!` commands still run on the chat host.
Only `worker_exec` goes to the selected worker, for operations and exact arguments
allowed there. This gives the agent an additional tool, with no isolation of its
existing tools. It does not turn on desktop sharing, or require it.

The worker owner must explicitly grant [unattended access](../crates/simple-worker/README.md#unattended-access)
for each exact invocation. Any process with the host’s access can repeat it,
even when the desktop is disconnected. Leave commands that need a prompt disabled.

The shell includes `worker = "linux-1"` with `start` and `host`. The detached
chat program must support `--mcp-server` and the agent must accept MCP (Pi does
not). The chat host needs `simple-worker-host` on its trusted PATH. On launch
and Resume, Simple checks `simple-worker-host mcp --target linux-1` with empty
stdin. The host validates the configured target before EOF, without running an
operation. A missing target, binary or unsupported program fails the launch.
This does not verify worker availability. The same command and arguments go
directly to the agent as the `simple-worker` stdio MCP server. Worker failures
are never routed to another computer.

Reconnecting attaches to the existing process. Restart and history reopen keep
the same ID in `host.worker` in the chat record and `chat_workers(chat, target)`
in SQLite. Neither the desktop tools script nor plugin messages select a target.

### Try a worker over SSH

The desktop needs neither binary. Build each binary for its destination.
Installation is manual. For a first run, use a read-only operation.

1. On the **worker** (Linux or macOS), build with
   `cargo build --release --locked -p simple-worker`. Install
   `target/release/simple-worker` on the dedicated account's noninteractive
   SSH PATH. Follow the [worker setup](../crates/simple-worker/README.md)
   to protect the executable, configuration and project. The allowlist
   restricts commands but cannot isolate an executable from its account.
   Create `$HOME/.config/simple/worker.json` for that account, replacing
   the root with an existing absolute directory.

   ```json
   {
     "id": "linux-1",
     "root": "/srv/project",
     "commands": [{"name": "where", "program": "/bin/pwd", "args": [], "allowUnattended": true}],
     "maxTimeoutMs": 5000
   }
   ```

2. On the **chat host**, build with
   `cargo build --release --locked -p simple-worker-host` and install
   `target/release/simple-worker-host` on the chat program's PATH. Set up
   a trusted SSH alias `build-box` and verified host key for the worker.
   The chat host must be able to log in without help from the desktop.
   Add the matching ID to `$HOME/.config/simple/targets.json`.

   ```json
   {"targets":[{"id":"linux-1","ssh":{"destination":"build-box"}}]}
   ```

   From the chat host, verify the worker returns its project directory.

   ```sh
   printf '%s\n' '{"program":"where","timeoutMs":5000}' |
     simple-worker-host run --target linux-1
   ```

3. On the **desktop**, select the chat host in a new Simple chat, enter
   `linux-1`, and ask the agent to call `worker_exec` with program `where`,
   no arguments and a 5000 ms timeout. Expect the same directory. If the
   outcome is unknown, inspect the worker before doing anything again.

The [host guide](../crates/simple-worker-host/README.md) covers local pipes
and failure handling. To test both binaries locally with temporary homes,
build them together and run [the integration tests](../scripts/test_simple_worker.py).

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
default; turned on per chat, by the user, on this computer. `look` at the chat's
own window (what it shows, its errors), and `read_file` / `list_folder` in
folders the user picked for that chat. No shell, no writing.

**Path.** `multiplex` opens streams from here only, to sockets that listen
already, and nothing that is sure to be on a host can listen on one. So the
server is a `/bin/sh` script in the chat's folder there (`tools/serve.sh`),
given to the agent by `sheprd-acp --mcp-server`. It puts each call in a file;
`tools/line.sh`, run from here on one more channel of the login, prints the
calls and writes the answers. No port is open on either computer. It answers
`initialize` and `tools/list` itself, so an agent starts while this computer is
away; a call then fails after 15 s and says why.

**Asking.** This app asks, not the agent, and shows the real path: Allow, Always
in this chat (that tool), Don't allow. A call is taken only while the chat's
agent is in a turn. Anything that runs there as the same user could write a
call, so what the question says is all the user should go by.

**Files.** A path starts with the shared folder's name. Links are followed
first, and what they lead to has to be in the folder. Hidden names are neither
read nor listed. A home folder, or what holds it, can't be shared. The path is
looked up again after the answer, and refused if it leads elsewhere by then.

**Plugins.** A plugin's tool with `elsewhere = true` comes with these, as
`<mod>__<tool>`, by the same path. The app asks for each as for the others, unless
the user lets agents use that plugin's tools unasked. The plugin is told the chat
and the computer by the app: what runs on that computer can write a call as the
chat, but not as another.

**Turning on and off.** Servers are given to an agent as it starts, so one that
runs is ended between turns and started again on its session. Off takes effect at
once, and the script tells the agent so. At most four chats of a computer have
the tools, as each takes a channel. Records: `host.tools = { on, given, folders,
allowed }` on the chat, absent for one that never had them.

## Tests

- Unit: the start, end and window scripts run by a local `/bin/sh`; names and
  sizes a host may not send; the retry schedule; records there and back.
- `tests/peer.rs`: a simulated host behind `machines`, with its connection cut,
  its program killed, and the app started again.
- For real: a Sheprd VM over SSH.
