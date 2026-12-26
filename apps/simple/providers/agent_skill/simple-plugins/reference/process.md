# A process provider

A program the app starts and keeps running, in any language, for a command
line tool or files that a sandbox can't reach. It runs as the user, with all
their access, so the app asks them before it installs one, and it is the last
choice: for a web API, use [wasm.md](wasm.md).

```text
providers/disk-free/
  provider.toml
  disk-free.sh
```

```toml
# How much of the disk is free, from `df`.
command = ["bash", "disk-free.sh"]
kind    = "process"
```

- Each line it prints is one JSON value, which replaces `app.<folder>`. Anything
  for a log goes to stderr.
- Each message of a mod is a line on stdin: `{"from":"disk-free","message":{...}}`.
  Check `from` before you act on one. An empty `from` is the app itself.
- It ends when stdin closes. If it ends before, the provider is shown as failed:
  on an error, print `{"available":false,"reason":"..."}` and go on.
- It works in its own folder. Keep caches elsewhere, as a change there restarts it.

```bash
#!/usr/bin/env bash
# Prints the free space of the disk each minute, and at once when asked.
while true; do
    free=$(df -Pk / | awk 'NR == 2 { print $4 }')
    printf '{"available":true,"free_kb":%s}\n' "${free:-0}"
    started=$SECONDS
    # A `read` that fails early means the app closed stdin.
    if ! read -r -t 60 _ && [ $((SECONDS - started)) -lt 59 ]; then
        exit 0
    fi
done
```

- macOS has bash 3.2 and no GNU tools. Use only what is on the computers it is
  for, and say in the README what must be installed.
- Never build a command from text a mod, a page or a chat gave you: pass it as
  an argument, after checking it.
