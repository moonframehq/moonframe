# Disk Map

A live map of what takes up space on your computer, ready for any chat's window
in [Simple](../../../apps/simple). Ask "what's taking the most space on this
computer?" and the window measures your disk as boxes sized by what they hold,
pointing out caches and build output without deleting anything.

It comes with Simple, turned on. Turn it off in **Settings… → Plugins** and its
`disk-window` component, `diskmap` provider, and agent brief are gone.

- `mods/disk-map`: guarded mod that receives measurements from `provider:diskmap`
  and tells new chats how to place `disk-window`.
- `components/disk-window.luau` & `components/disk-boxes.luau`: the component
  agent-built windows mount.
- `providers/diskmap`: starts the native `diskmap` provider built into Moonframe
  (`crates/moonframe-diskmap`).
