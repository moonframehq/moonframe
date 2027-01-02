# Lumen terminal and CLI

## Install the standalone CLI

See the [install guide](https://moonframe.dev/lumen/install/) for current downloads.
From a checkout, install the live terminal and headless CLI with Rust, a C compiler and CMake.

```sh
cargo install --locked --path apps/lumen --features headless --bin lm
lm --version
lm --codex
```

Once the first `lumen-v*` release is published, install with
`brew install moonframehq/tap/lumen` on macOS or Linux. On Debian and Ubuntu,
download the matching `lumen-cli_<version>_<arch>.deb` and run
`sudo apt install ./<filename>.deb`. Linux archives also include the standalone
`lm` executable. Check the file against the release’s `SHA256SUMS`.

Use `lm --codex` to start a chat, `lm --chat` for an API or local model,
or `lm` to explore the offline preview. Type `/quit` to return to your shell.

## Run the offline preview from source

Run `cargo run --manifest-path apps/lumen/Cargo.toml --locked --release` from the
repository root in a terminal. The nested workspace builds independently of
Moonframe, Simple and Sheprd. Type `/quit` or `/exit` and press Enter in
the composer. Ctrl+C and Ctrl+Q work anywhere, including history and menus.

The default build is an offline interaction study. All conversations, accounts, models,
files, metrics, jobs and tools are fixtures. Only the layout is remembered. No
credentials, network calls, file edits or session storage are connected.
Do not enter secrets. The draft supports append and backspace on one line.
Enter leaves ordinary drafts in place. Long transcript lines can be clipped.

A separate build with the `fixture` feature supports only a scripted local
streaming benchmark. It accepts numbered test prompts and connects to a
loopback port supplied by the driver. The included [Rust mock server](bench/README.md#rust-mock-server)
serves the test responses for all six clients. See the [benchmark instructions](bench/README.md#shared-streaming-test).

## Run without ACP

The optional `headless` feature enables both the interactive `--chat` mode and
the headless CLI. Both use the same Moonkit turn loop, workspace tools and
OpenAI Responses provider, with no desktop or ACP process. Running `lm` with
no flags opens the offline design preview until you explicitly sign in or resume Codex.

### Sign in to Codex over SSH

With the `headless` feature, run `lm --codex` or press Ctrl+L in the preview,
select **OpenAI Codex**, then press Enter to resume or sign in. You can
also open the provider list with `/login`. For a new login, the TUI shows
[OpenAI’s verification page](https://auth.openai.com/codex/device) and a
one-time code. Open the link on your own device and enter the code there.
Keep the code private. Esc cancels. If needed, enable device code login in
[ChatGPT security settings or workspace permissions](https://developers.openai.com/codex/auth/).

After approval, Lumen loads the models visible to your Codex account and
selects the first by provider priority. Chat stays disabled until discovery
succeeds. Use `/model` to retry. The new chat has no workspace tools and
carries over no preview text. Lumen ignores API keys and custom endpoints for
Codex and leaves Codex CLI credentials untouched.

On Unix, `lm --codex` reuses your login on this machine and refreshes expiring
tokens on startup. Lumen stores credentials as **plaintext** in
`~/.lumen/codex.json` (file mode 600, directory mode 700). Treat this file as
a password. It contains no messages. On a shared machine, use
`lm --codex --temporary` to skip reading and writing saved credentials.
Non-Unix builds use temporary logins only.

To change accounts or clear a rejected login, quit and run
`lm --codex --logout`, then start `lm --codex` again. Logout removes the
local copy. Already open sessions keep their access token until they exit
or it expires.

### API and local endpoints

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
If Moonkit retries a rate-limited request, the footer shows the wait.
Esc stops that retry. After a failure or cancellation, press Ctrl+R with
an empty draft to restore the original prompt for editing. Only Enter
submits it again. Check the partial reply and any file changes first,
since the provider or a tool may already have acted on the request.
Lumen keeps one recoverable prompt in memory until you restore it, send
another message or quit. Ctrl+R leaves an existing draft untouched.

Three dots mark the next reply while Lumen waits for text or a tool result.
When the transcript fills the screen, the dots move to the divider so every
line stays reachable with Page Up and Page Down.

You can draft the next message during streaming. Live drafts accept up to
64 KiB of UTF-8. The composer shows → for tabs and ↵ for each line break
(CR, LF or CRLF). The transcript displays the lines separately, including
pastes from tmux. The provider receives the original text. An ellipsis at
either edge marks text beyond the field. A paste that exceeds the limit or contains
other control codes is rejected in full. Esc acknowledges the paste warning
and leaves any running reply alone. Edit the draft before sending.

Press F1 or type `/help` for shortcuts. With an empty draft, type `/` or
press Ctrl+P to list live commands. Keep typing to filter them. ↑ and ↓ move,
Tab completes, Enter runs the selected command and Esc clears the command.
Complete commands such as `/help` accept a pasted trailing newline.
Use `/theme` and ← or → to preview themes, Enter to apply and Esc to cancel.
F2 cycles themes directly outside the preview. The `/pane` command stays
in place as the [side pane](#side-pane) gains or loses content.
Unavailable Lumen commands stay local. Other text starting
with a slash, such as `/tmp/code`, goes to the model.

Use ← and → to edit a draft, Ctrl+A/E to jump to the start or end, Ctrl+W
to erase the preceding word and Ctrl+U to clear the draft. Page Up and
Page Down navigate recent output. Home and End navigate history when
scrolled up or the draft is empty. Otherwise they move within the draft.
If a split shrinks below 40×13, input pauses until you resize it.
Ctrl+C and Ctrl+Q still quit.

Enter `/model` or press Ctrl+K to choose a model from the current
provider. Type to filter, use ↑ and ↓ to move, Enter to apply, Esc to cancel
and F5 to reload. F5 also opens and refreshes the list directly from chat,
including after a model error. Page Up and Page Down move by one visible page. With
an empty filter, Home and End jump to the first and last models. Otherwise
they move within the filter. Ctrl+U clears it.

`/model ID` filters without regard to case and highlights an exact ID
first. If initial Codex model discovery fails, pressing Enter on a draft
reopens the picker and retries discovery. The draft stays unsent.
Ctrl+K preserves your draft and cursor. A shortcut from the unfiltered
`/` menu closes that menu.

![Paging through a local provider’s model list](docs/live-model-pages.png)

Switching affects the next turn and keeps the conversation on the same
endpoint. Tool calls and results follow the conversation. Lumen
removes model-specific private metadata before sending history to another
model. During a reply the header shows the model answering now and labels
a pending change **Next**. If the list needs to load, it waits for the
current reply. Long IDs are shortened in the middle for display.

F5 keeps the highlighted model if it is still listed. If a successful Codex
refresh removes the active model, choose a replacement before sending.
Your draft stays in place. For API sessions the configured model remains selected
until you choose another. The preview’s example accounts and skills stay
out of live chat. Standalone `/quit` and `/exit` commands close the chat locally,
even during a reply. No transcript is saved. The display
retains up to 8,192 rows or 2 MiB of text. At the oldest retained row,
“Older rows discarded” indicates that the beginning has been evicted.
If a reply fails while you read history or a narrow pane, the footer
points to the error without moving you away from the page.

Chat and headless sessions retain Moonkit’s compacted history after successful
turns. They discard the oldest complete turns or compacted groups to keep
at most 4,096 messages and 2 MiB of serialized history. A group larger than
the budget is dropped in full. Interrupted turns stay out of model history.

![Kitty session with two real workspace reads using the local scripted provider](docs/live.png)

### Side pane

In `--chat` and `--codex`, the model can keep short sections beside the chat,
such as a plan, progress or findings. It calls a `panel` tool with an ID, a
title and up to 24 rows: text, checks, items and alerts with an
optional second line, fields and progress bars. Sending an ID again replaces the
section, and sending no rows removes it. Lumen draws every row itself, drops
control characters and counts the checks. The pane holds eight sections and
drops the oldest to add another. It lasts for the session.

The pane appears once it has content, beside the chat at 92 columns and up.
F3 hides or shows it. On narrower terminals F3 opens it over the chat, above
the composer. Esc closes this overlay before it can stop a running reply.
Sending a new message also closes the overlay. ↑ and ↓ scroll a pane
that is taller than the window. While the overlay covers chat, Page Up
and Page Down move through its contents. With an empty draft, Home and End
jump to the first and last pane rows. Close it to return to the same place
in the chat.

The tool only changes the display, so it needs no permission and works
without `--workspace`. Its definition adds about 1 KB to every request. Set
`LM_PANE=0` to leave it out, for example with a local model that does not
support tools. `-p` and `--headless` never send it.

![The pane in Bare, Dusk, Paper and Studio, using a local scripted provider](docs/pane.png)

### Report an issue

Type `/report`, or `/report the menu flickers`, in live chat or the offline
preview. Choose **Bug** or **Idea** with ↑ and ↓ and press Enter to see everything
that goes into the form. For a bug that is your text, the Lumen version,
operating system, theme, terminal size and terminal name. An idea shares
only your text. Chat, files, model and account stay out.

Enter opens the filled-in form on GitHub. Lumen needs no GitHub login and posts nothing.
Complete the remaining fields and submit there. Issues are public. Over SSH or
without a desktop, Enter shows the link instead. C copies it to the clipboard of your own terminal
with OSC 52, which some terminals ignore. tmux needs `set-clipboard on` or
`allow-passthrough on`. A link holds about 4,000 bytes. The review page says so when it cuts
a longer text. Esc goes back, and closing an unsent report keeps its text for
the next `/report` until you quit.

In live chat you can also ask for a draft, or choose **Ask** under `/report`.
**Ask** sends a visible message to your model, like any other prompt. The model
writes the draft with its `draft_report` tool. Nothing opens by itself: type `/report` to review it.
A draft can quote the chat, so check it for private details first. The tool
adds about 0.7 KB to every request. `LM_PANE=0` leaves it out together with
the side pane, and `-p` and `--headless` never send it.

![Asking for a draft, the finished draft, its review and the link shown over SSH](docs/report.png)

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
results stay out of the event stream. The TUI gives a short reason for
failures such as a missing file, a disabled tool or a refused overwrite.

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

Dusk and Studio center commands, shortcuts, model and provider selection,
skills, files, sessions and sample approvals over the conversation. Your
draft stays in place behind the menu. Bare and Paper keep their inline
pickers. The theme preview always leaves the conversation visible.
These menus are available in the preview, outside live chat.

| Action | Result |
| --- | --- |
| /shortcuts or F1 | Search shortcuts by key or action. Enter opens the selected menu when available. |
| /quit, /exit, Ctrl+C or Ctrl+Q | Exit Lumen and return to the shell. |
| /login or Ctrl L | OpenAI Codex offers device login with the headless feature. Other sign-in panels are demos. Never paste credentials into the terminal. |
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
| /report | Write a bug report or idea, review what is shared, then finish it on GitHub. |
| /approval | Inspect a sample command. Deny is focused first. Neither choice executes anything. |

## Measurements

Run `cargo test --release --locked` here. On Linux with Python 3.11 or newer,
run `cargo build --release --locked && python3 measure.py`. The script uses a
92×30 pseudo-terminal, checks one idle second, then measures 30 warm launches,
the first model picker output and resident memory for Bare. It also measures
Ctrl P to the first command row in Dusk and Studio. It measures bytes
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
