# Prompt Shortcuts

One-click reusable dev prompts in the status line under [Simple](../../../apps/simple)'s chat. Click a shortcut to drop its prompt into the active chat's message box for you to review and send.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/prompt-shortcuts
moonframe --profile simple mod remove prompt-shortcuts
```

- Click **Shortcuts** in the status bar to open the popover right above it.
- Comes pre-seeded with a starter set modeled on Sheprd's dev shortcuts (**Commit**, **Fix CI**, **Merge main**, **Screenshots**, **Code review**, **Security review**, **Proceed**, **PR & CI status**, **Interactive explainer**, **Save to memory**, **Anything uncommitted?**, and **Test in VM**), all editable and deletable.
- Click any shortcut to put its text in Simple's main chat message box (`simple/chats`) and close the popover. If you are already typing, Simple holds it above the box with **Add to message**.
- Use **New** to add your own shortcuts (up to 500 characters on 8 lines, matching the chat box limit), or the pencil and bin icons on a row to edit or delete it. If you delete them all, **Restore defaults** brings the starter set back.
- Shortcuts are kept in this mod's own state on your machine.

It asks for `chats.suggest` so it can place a chosen prompt in the chat's message box. Only you send it. If `chats.suggest` is turned off, the popover shows a clear note instead of failing. It reads none of your chats and sends nothing itself.
