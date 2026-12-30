# Agent Desk

Agent Desk is an activity in [Simple](../../../apps/simple). Use it to find a
conversation that needs a reply, check a build in another worktree, or pick up
an earlier task.

Enable **Agent Desk** in **Settings → Plugins** when bundled. To try it from
a checkout, run `moonframe --profile simple mod link examples/plugins/agent-desk`
and open **Agent Desk** in the activity bar.

## Working with sessions

- **Project** groups linked checkouts under their repository. The branch is
  on each row. A folder outside the project index has its own group. Simple
  windows and remote windows have separate groups.
- **Status** puts questions and permission requests first, followed by failures,
  work in progress, unread completions, idle sessions and ended sessions.
  Click a heading to fold the group. Search also looks inside folded groups.
- Search for a title, agent, project, path, branch, status or latest pull
  request. Combine search with the status menu and the star for favorites.
- Select the title for the full folder, latest pull request and running tools
  when available. **New chat here** opens a blank composer in a recognized
  checkout. Simple waits for you to send the first message.
- **Review**, **Open** and **Continue** return to that conversation in Simple.
  Answer questions, approve tools or resume an ended agent in the chat itself.
  The history button opens **Earlier Chats** for sessions outside the loaded
  list.
- **Chat beside** opens the desk's own conversation. **Draft beside** puts
  the selected session's title, location label, agent and status into that
  conversation as an editable draft. You decide what to send. Use the row's
  action to talk to the original agent.

## Access and integration

The guarded activity mod is `agent-desk`. Open it from another Simple window
with `{ to = "topic:simple/go", msg = { app = "agent-desk" } }`.

The desk reads the shell-owned sessions in `app.chat.chats` and the worktrees
in `app.projects.projects`. It omits Simple's internal profile jobs. It uses
`simple/chats` and `simple/open` for navigation, and the shell's one-use
`props.chat_key` with `simple/app-chat` and `simple/app-chat-shown` for the panel.
The plugin has no provider, agent tools, background timer or direct chat commands.

The optional **Read your chats** permission (`chats.read`) grants access to
conversation contents. The desk uses it to show running tool titles and
background activity labels for the selected session. These can include command
names or arguments. They stay out of drafts, topics and saved plugin state.
The provider may omit older tool groups. The desk never fetches missing rows,
shows transcripts or copies tool output. With access off, session browsing,
navigation and the side chat still work.

## Tests

From the repository root, run the package tests, the shell interaction tests
and the optional timing with 100 sessions.

```sh
just test-plugins agent-desk
cargo test --locked -p moonframe-core --lib simple_agent_desk::
cargo test --release --locked -p moonframe-core --lib simple_agent_desk::streaming_and_filtering_cost -- --ignored --nocapture
```

The [interaction tests](../../../crates/moonframe-core/src/tests/simple_agent_desk.rs)
mount the real Simple shell with in-memory provider data. They follow clicks
through the list, inspector and shell composer without starting a process.
