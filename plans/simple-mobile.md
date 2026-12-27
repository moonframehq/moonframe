# Simple on a phone

Status (2026-12-26): step 1 is begun. An iPhone app in a simulator draws a window
its Mac runs, and taps and typing work both ways, over a plain local connection:
see "What step 1 showed". No relay, pairing, archive or Android yet. Decided by
the user: it is an app of its own, not a part of Sheprd's, and chats sync to the
phone by themselves, to read while the computer is away. The rest is proposed.
Screens:
`design/simple-mobile/mockups.html` (`#chat`, `#states`,
`#archive`, `#ipad`).

An iOS app, then an Android one, that connects to Simple on your computer
through Sheprd's relay. You read and continue your chats, answer what an agent
asks, and use the window it built, drawn with the phone's own controls. Asking
for a different window from the phone works too: the agent on the computer
writes it, and the phone shows the result.

## Decisions

| Question | Answer | |
| --- | --- | --- |
| Which app | Its own, "Simple", built on packages shared with Sheprd's | Decided |
| Where agents and windows run | On the computer. The phone runs no Luau in the first version | Proposed |
| What crosses | The conversation and the window's element tree, as data | Proposed |
| Who draws | The phone: MoonUI on iOS, Compose on Android | Proposed |
| How it connects | Simple listens on the relay itself; Sheprd need not be installed | Proposed |
| Chats on the phone | All of them, synced without asking, readable and searchable offline | Decided |
| Windows offline | As last drawn for the phone, to read | Proposed |
| A message written offline | Waits on the phone, and is sent once the computer is back | Proposed |

## The window is drawn twice

The computer calls the window's `view` a second time, with `app.window` and
`app.renderer` as the phone has them. State is one, so a tick on either side
shows on both, and a window can lay itself out for a phone by reading
`app.window.platform`, as portable mods already do.

How it is built (`crates/moonframe-core/src/workspace/remote.rs`):

- `Workspace::remote_view` runs `view` with the phone's `app` and writes the tree
  as it goes. It touches none of what the computer's own drawing keeps: its
  lists, its checked tree, its reads.
- An instance (`trip-map` with an `id`) is drawn in place with the phone's props,
  on its one state. One only the phone draws is kept alive until the phone
  closes the window.
- Every window's locals are shared by both draws. `trip-map` keeps the map's
  centre in one, so "Go to My Location" on one side moves the other. Accepted
  at first.

## What is sent

The view's table as Luau built it, in the form `conformance/README.md` defines
("A tree"), which both hosts already agree on. The checked Rust `Node` is not
the source: MoonUI reads types and props, not Moonframe's layout. Changes to
that form:

- A `msg` is replaced by a name made from the message itself and where it goes.
  The phone returns the name; the computer looks for it in a fresh draw, and
  sends the message found there. The phone can never make up a message. A tap
  works for as long as the window still offers the same thing, whatever else
  changed, and otherwise fails and brings the view as it is.
- What the phone may never do is left out or refused: anything asked of the app
  itself (`app:`), also by a module its tap led to; map keys; the value of a
  secret field; finding where the computer is; pictures from its files. A module
  that asks the app later, when a provider has answered, is not covered yet.
- The host says which windows a client may ask for. The app's shell, settings and
  developer tools are modules too, and are not among them.
- Each tap or key is answered, after the view it led to. Until all are, a field
  keeps what was typed over what an older view says.
- A list sends the rows the phone asked for. The phone asks as it scrolls.
- Instances are written in place, expanded.
- After the first tree, only what changed, at most 10 times a second, and
  nothing at all with no phone showing the window. Built so far: a tree equal to
  the last is not sent; one that differs is sent whole.

The tree is checked as for the computer before it is sent, and again by
MoonUI, which draws what it doesn't know as a named placeholder.

Typing, scrolling, and moving the map stay on the phone. A field sends its
text after a short pause, and a tree that arrives meanwhile never replaces what
is being typed.

## The archive on the phone

Every chat is copied to the phone as it changes, so the list, the chats and the
search work with no computer. It needs no setting and no button. The phone
always draws from its own copy; being connected only keeps that copy fresh.

**What is copied**

| | |
| --- | --- |
| What was said, titles, folders, favorites, unread | All chats |
| The window, as last drawn for the phone | Chats whose window was drawn since pairing; an older one when first opened |
| Pictures in chats and windows | Recent chats and favorites, within a budget (500 MB, proposed); others when opened |
| Tool output, the brief, files sent, account tokens | Never |

**Where it comes from.** Simple's history database
(`crates/moonframe-chat/src/history`, `plans/simple-history.md`) already holds
what was said, without tools and brief. Two things are missing, a new version of
its schema:

