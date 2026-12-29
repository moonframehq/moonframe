# Stacked

The chats you have open as sheets that slide over each other. For
[Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/stacked
```

Then pick **Stacked** in **Settings, Interface**, or for one chat with the
layout button at the top right.

- Each chat keeps a strip at its left, with the icon of its window. The current
  one is whole, the one before it shows as far as there is room, and the others
  are their strips. A click on a strip or a chat makes it the current one.
- The strip says when a chat works, or waits for you.
- In a narrow window, or while the current chat shows a window of its own, only
  the current chat shows, with the strips.

It only says how wide each chat is. Simple draws them, and tells it nothing said
in them, so it asks for no permission.

It is also an example to start your own from:
[A layout](../../../apps/simple/README.md#a-layout) has what one is told and may
answer.
