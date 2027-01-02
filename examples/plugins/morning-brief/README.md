# Morning Brief

What waits for you in your chats, told once a day at the time you pick. For
[Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/morning-brief
```

- Click the sun in the line under the chat to pick the time, or to turn it off.
- Closed at that time, Simple tells you at its next launch, once, however many
  mornings passed.

It asks to run at set times (the permission `jobs`), which you can take back. It
sees the list of your chats, nothing said in them, and reaches nothing. Its job
shows in **View → Schedules**, where you can pause or delete it.

It is the example of [jobs](../../../docs/plugins.md#work-at-set-times): asking
for one from `init`, ending each run, and one that waits for something first.
