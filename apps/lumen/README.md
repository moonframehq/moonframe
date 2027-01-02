# Lumen terminal and CLI

Run `cargo run --manifest-path apps/lumen/Cargo.toml --locked --release` from the
repository root in a terminal. The nested workspace builds independently of
Moonframe, Simple and Sheprd. Use Ctrl C or Ctrl Q to exit.

The default build is an offline interaction study. All conversations, accounts, models,
files, metrics, jobs and tools are fixtures. Only the layout is remembered. No
credentials, network calls, file edits or session storage are connected.
Do not enter secrets. The draft supports append and backspace on one line.
Enter in the composer leaves it in place. Long transcript lines can be clipped.

A separate build with the `fixture` feature supports only a scripted local
streaming benchmark. It accepts numbered test prompts and connects to a
loopback port supplied by the driver. The included [Rust mock server](bench/README.md#rust-mock-server)
serves the test responses for all six clients. See the [benchmark instructions](bench/README.md#shared-streaming-test).

## Run without ACP

The optional `headless` feature enables both the interactive `--chat` mode and
the headless CLI. Both use the same Moonkit turn loop, workspace tools and
OpenAI Responses provider, with no desktop or ACP process. Running `lm` with
no flags still opens the offline design preview.

For example, with a local Responses server on port 8080, run from the repository root:

```sh
cargo build --manifest-path apps/lumen/Cargo.toml --locked --release --features headless --bin lm
export PATH="$PWD/apps/lumen/target/release:$PATH"
export OPENAI_BASE_URL=http://127.0.0.1:8080/v1
export OPENAI_MODEL=local-model
lm --chat --workspace ./apps/lumen/src
lm -p --workspace ./apps/lumen/src "Read main.rs and explain how input is handled"
git diff | lm -p "Review this patch for regressions"
lm -p --json "What is a race condition?"
printf '%s\n' '{"prompt":"Name a planet"}' '{"prompt":"Describe it"}' | lm --headless
```

Use `--model ID` and `--base-url URL` after the mode to override the environment.
Custom endpoints use `LM_API_KEY` if set. HTTP is limited to loopback. To use
OpenAI, unset `OPENAI_BASE_URL` and set `OPENAI_API_KEY` and `OPENAI_MODEL`.
That sends prompts, piped data and any tool results to OpenAI and can incur charges.

### Live chat

`lm --chat` displays the destination origin, model and access level. Enter
sends a turn. Esc stops the current request and keeps completed history.
You can draft the next message during streaming. Live drafts accept up to
64 KiB of UTF-8. Pasted tabs and line breaks appear as symbols in the composer
and reach the provider unchanged. A paste that exceeds the limit or contains
other control codes is rejected in full. Edit the draft to clear the warning
before sending.

Page Up, Page Down, Home and End navigate recent output. F2 cycles the four
palettes. The preview’s sample account, model and skill pickers stay out of
live chat. Use Ctrl C or Ctrl Q to exit. No session is saved. The display
retains up to 8,192 rows or 2 MiB of text.

Chat and headless sessions retain Moonkit’s compacted history after successful
turns. They discard the oldest complete turns or compacted groups to keep
at most 4,096 messages and 2 MiB of serialized history. A group larger than
the budget is dropped in full. Interrupted turns stay out of model history.

![Kitty session with two real workspace reads using the local scripted provider](docs/live.png)

### Workspace permissions

All three modes start without filesystem tools. `--workspace DIR` lets the
model list directories, read UTF-8 files and search for literal text within
a file. The provider can receive contents of **any** file in that directory,
including hidden files. Choose a directory suitable for that provider.
`--allow-create` additionally permits creating new files. It requires
`--workspace`. These flags authorize operations for the entire session
without further prompts. The host cannot overwrite files or run commands.
Creates stage and sync the contents in the destination directory, then
publish the file with a hard link. The filesystem must support hard links.
Cancellation does not undo file operations that have already started.

Reads and creates are limited to 48 KiB per file. Directory listings and
search results return up to 128 entries. Tool events expose the operation,
path and success flag, including failures and permission denials. Raw tool
results stay out of the event stream.

### Headless output

`-p` prints the final answer. On a terminal it drops control characters
except tabs and newlines. Redirected output preserves the original text.
Piped UTF-8 input (up to 4 MiB) follows the
optional prompt after a blank line. With `--json`, stdout is JSON Lines with
`delta` and `tool` events and a `done` event containing the complete answer in `text`.
`--headless` emits `{"type":"ready"}`, then reads one JSON prompt per line
(up to 4 MiB including the newline). Send the next prompt after `done`.
EOF discards history. A failed JSON write stops the active turn. Errors end
the process with a nonzero status and diagnostics on stderr. See the
[direct benchmarks](bench/DIRECT.md) for a fully offline replay.

## Compare layouts

Bare is the default. A first-run hint disappears on input. F2 cycles through
Bare, Dusk, Paper and Studio. Use `/theme` and arrow keys for a live preview,
Enter to apply, or Esc to cancel. On normal exit, the preview saves the selected
layout name in `$XDG_CONFIG_HOME/lumen-tui-preview/layout` (defaulting to
`~/.config/lumen-tui-preview/layout`). Delete this file to reset the hint.

![Bare on first launch](docs/first-run.png)

Dusk is the original dark chat. Paper moves timestamps and tool labels into the left margin at 78×20
and up. Studio shows a workspace sidebar at 92×24 and up. Smaller terminals
use the single-column view with the selected colors. Minimum size is 40×13.

![Bare and Dusk above Paper and Studio at 94×30](docs/layouts.png)

Bare follows the terminal palette. It drops the header and sidebar, folds tool
output into one line and shows slash suggestions below the prompt. Ctrl O toggles
the tool details on the sample search exchange. The /, @ and $ pickers appear
under the composer. The footer keeps the account and billing method visible
even at 40 columns. This preview still uses the alternate
screen and does not provide native terminal scrollback.

## Try the controls

Use / on an empty draft or Ctrl P anywhere to open commands. Type to filter,
move with arrows or Tab, select with Enter and go back with Esc.

| Action | Result |
| --- | --- |
| /login or Ctrl L | Compare membership sign-in, API token and local endpoint flows. Select API key or token for a provider list. No credential input is accepted in these panels. |
| /model or Ctrl K | Search names, accounts and payment methods. A check marks the active choice. Focus the second GPT row to see what changes when switching to metered use. |
| /skills, Ctrl S or $ | Preview instructions and their origin, then insert a skill reference into the draft. |
| /files or @ | Filter example paths and insert a file reference. Both @ and $ open pickers at the start of a word. |
| /resume or Ctrl R | Search sessions by title or branch and reopen an example exchange. The draft stays with you. |
| /context | Inspect token usage by category. |
| /compact | Preview the reduction, then choose Summarize to update the current session’s meter. |
| /usage | Compare example plan limits and API spend. |
| /jobs | Inspect job progress and stop a running job. Studio reflects the change. |
| /mcp | Inspect available tools and toggle a server connection. |
| /permissions | Cycle the selected rule through Ask, Allow and Deny. |
| /approval | Inspect a sample command. Deny is focused first. Neither choice executes anything. |

## Measurements

Run `cargo test --release --locked` here. On Linux with Python 3.11 or newer,
run `cargo build --release --locked && python3 measure.py`. The script uses a
92×30 pseudo-terminal, checks one idle second, then measures 30 warm launches,
the first model picker output and resident memory for Bare. It measures bytes
delivered to the PTY. Terminal painting, login and inference are outside the measurement.

## Session scrollback

Press Page Up or Home in a chat to inspect the session, including mock tool
output. Move by line with ↑ and ↓, by page with Page Up and Page Down, or jump
with Home and End. Esc restores the composer and its draft. This is an in-app
history view shared by all layouts.

![Session history in Bare](docs/history.png)

To inspect a saved, plain UTF-8 transcript instead, use `target/release/lm
--history transcript.txt`. It opens at the last page. The file stays associated
with the first preview session. This reader assumes a stable regular file.
Reopen to pick up appends. It does not yet consume Moonkit session events.

The reader thread seeks directly to byte ranges, keeps three 16 KiB chunks
plus newline lookahead and wrap offsets, and delivers the visible rows to the
UI. It replaces control characters with spaces and normalizes CRLF. Very
long lines may have an extra break at a UTF-8 boundary when no newline is
nearby. A resize rewraps cached content on demand. Older page requests cannot
replace a newly opened session.

See [terminal benchmarks](bench/README.md) for the cross-app comparison,
raw data and the complete scrollback stress test.
