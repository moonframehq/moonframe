# Desktop session

A note and a recording that are where you left them after a restart.

```sh
cargo run --locked -p moonframe-app --example desktop_session --no-default-features --features gpui,desktop
```

1. Change the note and quit without saving. Run it again: your text is back,
   marked **Edited**, and the file is untouched.
2. Choose **Allow…**, move the playhead and quit. Next time the player has the
   same position, silent, and asks before it opens the recording again.
3. While it runs, change `Session notes.md` in another editor, then choose
   **Save**. Nothing is overwritten. Pick your text, the file's, or a copy.
4. Quit, delete the note and start again. The layout stays, with a message
   where the note was.

The folder is printed at launch. It is `moonframe-desktop-session` in your own
data folder. Set `MOONFRAME_SESSION_DIR` to use another one: it must be yours,
not a link, and closed to changes by other users, as must the folders above it.
A sticky folder such as `/tmp` may be above it. The copy of the app in its
`apps` folder is replaced at every launch, so edit the one in `examples`.

Use `--features rune,desktop` for the Rune renderer.

## Cabinet tabs

```sh
MOONFRAME_SESSION_CABINET=1 cargo run --locked -p moonframe-app --example desktop_session --no-default-features --features gpui,desktop
```

Open a few tabs, quit and run it again. `cabinet.json` in the same folder holds
random tab keys and their order, no folder names.

## Without a window

```sh
cargo run --locked -p moonframe-desktop --example session_restore
cargo test --locked -p moonframe-desktop --test documents --test sessions --test session_host
```

Opened as an ordinary profile, the app says there is no session host and keeps
nothing. See [Documents and sessions](../../docs/desktop-commands.md#documents-and-sessions).
