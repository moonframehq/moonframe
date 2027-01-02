# lm terminal preview

Run `cargo run --manifest-path apps/lumen/Cargo.toml --locked --release` from the
repository root in a terminal. The nested workspace builds independently of
Moonframe, Simple and Sheprd. Use Ctrl C or Ctrl Q to exit.

This is an offline interaction study. All conversations, accounts, models,
files, metrics, jobs and tools are fixtures. Only the layout is remembered. No
credentials, network calls, file edits or session storage are connected.
Do not enter secrets. The draft supports append and backspace on one line.
Enter in the composer leaves it in place. Long transcript lines can be clipped.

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
