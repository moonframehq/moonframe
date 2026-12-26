# Draw It

Draw the window you want, and the chat's agent builds it. An app of
[Simple](../../../apps/simple)'s activity bar, so it has the whole window to
draw in.

```sh
moonframe --profile simple mod link examples/plugins/draw-it
moonframe --profile simple mod remove draw-it
```

- Rough boxes become boxes, round loops circles, straight strokes lines, and
  the rest stays a scribble.
- Type to label the shape just drawn, or click one to label it; Tab makes it a
  box. ⌘Z undoes.
- **Build it** puts the drawing, as each shape's place and size in the
  window's points, in the chat's message box, and shows the chat. You send it.

It asks for `chats.suggest`, to put that message in your box. It reads none of
your chats and sends nothing itself.
