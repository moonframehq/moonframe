# Folder Browser

Browse folders in columns, a list or a grid with live file previews, ready for
any chat's window in [Simple](../../../apps/simple). Say "open my downloads" and
the window opens that folder without exposing its contents to the agent.

On Linux and macOS, you can create folders, rename items and undo the last
rename within the folder you opened. Review and confirm each change.
Other platforms are read-only.

It comes with Simple, turned on. Turn it off in **Settings… → Plugins** and its
`folder-window` component, `folders` provider, and agent brief are gone.

- `mods/folder-browser`: guarded mod that reads folders through `provider:folders`
  and tells new chats how to place `folder-window`.
- `components/folder-window.luau`: the component agent-built windows mount.
- `providers/folders`: starts the native `folders` provider built into Moonframe
  (`crates/moonframe/src/natives/folders.rs`).
