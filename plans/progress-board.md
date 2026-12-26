# A progress board helpers update themselves

Status (2026-12-25): a plan, nothing built. Needs #698 (`moonframe-boards`).
The looks: `design/progress-board/mockups.luau`.

When a chat's agent starts several helpers, you see what each is at, what
waits on you, and who has gone quiet. Each helper writes its own card, so the
chat's agent need not relay it. The agent opens a board when it is of use and
can restyle it: it is a component, not a fixed workflow.

## Can sub-agents write to a board?

**Yes, but #698 can't tell them apart.** Tried with Claude Code 2.1.356: a chat's
agent and two sub-agents called one tool of a logging MCP server. All three calls
arrived, from one server process, with nothing in the arguments saying who called.

In `moonframe-boards`, read and not run:

- **One author.** `agents.rs` takes the author from the window's pass, so all of a
  chat's helpers are `simple/window-N`.
- **No refusal between them.** `Board::unseen` refuses a write only over someone
  *else's*. Two helpers that set one field overwrite each other silently,
  whatever `seen` says.
- **Undo is shared.** `board_undo` in one helper can take back another's change.
- **Diagrams only.** `board_open` always makes a `diagram`. The store and the
  changes work for any kind; the checks for a diagram are in `diagram.rs`.
- **No question asked.** `own.rs` already lets the board tools through by name; a
  new tool needs a line there.

**They can be told apart.** Claude sends `_meta["claudecode/toolUseId"]` with each
call. That id was the tool call's own in Claude's output, whose
`parent_tool_use_id` named the sub-agent. Sheprd's chat protocol has both, as
`Tool.call_id` and `Tool.parent`, and the sub-agent itself as an `Activity`. Not
tried through a running Simple, nor with Codex or other agents.

## Decisions proposed

| Question | Proposal |
| --- | --- |
| Look | Picked: B and D (mockup E). D sits over the message box, in place of the helper count. Its panel button, or a job in it, opens B in a side tab, and D folds to one line while B shows. Questions are answered in B. |
| Tools | Two of their own, not `board_change`: a helper should not deal with revisions and operations. |
| Who owns a card | The first helper to write it, by its parent call. Without one (another agent, or the call not seen yet), the card's id alone decides, and it shows no link to a helper. |
| "Done" | Two states. A helper's is `said`; only the chat's agent can set `checked`. Without a known caller neither is enforced, so it stays `said`. |
| Quiet | Worked out by the app from the last write: "No word for 34 min" after 30. A helper that ended with steps left says "Stopped" at once. |
| Kept | With the chat, as its other boards. |

## Tools

```text
progress_open   { title, jobs: [ { id, title, steps: [ { id, text } ] } ] }  -> board
progress_report { board, job, step?, state?: now | said | checked, line?, add_steps? }
```

The chat's agent opens the board, then gives each helper the board, its job id and
one sentence: report as a step starts or ends, and when something goes wrong.
Items are `job { title, line, at }` and `step { job, text, state }`; the app writes
`at`, never the agent.

## Steps

| | What | Done when |
| --- | --- | --- |
| 1 | Who calls: pass `_meta`'s tool id from `moonframe mcp boards` to the app, and find its `parent` in the chat. An author becomes chat + helper, for refusals and undo too. | Two sub-agents in a real Simple chat set one field; the second is refused. The chat's own undo leaves theirs. |
| 2 | `progress.rs` beside `diagram.rs`: the kind, its checks and the two tools | Four helpers report at once and no write is lost. Only the chat's agent can set `checked`. |
| 3 | `progress-board` in its two forms (B and D), and a few lines in Simple's brief | "Do these three things at once" opens the board unasked, and each card moves by itself. |
| 4 | Needs you: a helper's question on its card, in `asks-bar` and on Home | You answer on the card and that helper goes on. |

Step 1 is worth having for diagrams too, and could go into #698 or right after it.

Step 4 is the uncertain one. `mcp/stdio.rs` answers one call at a time, and a chat's
helpers share that process, so a call that waits would hold up all their reports:
it has to answer out of order first. A window can't write in a chat, so the shell has to
draw the buttons. The helper's call would wait for the answer, as `Access::enter`
does for a board; how long Claude lets a tool call wait must be tried first. If too
short, the helper ends with its question and the chat's agent starts it again.

## Speed

- A report redraws the board only, and nothing while it is hidden.
- Ages need a clock: one wake a minute, only while the board is on screen and a
  job is unfinished.
- Finding a call's parent happens off the main thread.
- Measure before and after: frames with four helpers reporting once a second.

## Open questions

1. Does the call reach the app before the chat hears of it? Then the parent is
   looked up again when the chat catches up.
2. #698's plan has helpers as chats of their own (its step 4). They would have an
   author each already, and use the same board.
