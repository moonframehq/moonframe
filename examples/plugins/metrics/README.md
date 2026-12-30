# Metrics

Simple's own numbers over the last 24 hours, 7 days or 30 days. An app in
[Simple](../../../apps/simple)'s activity bar, **off until you turn it on** in
**Settings… → Plugins**.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/metrics
```

- **New tokens** is what the models read for the first time or wrote, by agent.
  What they read again from the cache is apart: it is most of the total, and
  costs far less. The price is what an API key would pay; a plan does not bill
  this way.
- **Memory** is Simple, its chats' agents, and the helpers it runs. Shaded
  parts are when Simple was closed, the computer slept, or the plugin was off.
- **Turns** are your messages to a chat, each with all its agent did for it.
- **Most used actions** are clicks, keys, menus and palette commands, by name.

## What it counts

- Chats of Simple on this computer, with Claude Code, Codex or Pi. Other agents
  keep no counts it can read, and a chat on another computer has its log there.
- The agents a Claude chat starts count too. Those Codex starts do not.
- A chat you began elsewhere and carried on in Simple counts from then on.
- Memory that processes share counts for each, so the sum is a little high.
- Actions come from the activity log. Where that is off, the list is empty.

## What it reads and keeps

Turned off, it reads and measures nothing. Turned on, it looks at the memory
every five minutes, and reads the agents' logs only while its page is on screen.
It keeps two months of memory sums and the ids of your chats in
`metrics-simple.sqlite`, in Moonframe's state folder on this computer: no
title, folder or word of a chat. Nothing is sent anywhere, and no other plugin
may ask for it (`readers` in `providers/metrics`).
