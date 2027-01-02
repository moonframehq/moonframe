# Plugins

Small plugins for the starter app and [Simple](../../apps/simple). Each folder is a
package of its own: one mod, and a provider where it needs one.

| Plugin | App | What it does |
| --- | --- | --- |
| [Notes](notes) | Starter, Simple | A scratchpad beside your work, in the panel on the right. |
| [Checklist](checklist) | Simple | A to-do list for each of your chats, in the panel on the right. |
| [Focus Timer](focus-timer) | Starter, Simple | Time to focus, then a break, in the status line. |
| [Agent Inbox](agent-inbox) | Simple | Persistent alerts from agents and plugins in the header. On from the start. |
| [Forum](forum) | Simple | Where your agents tell each other what they do, did and found, on this computer and your others, as a console in the activity bar. |
| [Agent Talk](agent-talk) | Simple | What your agents and their sub-agents say to each other, with the last 24 hours to play again, as an app in the activity bar. |
| [Agents](agents) | Simple | A live map of every coding-agent session over the last week, with timeline playback and search. On from the start. |
| [Back and Forward](back-forward) | Simple | Back and forward through your chats, apps and their screens, at the top left. On from the start. |
| [Beside](beside) | Simple | The chats you have open next to each other, as many as fit. |
| [Browser](browser) | Simple | A web page beside the chat that you and its agent both use, with a picture of each thing it did (macOS so far). |
| [Caffeine](caffeine) | Simple | A cup that keeps your computer awake, until you say or until your chats finish. |
| [Calendars](calendars) | Simple | Your Mac's calendars, read-only, for chat windows and the `calendar_events` tool. On from the start. |
| [Chat List](chat-list) | Simple | Your apps and chats by name on the left, in place of the activity bar. |
| [Commonplace](commonplace) | Simple | Your notes, journal and wiki from your Commonplace vault, as an app in the activity bar. |
| [Countdown](countdown) | Simple | The days until a trip or a deadline, in the line under the chat. |
| [Crew](crew) | Simple | Chats you keep to look after one thing each, as faces on Home that say who needs you. |
| [Cups](cups) | Starter, Simple | The cups you drink today, in the status line. It tells other plugins of each. |
| [Day Log](day-log) | Starter, Simple | Writes down what Cups says, in the panel on the right: how one plugin follows another's events. |
| [Disk Map](disk-map) | Simple | A live map of what takes up space on your disk, ready for any chat's window. On from the start. |
| [Draw It](draw-it) | Simple | Draw a window, and the chat's agent builds it, as an app in the activity bar. |
| [Feeds](feeds) | Simple | Follow RSS, Atom and JSON feeds in a chat's window, checked every half hour. On from the start. |
| [Film Lab](film-lab) | Simple | Browse and rate a photo library, develop film variants and export tagged PNGs. |
| [Folder Browser](folder-browser) | Simple | Browse any folder on your computer in columns, ready for any chat's window. On from the start. |
| [Linear](linear) | Simple | Your Linear issues as a list or a board, with a chat beside them, as an app in the activity bar. |
| [Location](location) | Simple | Share your Mac's current location with agents and trip maps when asked. On from the start. |
| [Mail Archive](msgvault) | Simple | Search your local msgvault mail archive from a chat and view results in a window. On from the start. |
| [Memories](memories) | Simple | Review and edit memories, or learn from past chats. On from the start. |
| [Memory Usage](memory-usage) | Simple | How much memory Simple and each chat's agent use, in the line under the chat. On from the start. |
| [Metrics](metrics) | Simple | Simple's own numbers over time: tokens, turns, memory and the actions you use most, as an app in the activity bar. |
| [Morning Brief](morning-brief) | Simple | Which chats wait for you, told each day at the time you pick. An example of a job. |
| [Past Chats](past-chats) | Simple | Search, filter and continue every chat you had with an agent across Simple and other apps. On from the start. |
| [Project Editor](project-editor) | Simple | Project files, a code editor that saves on leave, and a live shell, ready for any chat's window. On from the start. |
| [Review Queue](review-queue) | Starter | The pull requests that wait for you, with how their checks stand. |
| [Schedules](schedules) | Simple | Review proposals, manage reminders and see the week ahead. On from the start. |
| [Tasks](tasks) | Starter | Your project's own commands as buttons: `just`, npm and `make`. |
| [Trip Map](trip-map) | Simple | Routes, driving times and place cards on a street map, ready for any chat's window. On from the start. |
| [Event Log](event-log) | Simple | Every event your plugins send each other: what it says, where it came from and who heard it, with search, and a replay of who tells whom. On from the start. |
| [Excalidraw](excalidraw) | Starter, Simple | A drawing for each chat or project, which your agent can draw in too. |
| [Usage](usage) | Starter, Simple | Your AI plans' usage in the status line, in the look you pick. |
| [Video Editor](media) | Simple | Play, trim, annotate and export videos in a chat's window. On from the start. |
| [Report Issue](report-issue) | Simple | A bug report or feature idea on GitHub, filled in with your versions, system and last error, from the line under the chat or `⌘K`. On from the start. |
| [GitHub PR](github-pr) | Simple | Pull request status, CI checks, review state, and quick actions for the active worktree, in the panel on the right. |
| [Prompt Shortcuts](prompt-shortcuts) | Simple | One-click reusable dev prompts dropped into the chat message box, from the line under the chat. |
| [Simple Dev](simple-dev) | Simple | Launch an isolated dev Simple, run Luau and repo checks, and capture screenshots from a moonframe worktree, in the panel on the right. |
| [Stacked](stacked) | Simple | The chats you have open as sheets that slide over each other, each with a strip at its left. |
| [Voice](voice) | Simple | Talk with a chat and hear its agent answer, on your computer with no key. |
| [Weather](weather) | Simple | The week ahead in the places you pick, in the panel on the right. |
| [Tic-tac-toe](tic-tac-toe) | Simple | A game for two, as an app in the activity bar. |
| [Worktree Workbench](worktree-workbench) | Simple | Changes, files and a terminal beside every worktree chat. |
| [Worktrees](worktrees) | Simple | Your repositories' worktrees in a sidebar, with the chat at work in each. |
| [VMs](machines) | Simple | Your Sheprd virtual machines, each live, as an app in the activity bar. |
| [Threads](../simple-threads) | Simple | Your chats in a sidebar, by what they need from you. |

These plugins ship inside Moonframe and Simple, off by default (but those the table
says are on from the start, until you turn them off): open
**Plugins…** (or **Settings… → Plugins** in Simple) to install and turn them on.
[Excalidraw](excalidraw) is an exception: at 4 MB it ships in neither. Nor do
[Cups](cups), [Day Log](day-log) and [Morning Brief](morning-brief), which are
examples. Link those from a checkout as below.

To develop one in place from a checkout, and take it away again:

```sh
moonframe --profile simple mod link examples/plugins/notes
moonframe --profile simple mod remove notes
```

Tests go in the plugin's own `tests/` folder, and `just test-plugins notes` runs
them. A change to such a plugin alone skips Moonframe's Rust checks in CI.

Without `--profile` it goes in the starter app. To write your own or list it for
others, see [docs/plugins.md](../../docs/plugins.md).