- A change number on each chat, saved, from one counter. `app.chat.history`'s
  `revision` can't serve: it starts again with the app.
- A record of what was deleted, with its change number, so the phone deletes it
  too.

The phone says the last number it has; the computer sends what is after it,
newest chats first, in pages it can stop and resume between. A chat still being
answered is live, and is copied as its turn ends.

**On the phone:** SQLite with a full text index of its own. Words are cut as
`history/words.rs` cuts them, or the two searches would disagree.

**When it syncs.** The relay stores nothing, so both sides must be there at the
same time:

1. While the app is open: at once.
2. As a turn ends: the alert wakes the app's notification extension, which
   fetches that chat. The computer is on at that moment, which makes this the
   one that matters. iOS gives it little time and memory: prove it in step 1.
3. Background refresh, when iOS allows it. It promises nothing.

What still slips through is a chat that changed with alerts off and the app
unopened, before the computer slept. The list says when it was last in step. A
mailbox on a relay, holding sealed changes until the phone comes, would close
this; it means storing people's data, so it is a later decision.

**Deleting and losing**

- A chat deleted on the computer, or by its limit on how long chats stay, goes
  from the phone at the next contact.
- Removing a phone in Simple erases its copy at the next contact. A phone that
  never connects again keeps it: Simple says so.
- Forgetting the computer on the phone asks whether to keep the archive. If the
  computer is lost, the archive stays readable.
- The copy is encrypted by the system, and left out of the phone's backup, as it
  can be synced again. It must open while the phone is locked, for 2 above, so
  it is protected until the first unlock after a restart, and not at each lock.
  Face ID to open the app is an option.

A window can show mail or a calendar, and its copy then holds that on the phone.
Pairing says so.

**First version, offline:** read, search, and write messages that wait. Moving,
starring and deleting need the computer, so nothing has to be merged.

## Connection

- **Pairing:** Settings, Phone in Simple shows a code. The phone scans it, both
  show the same number, and you confirm on the computer. Keys stay in each
  Keychain. A paired phone is listed there and can be removed, which cuts it off
  at once.
- **Relay:** Sheprd's public ones or your own, with `sheprd-relay` and the
  tunnel inside it, end-to-end encrypted.
- **Rights:** a paired phone is the owner's, unlike a guest of
  `plans/simple-sharing.md`: it lasts, sees all chats and answers permission
  requests. It can't connect accounts, add tools, change plugins or pair
  another phone; those stay on the computer.
- **Same provider as sharing:** `moonframe-share`, its protocol and its tree are
  shared by both. Whichever is built first makes them for the other.
- **Awake:** Simple must be running. Closing its last window on macOS leaves it
  running; Cmd-Q disconnects the phone, and says so.

## The phone app

| Screen | From |
| --- | --- |
| Chats, folders, search | the archive on the phone |
| Chat, with requests to allow or deny | the chat protocol, as Sheprd's app draws it |
| Window | the tree; a tab on a phone, beside the chat on an iPad |
| Saved UIs | opened as a window |
| A demo with no computer | made on the phone; App Review needs it |

First version, "Open on your computer" instead: terminals, web pages, code
editors. `ui.map` is drawn with MapKit, so its look and its routes (straight
lines so far) are not the computer's.

**Alerts:** through Sheprd's push relay, which must learn a second app's
topic. Sealed to the phone, as Sheprd's are.

**Shared code:** Sheprd's Swift relay, tunnel and chat packages are inside its
iOS project. They must become products Simple can depend on by revision, as
MoonKit is. The Kotlin ones likewise.

## A host apart from the window

Raised by the user on 2026-12-24, not decided: Simple on a Mac could connect to
a server that runs its agents. It is a bigger change and comes later, but it says
where to cut now.

**The host** is what a chat needs without a screen: the agents (`sheprd-acp`),
the history, the windows' Luau and their state. **A client** draws and sends what
the person does. A phone is a client from the first day. The Mac app has both in
one process, and can later be a client of a host elsewhere.

Moving only `sheprd-acp` is not enough. `sheprd-acp connect ID` over SSH already
attaches a chat on another machine, as Sheprd does. But the agent writes its
window's files where it runs, and checks them there, while the history and the
windows would stay on the Mac: a phone would still need the Mac to be on, and
two Macs would have two histories.

What the code says: `moonframe-core`, `moonframe-chat` and `moonframe-providers`
don't depend on GPUI, so a host can be built without a window. Not yet known is
how much of Simple's shell (`main.luau`) does a host's work: it numbers windows
and starts chats, and a phone needs both done without it.

**What a server changes**

