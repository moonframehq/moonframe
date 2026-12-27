# Automations that run by themselves

Status (2026-12-26): step 1 is built, the rest proposed. It extends
[scheduler.md](scheduler.md), mostly its step 6, "Standalone agent tasks".
The decisions are at the end.

The case to serve: "Every hour, collect what people say about Pi Roam, sort
it, and update my dashboard. At 9, tell me what is new." You approve it once.
It then runs for months, costs cents, mends its own scraper when a site
changes, and asks you only when it can't go on.

## What breaks today

Tried with `design/feedback-dashboard`: a collector for Hacker News and
GitHub, a small model that labels posts, and a Simple window. 149 real posts.

| Piece | Result |
| --- | --- |
| Collect, no model | Works for two sources. Reddit refuses scripts: 403 on its JSON search, 404 on the search feed. |
| Label 49 posts, small model | Works: 17 s, $0.004. |
| The window | Works. It loaded with 4,500 posts (1.5 MB of Luau) and with 10,000. |
| Hourly wakes | **Break on the first day**, see below. |
| Leaving it alone | **Can't**, see below. |

The scheduler was driven by a fake clock, with an hourly wake for 72 hours,
delivered oldest first with a try every 5 minutes, as a chat that is always
free and answers at once:

- Hours 1 to 10 ran on time. Then the cap of 10 wakes per chat and UTC day
  (`Store::authorize` in `crates/moonframe-scheduler/src/delivery.rs`)
  refused the rest of the day.
- What was refused stayed queued. At midnight UTC all ten wakes of day two
  went, within the hour, to day one's leftovers. Day three was the same. **No
  hourly run was on time again**: 31 ran in 72 hours, 18 expired.

From reading the code, not tried with a live agent:

- **A question stops everything.** A scheduled turn gets no automatic
  answers, not even for edits of its own window
  (`suppresses_approvals` in `crates/moonframe-chat/src/scheduler/turn.rs`),
  and a mode that never asks can't be scheduled (`identity`, same file). So a
  run that needs a shell command waits for a click. At its time limit the
  outcome is `unknown`, which holds every later run until you review it.
- **It ends after 30 days.** `clock::ttl` refuses a longer `expires_in`.
- **It is one conversation.** Each run adds its prompt, tools and answer to
  the same session.
- **Any run needs a model turn.** The actions are `reminder` and
  `source.latest`, so code can't check for news first.

## The shape

An **automation** is a schedule whose action is a script and whose agent is
called only when the script says so.

```text
clock ─▶ script (no model) ─┬─ nothing new ─▶ a line in the history
                            ├─ something new ─▶ agent, fresh session ─▶ window
                            └─ failed ────────▶ agent mends the script, once
                                                  └─ still failing ─▶ you
```

It has a folder of its own, `<profile>/automations/<id>/`:

| | |
| --- | --- |
| `run.py` | the script |
| `brief.md` | what each run's agent is told |
| `data/` | what it keeps between runs |

## 1. Limits that fit the job

- Replace the constant 10 with a budget in the plan, `limits.runs_per_day`,
  shown in the review. Default 10, so nothing changes for present schedules.
  At most 96, one every 15 minutes.
- Count script runs and agent runs apart. Only agent runs cost money.
- **One waiting run per schedule** (built). A newer run replaces an older one
  still waiting, where only the clock repeats it. Wakes on a change
  (`when: changed`) and runs asked for by hand each keep their turn: "CI
  failed" must not vanish because CI runs again.
- When the budget is spent, wait for the next day and say so in the history.
  Today, from reading the code, Simple tries a refused wake again each time
  its 30-second lease ends, until midnight UTC.
- Let a repeating automation have no end date. After 30 days without anyone
  opening its window or its results, pause it and ask.

Files: `delivery.rs`, `jobs.rs`, `clock.rs`, `catalog.json`, and a migration.

## 2. Approve what it can reach, not each step

Approving exact script bytes would be simplest, but then a mended script
needs you again, which defeats the purpose. So you approve a **boundary**, and
script and agent may do anything inside it:

- **Sites**: named hosts, such as `hn.algolia.com`. No others.
- **Files**: read and write its own folder; write its own window. Nothing else.
- **Accounts**: named ones, through `accounts`, which keeps the token. What
  changes something (posting to a channel) is a grant for that one target.
- **Spending**: agent runs a day, and the time limit of each.

Within it nothing asks. Outside it the request is refused at once, not left
waiting, and the run fails with "wanted to reach reddit.com". The review
offers **Allow this site**. More reach always needs a new approval.

