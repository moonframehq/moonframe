# Agent Talk

What your agents, their sub-agents and you say to each other, with the last 24
hours to play again. An app in [Simple](../../../apps/simple)'s activity bar.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/agent-talk
```

- The table has every prompt, reply, task, answer, question and message, the
  chats that start or report to another, what is stopped or refused, and the
  boards, memory and locks agents share. The newest is on top.
- Beside it is the chat that spoke last, as a sequence: a line for each agent,
  an arrow for each message. Click a message to keep its chat there and read it
  in full; click it again, or press Escape, to let go.
- The buttons on top hide a kind. **Only between agents** leaves out what you
  say to a chat and what it answers you.
- Press play to see the day again, drag along it, or step from message to
  message with the arrow keys. Quiet hours pass in a moment.
- Things done again and again are one row: "Started 12 chats".
- Codex encrypts what its agents tell each other. Those rows say who spoke to
  whom and when, with a lock instead of the words.

It reads the logs Claude Code and Codex keep on this computer, only while it is
on screen. Nothing is copied, sent or saved. Only Agent Talk and
[Agents](../agents) can request this data. Both plugins ship the same
[`runs` provider configuration](providers/runs/provider.toml), so either
can run on its own.
