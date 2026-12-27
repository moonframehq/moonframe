# Simple: the first agent

What Simple does on a computer with no coding agent: offer to install one,
sign in to it, and get to the first answer without a terminal.

Status (2026-12-26): built, not merged. The Sheprd part (step 4) is a change of
its own there; until it lands and the revision here is bumped, Codex installs in
a click only where npm is, and Antigravity by its command.

## Before

- A released Simple ships `sheprd-acp`, so `app.chat.available` is true and the
  window looks ready. `app.chat.agents` is empty and `default` stays `claude`.
- The first prompt fails: "Claude is not installed here. Install it and sign
  in, then start a new chat." No button, no command, no link.
- `agents` is also empty until the first look ends, and when it fails or times
  out, so a view can't tell "none" from "not known yet".
- `simple-ideas` tries a hidden Claude chat at launch, which fails too.
- An agent that is installed but signed out sends `Transcript::auth` (its
  sign-in methods). Moonframe ignores it: the user reads an error.

## What we can reuse

`sheprd_client::agent_manage`, at the revision `moonframe-chat` already
depends on:

- `install::install_agent_local(agent, on_step)`: installs in `~/.local`, no
  sudo, pinned versions, SHA-256 checked binaries, five minutes at most, and
  reports its steps.
- `auth::{methods_for, AuthRunner}`: browser, device code or API key sign-in,
  run headless. It gives the URL and code to show.
- In a running chat, `Command::StartAuth`, `SubmitAuthCode`, `CancelAuth`.

In Luau: `sign-in` draws a sign-in, `copy-field` a command to copy.

On a Mac without Node only Claude, OpenCode and Kimi install. Codex, Gemini,
Copilot and Pi go through npm, which the script fetches on Linux only. It
installs Antigravity nowhere.

## What the user sees

1. **Pick.** Over the message box of a new chat: "Simple needs an agent to
   answer you", then every agent it can chat with, each with its maker, the
   account it needs and **Install**: Claude, Codex, Antigravity, OpenCode,
   Copilot, Kimi Code, Pi, Gemini, Muse Code. They look alike: none is
   recommended. The list scrolls and takes the height the window has. One that
   can't be installed here in a click has **Copy command** instead.
   Under them: "Already have one? Look again", and "Install it myself", which
   shows the maker's command to copy.
2. **Install.** The row shows the current step and Cancel. A failure says why,
   with Try again and the command to copy.
3. **Sign in.** The same place turns into the `sign-in` component.
4. **Ready.** The card goes and the box has focus. What was typed meanwhile is
   still there; the user sends it, Simple never does.

The card never blocks the app: Home, Examples and copies someone sent need no
agent. Home shows one line, "Set up an agent", that opens a new chat. A small
launcher window grows for the card, as it does for a menu.

| Case | Shown |
| --- | --- |
| Still looking | Nothing new |
| The look failed | "Couldn't look for agents", Look again |
| None installed | The card, at Pick |
| Installed, signed out | After an install, the card at Sign in; else the chat asks over its box once its agent does |
| Only on another computer | The card, which points to the computer picker under the box |
| No `sheprd-acp` | Today's reason, no card |
| Agent removed later | The card again; old chats stay readable |

## Decisions

| Question | Decision |
| --- | --- |
| Install for them? | Yes, on a click that names what is installed and where. Never by itself. |
| Which ones | All we support, in one scrolling list with the big names first. No "Recommended", no "More agents". |
| The look | The list in `design/simple-first-agent/mockups.luau`. |
| Who may ask | Only the guarded shell (`starters`). No window, plugin or agent tool. |
| Where keys go | Straight to `agent_manage`, which keeps them in Sheprd's private folder. Never in Luau state, logs or `app.chat`. |
| Noticing an outside install | Look again on the button. No polling. A look as the window regains focus waits for a signal mods can hear. |

## How it is built

1. **The provider** (`crates/moonframe-chat/src/setup.rs`) publishes
   `app.chat.setup = { looked?, looking, installable, install?, sign_in? }`. A
   failed look keeps the agents it knew.
2. **Install** runs Sheprd's recipe (`unix_install_script`) itself, in a process
   group of its own, so Cancel and quitting end all of it: `install_agent_local`
   can't be stopped. One at a time, ten minutes at most.
3. **Sign in** uses `AuthRunner`, 15 minutes at most. `chat.sign_in` is a chat's
   own `Transcript::auth` in the same shape. Both are what `sign-in` draws, which
   now also takes a code its page gave.
4. **The card** (`apps/simple/components/agent-setup.luau`) goes in through
   `agent-chat`'s `setup`, which keeps the draft while there is no agent. No
   agent is started ahead, nor asked for ideas, before one is signed in to.
5. **In Sheprd**: Codex from its own release binary, pinned and checked, as
   Claude is, and Antigravity, which it could sign in to but not install.

## Checks

- Rust: none / failed / found stay apart; only `starters` may install or sign
  in; a key is in no publish, log or record; cancel ends the process group.
- Luau: each case in the table, wide, narrow and as a launcher.
- By hand: a clean macOS VM and a clean Linux VM, from the released bundle to a
  first answer. A fake `HOME` is not enough: `/opt/homebrew/bin` is always
  searched.
- Screenshots, light and dark.

## To find out

- Whether the pinned Claude binary updates itself when installed this way.
- A clean macOS VM and a clean Linux VM, and a sign-in finished for real: not
  tried yet.
- The site still says to install an agent first (`website/site/simple`): change
  it with the release that has this.
