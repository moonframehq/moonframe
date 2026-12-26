# VMs

Your [Sheprd](https://sheprd.dev) virtual machines as an app in Simple's
activity bar: each one listed with a live thumbnail, its state and who holds
it, and the one you pick large, where you can take control of it, start it or
suspend it.

```sh
moonframe --profile simple mod link examples/plugins/machines
moonframe --profile simple mod remove machines
```

It brings the `machines` provider (`providers/machines`, which runs
`sheprd machine list`), published as `app.machines`, and draws each screen with `machine-screen`, whose
`ui.machine` captures frames only while it shows: the thumbnails at one frame
a second, the one picked at the full rate.

It is the switch for virtual machines in Simple: while it is on and Sheprd is
there, a chat's agent is told how to show a machine too, as its window, a tab
or a card in an answer. Turn it off in Settings → Plugins and nothing lists or
polls your machines, and the agent is not told about them.
