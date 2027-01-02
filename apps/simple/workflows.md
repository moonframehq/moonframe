# Workflows

On macOS or Linux, open **View → Workflows**, or choose **Save as Workflow**
in a chat’s Share menu. The draft starts with your latest plain prompt
without attachments, hidden context or replies. Edit it before saving.
Workflows survive deleting the original chat.

Use `{{project}}` for a required input and `{{days=7}}` for a default. The
library can remember an agent, model ID, required connections and a saved UI.
**Review run** shows the expanded prompt. **Run in new chat** uses a copy of
the latest linked UI and its saved state. Missing connections block launch.
The usual permission requests still apply. Model choices are preferences
in chat and the agent can change them.

**Schedule** opens the Schedules form with a copy of the prompt. Choose a
chat and timing, then save. The selected chat supplies its own agent, tools
and UI. Later edits to a workflow don't change existing schedules. See
[Schedules](../../docs/scheduler.md) for delivery and expiration limits.

**Share** previews portable JSON. Check the instructions, defaults, connection
names and model IDs for private information before copying. The local UI link,
chat history and run inputs stay out of the JSON. **Import** opens an editor
for review. Saving creates a separate workflow and runs nothing. You can
also choose **Attach a workflow** when sharing a saved UI. The recipient
can review and import it separately, then link their own saved UI.

## Headless runs

Use `moonframe workflow` with a chat-enabled build, or build the standalone
command with `cargo build --locked -p moonframe-chat --bin moonframe-workflow`.
Both use the Simple profile's library. For the standalone command, replace
`moonframe workflow` with `target/debug/moonframe-workflow`. Try this as `report.json`.

```json
{
  "version": 1,
  "title": "Project report",
  "instructions": "Summarize {{project}} for {{audience=the team}}.",
  "agent": "codex",
  "fields": ["summary", "next_steps"],
  "retries": 1
}
```

```sh
moonframe workflow list
moonframe workflow show ID
moonframe workflow validate report.json
moonframe workflow run --file report.json --param project=Simple --dry-run
moonframe workflow run ID --param project=Simple --timeout 120
```

Use `--agent` and `--model` to override preferences. Actual runs need a local
agent and `sheprd-acp` with guarded prompts. For a locally configured Goose,
use `--agent goose` to launch Simple’s fixed `goose acp` command in approval
mode. The agent runs in the current directory with its own tools and
permissions. Review untrusted instructions first. A model mismatch, permission
prompt or connection failure stops the run.
Workflows requiring Simple connections (`account:id` or `mcp:name`) or a
linked UI must run in Simple.

The CLI prints one JSON value with `ok`, `attempts` and `output` or `error`.
Errors exit nonzero. Checks require nonempty text or a JSON object with the
listed non-null fields. Only the CLI enforces checks. It can request a corrected
answer up to three times (`--retries`, default zero) under one deadline
(180 seconds by default, maximum 900). A timeout or lost connection never
triggers a retry. Stopping a run cannot undo earlier tool actions.
