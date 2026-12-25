# Countdown

The days until a trip or a deadline, in the line under the chat. For [Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/countdown
```

- The nearest day shows. Click it for all of them, and to add one.
- A day that has passed stays in the list until you remove it.

It reaches nothing. It needs the app's own clock (`app.clock`), in a Moonframe
newer than 1.11.0; in an older one it shows nothing.
