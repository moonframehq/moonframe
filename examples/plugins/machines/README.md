# VMs

Your [Sheprd](https://sheprd.dev) virtual machines as an app in Simple's
activity bar: each one listed with a live thumbnail, its state and who holds
it, and the one you pick large, where you can take control of it, start it or
suspend it.

```sh
moonframe --profile simple mod link examples/plugins/machines
moonframe --profile simple mod remove machines
```

It reads `app.machines` (the toolbox's `machines` provider, which runs
`sheprd machine list`) and draws each screen with `machine-screen`, whose
`ui.machine` captures frames only while it shows: the thumbnails at one frame
a second, the one picked at the full rate. Chats show a machine too, as their
window, a tab or a card in an answer: ask the agent.
