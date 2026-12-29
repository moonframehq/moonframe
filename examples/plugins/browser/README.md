# Browser

A web page beside the chat that you and its agent both use, in
[Simple](../../../apps/simple). macOS so far.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/browser
```

- Ask for something on the web ("try signing up on localhost:3000"), or click the globe
  in the line under the chat and go somewhere yourself. The page leads and the chat
  steps aside.
- The agent opens, reads, clicks, types, scrolls and takes pictures. A row under the
  page shows what it did, each with the page as it was then: click one to see it large.
- **Pause agent** stops it at once, in the app itself, until you let it go on. You can
  use the page all the while.
- Each chat has a page of its own. They share sign-ins of their own, apart from those of
  the app's other pages. Type passwords yourself: the agent is never told what a password
  field holds, but it can act as you on a site you signed in to here.
- What a page says goes to the agent as data, marked as such. A page may still try to
  mislead it: watch what it does where you are signed in.

It asks for two permissions: to give your chats' agents tools (`chats.tools`), and to
work the pages it opens (`pages.control`).

A page first opens while its chat shows; after that the agent goes on with it behind
another chat while the page remains loaded. When the app releases a hidden page,
returning to that chat reopens its last web address. Worktree chats have separate
pages for manual browsing. An agent needs a named chat window to use its tools.

The last 50 pictures are shared across chats. A new capture also removes pictures
older than a day. The steps keep their labels when the pictures expire.
