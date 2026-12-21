# M11 Tasks compatibility

Current images use the [M13 shared renderer](../../m13/README.md). The
original worker remains a standalone compatibility test for the checkpoint
format. Its private M11 protocol is described below.

Install `main.luau` at `/opt/meridian/tasks/main.luau`. The GTK adapter
starts `/usr/bin/meridian-tasks` without arguments under the guest user with
`HOME=/home/meridian`. Only the adapter writes supervisor markers.

The host flushes one JSON view at startup and one per newline-delimited
request until EOF. Send the last revision and a rendered action such as
`{"revision":0,"action":"add","text":"morning tide"}`, then
`{"revision":1,"action":"toggle:1"}` or `{"revision":2,"action":"clear"}`.
Only add accepts text. Each line including LF is limited to 1,024 bytes in
and 32,768 out. Luau owns rows, completion, summary and available buttons.
The host accepts up to 24 nonblank single-line labels of 120 UTF-8 bytes each.

The locked 0700 home holds `.meridian-tasks.json`, a 0600 compact JSON
array of `[label,done]` pairs. Missing starts empty. Unreadable, linked or
malformed state leaves the host read-only with an error. Saves sync a private
sibling, recheck the previous file, atomically rename and sync the directory.
Only then does the revision advance. It resets to zero on launch. A failed
directory sync can leave the replacement visible on restart despite an error
reply. The lock is advisory. Another same-user writer ignoring it can race
the last comparison and replacement.

From `meridian/river` on Linux or macOS, the tests load this checkout's app
in real Workspaces and use disposable temporary homes.

```sh
cargo test --locked --bin meridian-tasks
cargo clippy --locked --bin meridian-tasks --tests -- -D warnings
```
