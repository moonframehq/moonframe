# App requirements

Open a local generated window, click its chat title and choose **App Requirements…**. Edit the Markdown, then choose **Save Requirements**. This creates a window version. Ask the agent to implement any new behavior in chat. Saving the text alone leaves the running view unchanged.

Simple asks the agent to write `APP.md` beside `main.luau`, reread it before edits and keep it in sync with the window. If the agent skips it on creation, Simple supplies a blank outline. Check the content yourself. The editor accepts up to 32 KiB of UTF-8 text. If the window changes while you edit, copy your draft and reopen it.

Going back restores the requirements with the code. A saved UI keeps its own copy until you update it. **Edit in chat** opens a working copy. Older windows without a file can start with an empty editor.

The agent can read this file. Keep secrets out of it. Simple treats its contents as product data and excludes the file from shared `.simple` copies and the window folder in debug exports. Anything repeated in chat, code, saved data or debug tool logs may still travel with those items. Remote and received windows have no local requirements editor.
