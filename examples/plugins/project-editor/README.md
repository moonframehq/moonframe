# Project Editor

A project's file tree, code editor (saving automatically as you leave a file),
and live terminal shell, ready for any chat's window in
[Simple](../../../apps/simple) via `project-window`.

It comes with Simple, turned on. Turn it off in **Settings… → Plugins** and its
`project-editor` mod, `project-window` component, and agent brief are gone.

- `mods/project-editor`: guarded mod that saves edits through `provider:projects`
  and tells new chats how to place `project-window`.
- `components/project-window.luau`: the component agent-built windows mount.
