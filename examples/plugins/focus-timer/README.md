# Focus Timer

Time to focus, then a break, in the status line. For the starter app and [Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe mod link examples/plugins/focus-timer
moonframe --profile simple mod link examples/plugins/focus-timer
```

- Click it to start, pause, skip to the break or pick how long each lasts.
- Its page in Settings, behind the gear beside it in Plugins, sets any length
  from 1 to 180 minutes.
- A notification says when the time is up. It goes on while the app is closed:
  open it again and the timer is where it should be.
- It shows minutes, then seconds for the last one, so it redraws once a minute.

It reaches nothing. The app's own clock (`app.clock`) keeps the time, so it needs
a Moonframe newer than 1.11.0; in an older one it shows nothing.
