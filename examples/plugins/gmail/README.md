# Gmail (prototype)

Search your Gmail from a chat in [Simple](../../../apps/simple), from a copy
kept on this computer. It is read-only: nothing in Gmail is sent, changed or
deleted. It needs a build with the `gmail` feature, which is off by default.

From a checkout of this repository:

```sh
cargo build --release -p moonframe-app --features gmail
target/release/moonframe app link apps/simple
target/release/moonframe --profile simple mod link examples/plugins/gmail
target/release/moonframe --profile simple
```

Then open Settings, Gmail, and sign in with your address and an
[app password](https://myaccount.google.com/apppasswords). Google makes those
once 2-Step Verification is on. In a new chat, ask "What did my landlord write
in October?". The app asks you once before its agents read any mail.

- All Mail is downloaded over IMAP, the newest first, so recent mail can be
  searched while the rest arrives. An interrupted download goes on where it was. New
  mail is looked for every five minutes, and mail deleted in Gmail is deleted
  here too, from the files on disk as well. Spam and Trash are not copied.
- Settings, Connections shows how many messages are here and the room they
  take. There you can stop the agents from reading, or disconnect. Disconnecting
  or signing out deletes the password and the copy.
- Each app and profile that links the plugin has its own sign-in, copy and
  permission. With an app open twice, the copy that started first has the
  account, and the other says so until that one quits.
- What an agent reads goes to the model it runs on.
- A message made to trick an agent could have it put what it read in a window
  that loads a web page, and so send that to a stranger. The app says so when it
  asks you. The tools mark mail as not instructions, which is no guarantee.
- The mail is in the app's state folder (`gmail-simple`), readable by your user
  alone but not encrypted. The app password is in the Keychain, or in a private
  file in a development build.

## How it works

The `gmail` provider is Rust built into the app (`crates/moonframe-gmail`), on
Moonmail's IMAP client, archive and search index. The account is one of
Moonmail's read-only ones: the code that writes to a server needs a
`WriteAccess` it can't get, and mailboxes are opened with `EXAMINE`.

Agents get `gmail_search`, `gmail_read` and `gmail_stop_sharing`. `app.gmail`
holds the sign-in's state and the address, never mail, as every mod can read
`app`.

## Not here yet

- Google's browser sign-in, which needs an OAuth client that Google has verified.
- More than one account, and Gmail's labels in searches.
- Mail in windows. One could show a web page, and so send what it reads
  elsewhere: see `plans/connections.md`, 2.5. An agent that read mail can
  still write it into a window it makes.

## Testing

```sh
# Its tests, against a local mail server, and how fast it is.
cargo test -p moonframe-gmail
MESSAGES=5000 cargo test --release -p moonframe-gmail how_fast -- --ignored --nocapture
```
