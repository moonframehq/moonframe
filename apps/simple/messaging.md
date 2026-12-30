# Messaging workspace

Use `messaging-workspace` in a growing Simple window. The parent and `id`
identify one saved workspace. No plugin, sign-in or provider is needed for
local conversations. Use a different id for another workspace or mode.

```luau
local chat = use "messaging-workspace"
return mod {
    view = function()
        return chat {
            id = "studio", title = "Studio", mode = "chorus",
            rooms = {
                { id = "art", kind = "channel", name = "art", topic = "Design review",
                    messages = {
                        { id = "post", author = "Sam", text = "Which crop?", time = "09:30",
                            reactions = { { emoji = "👍", count = 2 } } },
                        { id = "reply", author = "Lee", text = "Square", reply_to = "post" },
                    } },
                { id = "lee", kind = "dm", name = "Lee", unread = 1,
                    messages = { { id = "one", text = "I added a sketch." } } },
            },
        }
    end,
}
```

- `mode = "chorus"` (default) combines channels and contacts. For direct
  messages alone use `chat { id = "friends", mode = "relay" }`. Omitting
  `rooms` starts with general or Saved messages. An empty list starts blank.
  Use + beside a section to create a local conversation.
- Local `rooms` seed the workspace once. Changes to a seed leave saved history
  intact. Local messages, drafts and reactions are ordinary saved window data.
  **Save locally** adds text only on this device. There is no transport,
  encryption, sync, notification or delivery receipt. Use **Mark read** or
  **Mark unread** to manage the unread filter. Presence is optional supplied
  metadata. Omit it when unknown.
- Use **Reply** or the reply count to open a thread. **Back** returns to
  the original draft. Each conversation and each root message has its own
  draft. Filter the sidebar by name or topic, unread or drafts. Find searches
  loaded text and authors, including replies, with literal case-insensitive
  ASCII matching. Older and Newer page through results, 12 at a time.
- The default messaging build uses the kit's direct-message bubbles and
  contact header. Lean builds fall back to the kit's message rows and
  channel header. Both support threaded replies and reactions.

## Data contract

`rooms` is an ordered list of up to 48 conversations. Use distinct stable
string ids up to 128 bytes. Each room has `id`, `name` (96 bytes), `kind`
(`channel` or `dm`), optional `topic`, `unread` count, `presence`
(`online`, `away`, `dnd` or `offline`), and `messages` oldest first.

Each message has a unique `id` within its room, `text` (1–4096 bytes with
non-whitespace), optional `author`, `mine`, display `time`, `reply_to` (id of an
earlier root in that room), and `reactions` (list of `{ emoji, count, mine? }`
for 👍, ❤️, 🎉 or 👀). Text renders literally. Limit the whole workspace or
snapshot to 360 messages including replies, within the host's 10,000-value
props budget. Local history stops at capacity without evicting posts. Use a
new workspace id to start another history.

## Connected snapshots

Replace top-level `rooms` with `backend` in a **trusted** parent. Never put
credentials in props. Pass a stable opaque `account` key scoped to the service,
signed-in identity and workspace. Supply new immutable room snapshots on
provider updates. The parent owns authentication, authorization, validation,
confirmation, deduplication and error reporting. Use `guarded = true` and
`saved = false` on the parent, keep sensitive data out of its saved state
and topics, and restrict who can inspect or act on the window.

```luau
-- In the parent's view, using the trusted adapter's current values.
return chat {
    id = "connected", mode = "relay",
    backend = {
        account = accountKey, rooms = currentRooms, online = connected,
        actions = { select = true, read = true, react = true, send = true },
        status = serviceNotice,
    },
}
```

Snapshots are read-only by default. A request requires `online = true`, the
specific action set to `true`, and a user click. A room with omitted
`messages` is awaiting data. An empty list is a loaded conversation. Only
the provider can supply an outgoing message's `state` of `pending`, `sent`,
`delivered`, `read` or `failed`. Show errors or progress with `status`.
The component stores only a connected-mode marker on disk. Connected
drafts are in memory and reset on account change or unmount. Removing a
room or a thread root from a loaded snapshot drops its drafts. Omit a room’s
`messages` to keep its drafts while switching histories. Never reuse
ids for different recipients or posts.

The component targets only its parent with
`{ messaging = { workspace, account, conversation, kind, ... } }`.
Validate the entire envelope against the current account, destination
and allowed actions before acting. Build a fresh provider command for each
supported operation. Reject unknown kinds and expired destinations.

| User action | kind | Additional fields |
| --- | --- | --- |
| Pick a conversation | `select` | none |
| Mark read | `read` | none |
| Toggle a reaction | `react` | `message`, `emoji` |
| Request send | `send` | `text`, optional `reply_to` |

Typing, opening threads, refreshing and reconnecting emit nothing. A send
request clears the submitted draft. It creates no local echo, delivery claim
or retry. A parent that needs recovery should keep the pending text in memory
until the service responds.

## Reading an existing Chorus provider

This read-only parent runs in a trusted app with the Chorus provider from
`examples/chorus` and these components available. Simple alone does not
grant a generated window access to that provider. The example follows the
active room in `app.chorus` and projects its last 100 text posts. It omits
attachments, credentials and any simulated receipts.

```luau
local chat = use "messaging-workspace"
return mod {
    guarded = true,
    saved = false,
    view = function(_, app)
        local source = app.chorus
        if not source or not source.channel then return ui.text "Choose a Chorus channel" end
        local room = source.channel
        local messages = {}
        local history = source.messages or {}
        for i = math.max(1, #history - 99), #history do
            local row = history[i]
            if row.entry == "message" and row.id and row.body and #row.body <= 4096
                and string.find(row.body, "%S") then
                table.insert(messages, {
                    id = tostring(row.id), text = row.body, time = row.time,
                    author = row.author, mine = source.self ~= nil and row.author_id == source.self.id,
                })
            end
        end
        return chat {
            id = "chorus-reader", title = "Chorus",
            backend = {
                account = "reader-" .. tostring(room.id), online = source.available == true,
                status = if source.demo_mode then "Chorus demo" else "Chorus",
                rooms = { {
                    id = tostring(room.id), kind = if room.is_dm then "dm" else "channel",
                    name = room.name, topic = room.topic, messages = messages,
                } },
            },
        }
    end,
}
```

The reader has no write actions. Several Chorus backends send to whichever
room is active when the command arrives. An adapter enabling sends needs a
transport that binds each request to its intended account and destination.
The example Relay provider simulates receipts and is unsuitable as proof of
real delivery.
