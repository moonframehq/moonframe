# Simple Threads

A sidebar for [Simple](../../apps/simple) that groups its chats by what they need from
you. It is a package: add it to Simple, and remove it again, without losing a
chat. From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/simple-threads
moonframe --profile simple mod remove simple-threads
```

| Group | What is in it |
| --- | --- |
| Inbox | Chats waiting for you: finished, failed, or asking something |
| Working | Chats whose agent is at work |
| Settled | Chats you are done with; folded at first |

- Point at a chat and click the check to settle it. It comes back by itself
  when its agent works or asks again.
- The pull requests a chat's agent worked on are under its name.
- It has no provider, runs nothing and asks for no permission: it sees the list
  of chats, not what is said in them, and asks Simple to show one. Only Simple
  starts, prompts or deletes chats.

## Make your own

A plugin for a Moonframe app is one folder of Luau: this one is
[mods/threads/main.luau](mods/threads/main.luau). There is nothing to build.

```sh
moonframe mod new ~/code/my-sidebar                       # a git repository with one mod
moonframe --profile simple mod link ~/code/my-sidebar     # shows in Simple, live on every save
moonframe --profile simple mod install you/my-sidebar     # what others run once you push it
```

Give the mod `region = "sidebar"` to put it here. What it may read and ask of
Simple is in [Simple's README](../../apps/simple#a-sidebar).

The idea is from [Threads for Pi Roam](https://github.com/dbachelder/pi-roam-threads)
by Dan Bachelder, itself modeled after T3 Code's sidebar. No code is shared.