The boundary has to be enforced by the system, not by asking the agent:

- Run the script in a sandbox: Seatbelt on macOS, bubblewrap on Linux. Its
  only network is a local proxy that knows the allowed hosts. No inherited
  environment, no home folder, limits on time, memory and output.
- The agent's own shell must run in that same sandbox. If its adapter can't
  promise that, the agent gets no shell: only the tools `run_script`,
  `edit_script` and `edit_window`, served by Simple. **Start with this one**: it
  is the same for each agent, and there is less to trust.

This reverses a line of scheduler.md: "Never run a path, arbitrary shell
string or mod supplied by a tool." The reason for it stands, so no script runs
outside the sandbox. If there is no sandbox, there are no scripts.

Fetched text can carry instructions. The worst they can do is what the
boundary allows: spoil this window, or send what is in this folder to an
allowed site. So a grant to post somewhere should be rare and clear.

## 3. The `script` action

- Input: the time it was due, a run ID, and `data/`.
- Its last line of output is the answer: `{"state": "unchanged"}`, or
  `{"state": "changed", "summary": "19 new posts", "items": [...]}`, at most
  32 KB. Anything else, or an exit code, is a failure.
- `unchanged` ends there: no model, a line in the history.
- `changed` starts the agent with the items, marked as untrusted data.
- **Failed** starts the agent once, with the error and the script. It may mend
  and rerun it, inside the boundary. A second failure in a row stops the
  repairs, notifies you and keeps the last good window.
- One failed source among several is `changed` with a `warnings` list, so
  Reddit being down doesn't lose Hacker News.
- The script can write the window's data itself: a run with nothing to judge
  needs no agent at all.

The daemon keeps the time. Who runs the script is a worker of its own, not the
daemon, so the daemon still never fetches or runs anything. In the first
version Simple starts that worker, so Simple has to be open.

## 4. A fresh session for each run

- A new delivery, `run_agent`: a new session, prompted with `brief.md` and the
  result, ended when its turn is. Simple already asks for ideas in a hidden
  chat like this (`apps/simple/components/simple-ideas.luau`).
- `wake_conversation` stays, for "wake this chat when CI finishes", where the
  conversation is the point.
- Nothing carries over but the folder. `brief.md` is written by the agent when
  the automation is made, and shown in the review. A run may not change it:
  otherwise fetched text could rewrite the orders of every later run.
- Each run may name its model: a small one to label, a larger one to mend.
- The chat that made it stays where you talk about it: "add Reddit" there
  edits the script. It gets one line per run that changed something.
- The history shows each run's result, time, and cost where the agent reports
  one, and opens its transcript.

## What you see

The review, once:

> **Pi Roam feedback** · every hour, and a summary at 9:00
> Can reach: hn.algolia.com, api.github.com
> Can change: its own folder and window
> Uses Claude Haiku when there are new posts, at most 24 times a day
> [Decline] [Approve]

Then Schedules shows "19 new posts · 20:00 · $0.004" for each run.

## Order of work

Each is a pull request of its own.

1. **One waiting run per schedule** (built). Test: the 72 hours above, with the
   default budget; every run that starts is the newest one due.
2. **Budget in the plan, no forced end.** Test: hourly for 72 hours runs 72
   times. An old database keeps its limits.
3. **`run_agent`** with no shell and no scripts: the morning summary. Test:
   ten runs, the tenth's prompt is no longer than the first's; two chats
   working meanwhile are not touched.
4. **Sandbox and worker**, with no agent in it. Test on macOS and Linux:
   other hosts, the home folder, the environment, a child process that
   outlives its parent, a redirect to a host not allowed, and a DNS name that
   leads to a local address are all refused.
5. **The `script` action** and its review card. Test: a quiet day uses no
   model.
6. **Mending.** Test: break the collector's address; the next run mends it.
   Break it for good; you hear once.
7. **The dashboard, for a week.** It passes when nobody touched it, each run
   was on time while Simple was open, and its cost is what the review said.

## Not in this plan

Running with Simple closed (`simple-host`, see the plan for Simple on a
phone), publishing to a link (`design/simple-publish`), a store for a window's
data, and accounts for X and Discord.

## Decided (2026-12-26)

1. **Scripts may run unattended**, only in the sandbox. This replaces the rule
   in scheduler.md against running a script a tool supplied.
2. **An agent mends its script without asking**, inside the approved boundary.
   The history shows the change, with **Undo**.
3. **A published page updates without a new preview** when its window changes.
   The first publish always shows one.

## To decide

**Who mends?** Proposed: the chat's own model, not the small one that labels.
