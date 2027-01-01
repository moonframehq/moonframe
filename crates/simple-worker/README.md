# simple-worker

A one-command stdio worker for Linux and macOS. Build with
`cargo build --locked -p simple-worker --release`. Other platforms refuse
to serve. There is no listener, account pairing, credential store or agent.

## Install and trust

Run under a **dedicated, unprivileged account** with access only to the
intended project. Keep secrets, SSH agents, unrelated files and privileged
groups out of that account. Use a trusted launcher or authenticated SSH
connection with a fixed command `simple-worker serve`, a trusted account
PATH and no PTY. The caller controls stdin. The worker ID checks routing,
and supplies no authentication.

**This is not OS sandboxing.** An allowed executable has all the account's
permissions, including file and network access. Even a fixed test command
can run code from the project, read local configuration or follow symlinks
itself. Review those inputs too. Avoid interpreters with general execution
options, daemonizing programs and commands that change credentials. Protect
the worker binary, config, configured executables, root path and their parent
directories against changes by untrusted users and project code. Prefer
administrator-owned, read-only configuration outside the checkout. Use OS
isolation or a disposable VM when running untrusted code.

## Unattended access

Detached chats keep working when the desktop is offline. Every caller that
can reach the worker with the chat host’s credentials can invoke an enabled
command repeatedly, without a prompt. This includes other processes running
as the same user and agents following untrusted instructions. The worker
owner grants this access separately for each exact command and argument
list by setting `allowUnattended` to `true` in the worker configuration.
Missing or false denies execution, including for pre-existing configurations.
Requests cannot supply the grant.

Only grant operations that are safe to repeat in any permitted subdirectory
and with any accepted environment. Keep deploys, cleanup scripts and other
operations that require confirmation out of this list. To revoke access,
set the flag to false or remove the entry. Each new worker process reads
the file at startup, including for calls from an already open MCP session.
A process that already loaded its configuration can finish.

## Configuration

`simple-worker serve` reads `$HOME/.config/simple/worker.json`.
`simple-worker serve --config /absolute/path` selects an explicit file.
For example, a worker with one allowed invocation could use

```json
{
  "id": "box",
  "root": "/absolute/project",
  "commands": [
    {"name": "where", "program": "/bin/pwd", "args": [], "allowUnattended": true}
  ],
  "maxTimeoutMs": 30000
}
```

- Use a stable ID matching `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`. Configuration,
  root and executable paths must be absolute and contain no `..` components.
  Missing or invalid configuration fails before the handshake.
- An empty commands list denies everything. Each entry requires an operation
  name, executable and exact ordered argument list (use `[]` for none).
  Each name and argument list must be unique as a pair.
  The request's `program` selects the name. No argument substitution, glob
  expansion, shell command construction or executable lookup is performed.
- Omit `cwd` to start at the root, or supply an existing relative directory.
  The worker opens each component beneath the root without following
  symlinks. Empty paths, backslashes, absolute paths and `..` are rejected.
- Child stdin is null. The worker clears inherited environment variables
  and accepts only Moonkit's validated `TERM`, `LANG`, `COLORTERM`,
  `NO_COLOR`, `FORCE_COLOR` and `LC_*` keys. A forbidden key denies the request.
- Both timeout values must be integers from 1 through 300000 milliseconds.
  The smaller value applies.

## Wire protocol

Use UTF-8 JSON with one LF per line, at most 1,048,576 bytes including LF.
The worker writes the first line, receives the second, writes one direct
Moonkit reply and exits. For example

```jsonl
{"version":1,"id":"box","operations":["system.exec.v1"]}
{"op":"system.exec.v1","request":{"program":"test","args":["--verbose"],"timeoutMs":10000}}
{"stdout":"ok\n","stderr":"","exitCode":0}
```

Keep stdin open until the reply. EOF, further input during execution,
SIGHUP, SIGINT or SIGTERM cancels the command. The worker sends SIGKILL to
the command's process group on cancellation, timeout and leader exit, then
reaps the leader. Descendants that leave that group can escape cleanup.
Killing the worker with SIGKILL prevents cleanup. A lost reply leaves the
outcome unknown. Never automatically retry.

Nonzero exits are completed commands. A signal exit has code -1. Each stream
is drained concurrently and returned as lossy UTF-8 up to 64 KiB, including
a trailing `[truncated]` line when shortened. Refusals, timeouts and execution
failures use the error shape `{"error":"command timed out after 10000ms"}`.
Worker diagnostics go to stderr.
