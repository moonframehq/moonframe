# Linear

Your [Linear](https://linear.app) issues, as an app in
[Simple](../../../apps/simple)'s activity bar.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/linear
```

Press **Connect Linear** and paste a personal key (Linear, Settings, Security &
access). The key stays with Simple, in the Keychain; this plugin never sees it.

- **List** and **Board**, with a switch between them. The list has a line for
  each issue, by status, and changes several at once. On the board you drag a
  card to another status.
- Status, priority, assignee, labels, project, cycle, estimate and due date
  change where they show. A change shows at once, and goes back if Linear
  refuses it.
- A click opens an issue: its description, sub-issues, comments and activity.
- **+** under a status, or **New issue**, writes one where it will land.
- The chat button opens a chat beside the issues. Its agent can read them and
  propose changes, listed over the issues until you press **Apply**.
- After a click in it: `J` and `K` or the arrows move, `Enter` opens, `X`
  selects, `C` writes a new issue, `Esc` goes back.

## What it may do

You allow it once to use your Linear account. After that, what you click in it is
changed without another question: Linear's fields, comments and new issues, and
nothing that deletes. Chats don't get that: one that changes Linear with your
account asks you each time, and `propose` here changes nothing by itself.

It shows a team's open issues and those finished in the last week, the latest 250
at most. They are read as you open it and when you press refresh, and are not
saved to disk.
