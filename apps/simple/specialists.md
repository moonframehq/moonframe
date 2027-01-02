# Skills and specialists

Open the book in a new local chat. Search by name, description or source.
Select an item to read it. **Add to draft** keeps your existing text. You
can edit the result before sending. Nothing runs when you browse the library.

A skill adds a reference to its `SKILL.md`. The selected agent needs access to
that file and any resources it references. A specialist adds its Markdown
instructions. **Apply and add to draft** also selects the preferred agent
and model for this draft when available. Otherwise you can add the
instructions alone.

## Create a specialist

Choose **New specialist**, give it a name and instructions, then **Save**.
The file ID comes from the name. You can change it before saving.
Use an installed agent ID and, optionally, a model ID offered by that agent.
Leave both blank to keep the current selection.

Simple stores each entry in the profile's `specialists` directory. For example,
`reviewer.md` might contain the following.

```markdown
---
name: "Release reviewer"
description: "Find release blockers"
agent: "codex"
---

Read the proposed changes and identify user-visible risks.
For each risk, give a reproduction step and a suggested regression test.
```

Only Simple's own entries have **Edit** and **Delete**. Refresh the library
after editing files elsewhere. Existing conversations keep any text you sent.

## Discovery

Simple reads skill folders directly under `~/.agents/skills`,
`~/.claude/skills`, `~/.codex/skills`, `~/.config/agents/skills`,
`~/.config/goose/skills` and `~/.goose/skills`. It also reads specialist
Markdown files in `~/.agents/agents`, `~/.claude/agents`,
`~/.config/goose/agents` and `~/.goose/agents`. It reads up to 512 entries,
each up to 64 KiB. Project files are outside this search.

Review external instructions before sending them. Simple reads the name,
description, agent and model from YAML front matter. Other fields, including
tool permissions, have no effect. Sending a draft shares its text with the
agent you choose.