| | On your Mac | On a server |
| --- | --- | --- |
| Your place, your calendars | Read there | Asked of the client you are using, which asks you |
| Accounts and tokens | Keychain | A store on the server; the agent's sign-in too |
| Files and shells | The Mac's | The server's |
| A click in a window | At once | A round trip, for the Mac as for a phone |
| The phone's archive | Synced while the Mac is on | Always in step; no mailbox needed |

**What is there since:** a chat's agent can already run on another of the user's
computers (`crates/moonframe-core/src/tests/simple_remote.rs`), with its history
and window here. That is the agent apart from the host, not the host apart from
the window. And `moonframe-sync` keeps shared state in step between people
(`plans/simple-sharing.md`): look at it first for the archive's sync.

**So, for the first version:** the listener, the sync and the second draw go in a
crate with no window, `simple-host`, which Simple runs in its own process. The
protocol names a host, not a Mac. Nothing else is done for a server yet.

Then, each useful alone: the host as a background service on the Mac, so
quitting Simple cuts nobody off; the same host on a Linux server; the Mac app as
its client. A server needs its own plan first, for sign-ins, updates, backups and
who may reach it.

## App stores

- **Apple, 2.5.2** bars downloading or running code that changes what an app
  does. A tree is data and runs nothing, which is why the phone runs no Luau.
  This lowers the risk; only a review settles it.
- **Don't call it a remote desktop.** Guideline 4.2.7, as summarized to us, wants
  a local network and drawing on the host. Read its exact words before writing
  the review notes. Simple is a companion to your own app on your own computer.
- **Evidence to watch:** Sheprd 1.1 runs Luau its agents write, inside messages.
  It was rejected under 2.5.2, with app installs as the recorded reason. Whether
  it passes without those tells us if the phone may ever run Luau.
- **Google Play** exempts code run by an interpreter from its ban on downloaded
  code. Its other policies apply.

## Steps

### 1. Prove it

The trip map and a checklist, from a real Simple to an iPhone over the relay,
with pairing hard-coded. Not for release.

- The second draw, with an instance that keeps state.
- A notification extension that fetches one chat through the relay, on a locked
  phone.
- MoonUI drawing a tree it was sent, and MapKit for `ui.map`.

Done when a tick on either side shows on both, "add Granada" typed on the phone
moves the map, and these are measured: tap to change on Wi-Fi and on a mobile
network; the second draw's time for the map, the checklist and a 1,000-row
list, with every frame on the computer still within 8.33 ms.

#### What step 1 showed

Try it: `just simple-phone-test` in `runtimes/moonswift`, or `cargo run -p
simple-host --example serve` and the `SimplePhone` app in a simulator.

- The trip map with a checklist and a note, run by `simple-host`, is drawn by
  MoonUI. A tick on either side shows on both, a pin selects its stop, and
  the phone opened again shows what the computer kept.
- The second draw is cheap, so the fallback of sending the computer's own tree
  is dropped. In release, on a busy Mac: 0.13 ms in the median for a window with
  a list of 1,000 rows showing 40, 0.36 ms showing 200, and 2 and 7 KB.
- `trip-map` floated its list over the map, which hid it on a phone. On one, the
  list now goes under it. Other components need the same look.
- A key typed as the connection drops is lost, and the phone does not say so
  yet. It should keep what is unanswered and send it again.

Still to do in this step: the relay, the notification extension, a real Simple
in place of the example server, a real phone, and the times over a network.

### 2. iPhone and iPad

Pairing, the archive and its sync, chats, requests, alerts, the window and the
demo. TestFlight, then the App Store.

Done when, in flight mode, every chat of 5,000 opens and a search answers within
a frame; a chat that ended with the phone locked is there without opening the
app first; a chat deleted on the computer goes; a first sync cut off half way
goes on where it was; and syncing costs the computer no frame.

Also when a week of Simple can be followed from a phone, removing the phone on
the computer cuts it off at once, and a crafted reply from the phone can send
no message the window did not offer.

### 3. Android

The same protocol. The work is a Compose renderer for the tree: MoonKotlin runs
Luau and draws nothing, and is not needed for this.

### 4. Later

- Windows that work, and not only show, with the computer off, which means Luau
  on the phone.
  Decide after Apple's answer on Sheprd 1.1.
- A sealed mailbox on a relay, for what changed while the phone was away.
- The archive back to a new computer.
- A web page from the computer, shown through the tunnel.
- The host as a service, then on a server, then the Mac app as its client
  ("A host apart from the window").

## Open questions

1. When Simple isn't running, should a small helper keep the phone connected?
   It would be the host as a service. Agents already outlive the app.
   Proposed: not in the first version.
2. May a phone allow a request for good ("Always Allow"), or only once?
   Proposed: only once.
