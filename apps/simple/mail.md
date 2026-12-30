# Mail workspace

Use `mail-workspace` in a Simple window with a stable `id`. With no data it opens an empty local inbox where you can write drafts. Pass `account = "fastmail"` to open the connected reader directly.

## Supplied conversations

```luau
local mail = use "mail-workspace"

return mod {
    view = function()
        return mail {
            id = "correspondence",
            layout = "split",
            accounts = {
                {
                    id = "studio", name = "Studio", email = "me@example.org",
                    threads = {
                        {
                            id = "cover", sender = "Leila", subject = "Cover proofs",
                            unread = true, time = "11:06", tag = "Print",
                            messages = {
                                { from = "Me", to = "leila@example.org", body = "Any news?" },
                                {
                                    from = "Leila", email = "leila@example.org",
                                    to = "me@example.org", body = "Here are the final proofs.",
                                    attachments = { { name = "Cover.pdf", size = 1200000, type = "application/pdf" } },
                                },
                            },
                        },
                        { id = "paper", from = "Mateo", subject = "Paper samples", folder = "Orders", body = "Arriving Thursday." },
                    },
                },
                { id = "home", name = "Personal", threads = {} },
            },
            fastmail = true,
        }
    end,
}
```

- Each local account needs a unique, stable text `id`. The id `fastmail` is reserved. Set `account` to the initial account id. For a single mailbox pass `threads` directly, with optional `account = { name, email, workspace }` as in Tidings.
- Supply conversations in display order with distinct text ids within each account. A thread can itself be a message or have `messages` in chronological order. Use plain text for `from`, `email`, `to`, `cc`, `time`, `subject`, `preview`, `body`, and `tag`. Set `unread` and `starred` on the thread. Attachment `size` takes bytes or a formatted string. Attachments display metadata only.
- `folder` defaults to `"inbox"`. Use `"sent"`, `"archive"` or your own folder name. Reserve `"starred"`, `"all"` and `"drafts"` for the built-in views. Pass a new snapshot to refresh the supplied mail. The component indexes the current account and draws a window of rows.
- Choose `"split"` for cards and a reader beside them, `"top"` for compact rows over the reader, or `"rows"` for a full-width list that opens one conversation at a time. Small panels open one pane at a time. Use the sidebar button for accounts and folders. J and K navigate, U returns to the list and C starts a draft.
- Search the current folder or choose **All mail**. Space-separated terms must all match, including in earlier messages. Try `from:leila file:cover has:attachment`. Other fields are `to:` (includes Cc), `subject:` and `body:`. **Find correspondence** searches the whole account for the selected participant.
- Local stars, read status and archive moves last for the session. **Compose** and **Reply** create local drafts that autosave in ordinary component state, scoped by workspace and account id. **Save & close** returns to Drafts. Discard requires confirmation. There is no delivery, upload, synchronization or external mail action. Only use supplied mode for data suitable for the window source and local drafts.

## Connected Fastmail

```luau
local mail = use "mail-workspace"
-- In the window's view
return mail { id = "inbox", account = "fastmail", limit = 100 }
```

Sign in under Settings → Connections. Simple's existing `account-mail` component requests read access through the accounts provider. The user decides whether to allow it for the chat. No tokens, custom destinations or provider requests belong in the window. To offer Fastmail alongside local accounts, set `fastmail = true`. Selecting it mounts the reader. Merely listing it makes no request.

The connected account supports the inbox, refresh, message reading and searches across years. Type a search and press Enter, or supply `search` as a string or list, with optional message id `pick`. The inbox `limit` defaults to 200 and is capped at 500. Fastmail uses the existing reader's comfortable and console layouts. The workspace keeps its search text in memory and never imports connected results into local mail or drafts. Local folder changes, compose and reply are unavailable on this account.
