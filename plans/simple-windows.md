# Simple on Windows

Status (2026-12-23): step 2 is under way in #634; the rest is not built.
Findings come from reading the code and the released files on a Mac. Nothing
here has been run on a real Windows computer yet.

Ship Simple for Windows as a real Windows app: it installs, looks, chats,
updates and uninstalls as people there expect, with no feature quietly missing.

## What there is already

- **The release makes Windows apps.** `package.yml` builds each app a zip and a
  per-user Inno Setup installer, and `release.yml` signs both. Simple is left
  out by `windows = false` in `examples/simple/moonframe.toml`.
- **Signing is set up** (`WINDOWS_SIGNING_SUBJECT` and the Azure variables).
- **Sheprd ships `sheprd-acp.exe`**, x64 and ARM64, signed. It is in the pinned
  release `20261220.350`, and has `--headless` and `--mcp-server`.
- **It listens on a named pipe there**, `\\.\pipe\herdr-acp-<id>`, open to the
  user alone. `endpoint_address` in the protocol crate already names it.
- **A client can pick the endpoint** (`HERDR_ACP_ENDPOINT`), so nothing like
  `lsof` is needed to find where a chat listens.
- Clippy and the tests run on `windows-2025` for every pull request.

So the agent side exists. What is missing is Moonframe's end of the pipe, and
the things that make an app feel at home.

## What is in the way

| | Problem | Where |
| --- | --- | --- |
| 1 | Chats are Unix only: sockets, `lsof`, `ps`, and stubs that answer "chats need a Unix system for now" | `moonframe-chat`: `link.rs`, `program.rs`, `program/endpoint.rs`, `lib.rs` |
| 2 | With no `HOME`, which Windows does not set, there is no user folder, and state goes to a new temporary folder at each launch. A chat works in the user folder, so none could start | `xdg()` in `moonframe-packages/src/paths.rs` |
| 3 | The executable is a console program, so a console window opens with the app | no `windows_subsystem` in `moonframe-app` |
| 4 | The executable has no icon of its own | `bundle-app.sh` ignores `icon` on Windows |
| 5 | Simple hides the title bar and draws no minimize, maximize or close | `examples/simple/main.luau` |
| 6 | An agent can't use the app (`look`, `act`, `run`), as that goes over a Unix socket | `moonframe-providers/src/mcp/socket.rs` |
| 7 | The check command starts with `\\?\C:\…` and is quoted for `cmd`; Claude Code may run it in Git Bash, which eats backslashes | `check_command` in `paths/editable.rs` |
| 8 | A chat outlives the app, so its running `sheprd-acp.exe` would lock the install folder against updates and uninstalling | the installer and `update/install.rs` |

**2, 3 and 4 are in the Windows apps already released.** 3 is confirmed in
1.10.0's `Folio.exe`; 4 follows from its 1.5 KB of resources; 2 is in 1.10.0's
source. By that source, those apps forget everything between launches when
started from Explorer. Fix and check these first, whatever happens to Simple.

## The work, one pull request each

### 1. Make every Windows app behave (framework)

- **Home**: fall back to `std::env::home_dir()` in `xdg()`, and in the other
  places that read `HOME` alone (`chat`, `mcp-servers`, `packages/source.rs`,
  `program.rs`, `socket.rs`, `panes.rs`, `terminal/sessions.rs`). Keep
  `~/.config/moonframe` on Windows: the docs, skills and agent briefs all name it.
- **No console**: build the app as a GUI program, attaching to the parent's
  console when there is one. Shells don't wait for GUI programs, so ship a tiny
  console program beside it for `--check` and the other commands.
- **Icon and version**: write the app's own icon, name and version into its
  executable in `bundle-app.sh`, before signing. Use the icon in the installer.
- **Child programs** open no console window (`CREATE_NO_WINDOW`). Audit each
  `Command::new` Simple reaches.

### 2. Chats over a named pipe

- The transport is `private_endpoint` in Sheprd's `sheprd-client`, already in
  the lockfile: a socket on Unix, a named pipe on Windows. It both connects and
  listens, and refuses a pipe another user owns. It sits below both
  `moonframe-chat` and `moonframe-providers`, so step 3 uses it too, and
  neither crate has to depend on the other for it.
- `moonframe-chat/src/connection.rs` keeps only what a chat adds: writing from
  a thread of its own, and closing. `link.rs` and `Chat::writer` use it and
  lose their `cfg(unix)`.
- On Windows its idle read peeks up to every 25 ms, on a background thread that
  draws nothing. Overlapped reads, which sleep until data comes, belong in
  `sheprd-client`, where Sheprd gains them as well.
- Pick the endpoint before starting the program, on every system. Keep the
  `lsof` search on Unix only for a Sheprd too old to take one.
