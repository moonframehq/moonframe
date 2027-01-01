# simple-worker-host

Run this binary on the chat host as a child of the detached `sheprd-acp` agent.
It connects directly to one worker per command and can keep working when the
desktop disconnects. Only `worker_exec` uses that worker. Native agent tools
still run on the chat host.

The worker runs only commands its owner explicitly enables for repeated
use without confirmation. See [unattended access](../simple-worker/README.md#unattended-access).
Neither the agent nor the host can grant permission through a tool call.

## Install and select a target

Build with `cargo build --locked -p simple-worker-host`. Launch the installed
binary by absolute path or from a trusted host PATH. Set the target in the
trusted agent launch configuration. Never construct the launch command from
chat text. Keep HOME, the executable search paths, SSH configuration and the
following files outside agent-writable project directories.

The host reads `$HOME/.config/simple/targets.json` once at startup (up to 1 MiB).

```json
{
  "targets": [
    {
      "id": "box",
      "local": {
        "program": "/absolute/path/to/simple-worker",
        "config": "/absolute/path/to/worker.json"
      }
    },
    {
      "id": "linux",
      "ssh": { "destination": "trusted-ssh-alias" }
    }
  ]
}
```

IDs are unique, case-sensitive and match `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`.
Each entry has exactly one transport. Unknown fields, ambiguous entries,
invalid paths and invalid aliases reject the whole file.

* Local execution uses pipes to the absolute program with separate arguments
  `serve --config /absolute/path/to/worker.json`.
* SSH uses the host's OpenSSH client and a trusted alias. Each dot-separated
  component follows the ID grammar, with 253 bytes maximum overall. Configure
  the account, keys and known hosts in advance. Batch mode and strict host key
  checks are mandatory. TTYs, agent and X11 forwarding, port forwarding and
  connection sharing are disabled. The only remote command is
  `simple-worker serve`. The account must resolve it via its trusted PATH.
  It reads the remote `$HOME/.config/simple/worker.json`.

## MCP stdio

```sh
simple-worker-host mcp --target linux
```

For a configuration preflight, run the same command with `</dev/null`.
The host validates the target before reading stdin. Clean EOF exits silently
with status 0 for a configured target. Invalid or missing targets exit 2.
This check never starts a worker or tests connectivity.

The server identifies itself as `simple-worker`. Send newline-delimited
JSON-RPC 2.0, beginning with `initialize` and `notifications/initialized`.
It supports `ping`, `tools/list`, `tools/call` and `notifications/cancelled`.
One call can run at a time. Concurrent calls are refused without queuing.

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"worker_exec","arguments":{"program":"test","args":["--verbose"],"timeoutMs":30000}}}
```

The arguments are a Moonkit `SystemExecRequest`. The worker authorizes the
operation name and the entire literal argument vector. Omitted `args` means
an empty vector. Optional `cwd` is relative to the worker root with no parent
traversal. Optional `env` accepts strings for Moonkit's terminal and locale
keys only. Required `timeoutMs` is an integer from 1 through 300000. The worker
may apply a smaller limit. No target, SSH options or credentials are accepted.

The text result identifies the target and reports the exit code and streams
for a completed process. Each text field is capped at 32 KiB with an explicit
truncation marker. Nonzero exits, worker errors and transport failures set
`isError`. Invalid parameters produce a JSON-RPC error.

## One-shot CLI

```sh
printf '%s\n' '{"program":"test","args":["--verbose"],"timeoutMs":30000}' |
  simple-worker-host run --target box
```

Send one JSON request and close stdin. Read one direct Moonkit
`SystemExecReply` line on stdout. Diagnostics go to stderr.

| Host exit | Meaning |
| --- | --- |
| 0 | Delivered a reply, including `{"error":"..."}` or a nonzero `exitCode`. |
| 2 | Definitely not dispatched. Check the request, config or handshake. |
| 3 | Outcome unknown. **Do not retry.** Check worker state for side effects. |

## Wire and failure handling

Each UTF-8 JSON line is at most 1,048,576 bytes including LF. The same byte
limit applies to the entire CLI input. The worker speaks first with
`{"version":1,"id":"box","operations":["system.exec.v1"]}`. After validating
the version, exact target ID and capability, the host writes one
`{"op":"system.exec.v1","request":...}` line, keeps stdin open and reads
one strict reply such as `{"stdout":"ok","stderr":"","exitCode":0}`.

The CLI input, handshake, request write and host output each have a 10-second
deadline. The exchange from write through reply also has a total deadline of
`timeoutMs` plus five seconds for transport and cleanup. Idle MCP sessions
wait for input. A matching cancellation or MCP EOF closes worker stdin and
discards the result. The host gives the transport two seconds to exit before
forcing termination and waiting up to one more second.

Once writing begins, a timeout, loss of connection or malformed reply can
leave the outcome unknown. Cancellation cannot undo side effects. Treat a
missing result after cancellation or disconnect the same way. **Do not retry.**
There is no automatic retry, alternate target or local fallback.
