# Chat List

Your apps and chats by name on the left, in place of the activity bar. For
[Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/chat-list
```

Then pick **Chat List** in **Settings, Interface**.

- New Chat, Home and your apps are at the top, Settings at the bottom.
- **Chats** has your favorites first, then the newest. Each has the icon of its
  window, or a branch if it works in a git worktree. At its end is what it waits
  on, a ring while it works, or a dot when it finished while you were not
  looking. The magnifier, and **All Chats…** once there are more than fit, open
  Earlier Chats.
- **Pull Requests** has the open ones of your chats, once there is one. A click
  opens it in your browser. It goes by what your chats did: one merged elsewhere,
  as on GitHub's site, stays until a chat merges or closes it or is deleted.
- Click a heading to fold it.

It reads only the list of your chats, never what is said in them, so it asks for
no permission.

It is also an example of a navigation to start your own from:
[A navigation](../../../apps/simple/README.md#a-navigation) has what one is given
and may ask for.
