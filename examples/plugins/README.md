# Plugins

Small plugins for the starter app and [Simple](../../apps/simple). Each folder is a
package of its own: one mod, and a provider where it needs one.

| Plugin | App | What it does |
| --- | --- | --- |
| [Notes](notes) | Starter, Simple | A scratchpad beside your work, in the panel on the right. |
| [Checklist](checklist) | Simple | A to-do list for each of your chats, in the panel on the right. |
| [Focus Timer](focus-timer) | Starter, Simple | Time to focus, then a break, in the status line. |
| [Agent Talk](agent-talk) | Simple | What your agents and their sub-agents say to each other, with the last 24 hours to play again, as an app in the activity bar. |
| [Caffeine](caffeine) | Simple | A cup that keeps your computer awake, until you say or until your chats finish. |
| [Beside](beside) | Simple | The chats you have open next to each other, as many as fit. |
| [Chat List](chat-list) | Simple | Your apps and chats by name on the left, in place of the activity bar. |
| [Commonplace](commonplace) | Simple | Your notes, journal and wiki from your Commonplace vault, as an app in the activity bar. |
| [Countdown](countdown) | Simple | The days until a trip or a deadline, in the line under the chat. |
| [Crew](crew) | Simple | Chats you keep to look after one thing each, as faces on Home that say who needs you. |
| [Cups](cups) | Starter, Simple | The cups you drink today, in the status line. It tells other plugins of each. |
| [Day Log](day-log) | Starter, Simple | Writes down what Cups says, in the panel on the right: how one plugin follows another's events. |
| [Draw It](draw-it) | Simple | Draw a window, and the chat's agent builds it, as an app in the activity bar. |
| [Linear](linear) | Simple | Your Linear issues as a list or a board, with a chat beside them, as an app in the activity bar. |
| [Memories](memories) | Simple | What you and your agents asked to remember, behind a brain in the header. On from the start. |
| [Memory Usage](memory-usage) | Simple | How much memory Simple and each chat's agent use, in the line under the chat. On from the start. |
| [Morning Brief](morning-brief) | Simple | Which chats wait for you, told each day at the time you pick. An example of a job. |
| [Review Queue](review-queue) | Starter | The pull requests that wait for you, with how their checks stand. |
| [Tasks](tasks) | Starter | Your project's own commands as buttons: `just`, npm and `make`. |
| [Excalidraw](excalidraw) | Starter, Simple | A drawing for each chat or project, which your agent can draw in too. |
| [Usage](usage) | Starter, Simple | Your AI plans' usage in the status line, in the look you pick. |
| [Report Issue](report-issue) | Simple | A bug report on GitHub, filled in with your versions, system and last error, from the line under the chat. On from the start. |
| [Stacked](stacked) | Simple | The chats you have open as sheets that slide over each other, each with a strip at its left. |
| [Voice](voice) | Simple | Talk with a chat and hear its agent answer, on your computer with no key. |
| [Weather](weather) | Simple | The week ahead in the places you pick, in the panel on the right. |
| [Tic-tac-toe](tic-tac-toe) | Simple | A game for two, as an app in the activity bar. |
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
