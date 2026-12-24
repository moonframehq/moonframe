# Plugins

Small plugins for the starter app and [Simple](../simple). Each folder is a
package of its own: one mod, and a provider where it needs one.

| Plugin | App | What it does |
| --- | --- | --- |
| [Notes](notes) | Starter, Simple | A scratchpad beside your work, in the panel on the right. |
| [Checklist](checklist) | Simple | A to-do list for each of your chats, in the panel on the right. |
| [Focus Timer](focus-timer) | Starter, Simple | Time to focus, then a break, in the status line. |
| [Countdown](countdown) | Simple | The days until a trip or a deadline, in the line under the chat. |
| [Review Queue](review-queue) | Starter | The pull requests that wait for you, with how their checks stand. |
| [Tasks](tasks) | Starter | Your project's own commands as buttons: `just`, npm and `make`. |
| [Weather](weather) | Simple | The week ahead in the places you pick, in the panel on the right. |
| [Tic-tac-toe](tic-tac-toe) | Simple | A game for two, as an app in the activity bar. |
| [Threads](../simple-threads) | Simple | Your chats in a sidebar, by what they need from you. |

Try one from a checkout, and take it away again:

```sh
moonframe --profile simple mod link examples/plugins/notes
moonframe --profile simple mod remove notes
```

Without `--profile` it goes in the starter app. To write your own or list it for
others, see [docs/plugins.md](../../docs/plugins.md).
