# Caffeine

A cup in the line under the chat that keeps your computer awake while it is on.
For [Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/caffeine
```

- Click the cup to turn it on or off.
- Right-click it to stay awake only until your chats finish, or for 30 minutes,
  an hour or two. A dot on the cup means it waits for your chats.
- A chat that asks you something is not working, so it keeps nothing awake.
- **Keep the screen on** is ticked at first. Without it the screen may sleep and
  lock while the computer goes on.
- Closing a laptop's lid still puts it to sleep.
- It turns off as the app quits, and starts off the next time.

It asks the app to stay awake (`app:awake`) and reads the list of your chats, not
what is said in them, so it needs no permission. The timers use the app's clock
and need a Moonframe newer than 1.11.0.
