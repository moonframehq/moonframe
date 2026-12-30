# Window Manager

Open **Settings → Plugins**, enable **Window Manager** and choose it in
[Simple](../../../apps/simple)'s activity bar. To try the package from a checkout,
run `moonframe --profile simple mod link examples/plugins/window-manager`.

## Find a window

- Search by title, window number, group name or chat status. Enter several
  words to require all of them. In the search field use ↑ and ↓ to choose,
  Enter to open, and Escape to clear the search.
- Narrow the list with **Saved**, **Apps** or **Chats**. Clicking a heading
  folds that section. Search also checks the folded sections.
- Click a saved window or app to open it. Simple provides the way back.
  For an app made by a local window chat, the speech bubble opens that
  conversation. **Chats** also includes remote window chats. Use the
  history button for **Earlier Chats**, including worktrees and older chats.
- Click a pin to move an item to the front of its group. The pin above the
  list filters to pinned items. Click a folder to assign a group. Use the
  same name on other rows to collect windows, apps and chats together.
  Clear the name and choose **Ungroup** to return an item to its section.
  Pins, group assignments and folded sections use the activity's saved state.
  They leave the activity bar and chat folders alone.

The footer shows the current Simple window's size when available. Its buttons
ask the desktop host to create a new Simple window, minimize, maximize or
restore, and toggle full screen. Rune offers minimize and maximize. The
controls are hidden on SwiftUI. The host and operating system decide how to
apply these commands.

## Integration and privacy

`window-manager` is a guarded activity with no permissions, provider, timer
or agent tools. It uses the public chat list and loaded mod metadata.
It never requests chat bodies, tool output, saved state or window previews.
Search and group drafts stay out of saved state. Only a user action asks
the shell to navigate.

- `simple/go` asks the shell to check and open an app or saved UI. The shell
  ignores missing targets. Opening a saved UI this way leaves the new
  conversation beside it waiting for the person to send a message.
- `simple/open` uses the sequence from `simple/chats` and a shell-owned
  chat's ID and window number. Simple opens it with `wake = false`.
  The manager never associates a saved UI with a chat by title.
- While Window Manager is open, Simple supplies saved UI names and IDs in
  `props.saved_uis` and visible activity titles and IDs in `props.apps`.
  Saved contents and bar preferences stay in the shell. On older shells
  the fallback uses loaded tab titles and can miss a kept app or list a
  hidden one. The shell still decides which targets it can open.

There is no system window inventory here. The native desktop session provider
belongs to a host-selected mod and manages that mod's documents. The activity
doesn't open files, run programs or change other applications' windows.

## Tests

The [shell tests](../../../crates/moonframe-core/src/tests/simple_window_manager.rs)
use an in-memory store and fixture chats. The optional release benchmark times
search edits with 200 chats and a virtual list showing one screen of rows.

```sh
just test-plugins window-manager
cargo test --locked -p moonframe-core --lib -- simple_window_manager --test-threads=2
cargo test --release --locked -p moonframe-core --lib -- simple_window_manager::window_search_cost --ignored --nocapture
```