- `Process::of` reads the start time from Windows, not `ps`, so a reused
  process id is never ended. `alive` asks for the pipe without opening it.
- Run `sheprd-acp.exe` from a copy in the user's state folder, named by its
  hash, so updating never meets a locked file. Remove copies no chat uses.
- Turn on `own` (what an agent may do without asking) with Windows tests before
  anything else trusts it: drive letter case, `\\?\`, UNC paths, junctions,
  short names, and `file.txt:x.luau` streams. When unsure, it asks.

### 3. The agent's tools

- `mcp/socket.rs` in `moonframe-providers` listens with
  `private_endpoint::Listener` instead of `UnixListener`, and the app's own MCP
  program connects with its `Connection`. That brings back `look`, `act`,
  `run`, diagrams and edits.
- Test it from both ends on Windows: a call answered, several at once, and a
  name already taken refused.
- Write the check command with forward slashes and no `\\?\`, and test it in
  Git Bash, PowerShell and `cmd`.
- `add_mcp_server` and the plug button find Sheprd's `sheprd.exe`.

### 4. Simple's window

- Take the window buttons out of `title-bar` into a `window-controls`
  component, and use it in Simple. Give the host the minimize, maximize and
  close areas too, so Windows 11 shows Snap Layouts. This also covers Linux
  without system decorations.
- Check that the app menu (Plugins…, About, Check for Updates) can be reached;
  if not, add a menu button to the bar.
- Show `Ctrl+N`, not `⌘N`, in tooltips. They are written in by hand today.
- The project window's shell: PowerShell when there, else `cmd`.
- Location: Windows' own location service behind `user_location`. Until it is
  allowed, give the agent the time zone from the app, as `readlink
  /etc/localtime` does not exist there.
- First run: say plainly when there is no agent, or no Git, and how to get it.

### 5. Package and release

- `sheprd-acp.sh`, `bundle-app.sh` and `package-apps.sh` carry the Windows
  program and run it, as on macOS and Linux. Ask Sheprd for a
  `sheprd-acp-<v>-windows.zip`: today it is 34 MB inside a 237 MB zip.
- **Uninstalling ends this app's chats.** They outlive the app on purpose, and
  the installer has no step for them. Add `--end-chats` to the app: it reads its
  own saved chats and the one started ahead, ends each program still the one it
  started (its pipe is there, or its start time matches) with the agent under it, waits until they
  are gone, and removes the copies of `sheprd-acp.exe`. The uninstaller runs it
  before deleting files (`[UninstallRun]`). Chats of other apps and of Sheprd
  are left alone, and so are the saved conversations. An update doesn't run it:
  chats go on through one.
- Remove `windows = false`. **Only this line ships it, so it goes last.**
- Correct `website/apps.json`, Simple's README and `docs/releasing.md`.
- Publish to winget, the counterpart of the Homebrew cask.

## Order

1 stands alone and helps every app, so it goes first. 2 is under way in #634. 3
shares its transport but not its code, so it can follow or go beside it. 4 can
be done beside 2. 5 is last, and ending chats on uninstall needs 2. Open pull
requests #623 and #629 edit `moonframe-chat/src/lib.rs`, `own.rs` and Simple's
`main.luau`: put new code in new files, and rebase on them if they land first.

Don't hold 1.11.0 for this. Simple can come to Windows in the next release.

## Done when

In CI, on `windows-2025`:

- The chat tests run on Windows, against the pinned `sheprd-acp.exe` playing a
  recorded chat (`mockup --headless`): start, prompt, answer, cancel, drop and
  reattach, resume, end.
- The installer's uninstall, run silently with a chat going, ends that chat's
  program and agent and leaves another app's running.
- The packaged app starts with `HOME` unset, keeps its state over two launches,
  and has the right subsystem, icon and version.

By hand, from the signed installer, on a real Windows 11 machine without
Moonframe or Sheprd:

- Install, open from Start: one window, right icon, no console, no admin prompt.
- Claude Code answers, asks before a command, builds a window and changes it.
- The trip map, the project window with its editor and shell, export, a tab.
- Quit mid-answer and reopen: the chat is still there and went on.
- Update with a chat running: it goes on. Then uninstall: nothing left running.
- 100%, 150% and mixed-scale displays, light and dark, snapping, an IME.
- Frame times while an answer streams, against 8.33 ms, and no frames when idle.

## Left for later

- **ARM64.** The x64 build runs there emulated, and the installer allows it. A
  native build needs a runner and a second target in the release.
- **Microsoft Store**, and WSL projects.

## Open questions

1. Which Windows 11 machine do we test on? Sheprd's VMs here are macOS, and CI
   can't show how it feels or sign in to an agent.
2. Is x64 first, ARM64 later, all right?
