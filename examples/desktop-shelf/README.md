# Typed desktop shelf

![Choosing a player for Pacific.wav](../../docs/screenshots/desktop-shelf.png)

## Try the window

```sh
cargo run --locked -p moonframe-app --example desktop_shelf --no-default-features --features gpui,desktop
```

Choose **Play** beside Pacific.wav, then choose **Studio Monitor**.
Select **Use Player** and try the second recording to skip the chooser.
**Revoke** keeps an entry visible and disables transfer. **Remove**
only clears the reference.

The example creates two recordings in memory. Each receiver decodes
the selected WAV without playing sound. The export receiver reports the
byte count and media type in the terminal. No recording is written to disk.


Standalone-safe UI and reusable `typed-shelf` component exercising the
host-scoped typed shelf, application discovery, explicit player choice and
foreign export adapters from `moonframe-desktop` and
`moonframe-providers::desktop::shelf`.

Cabinet's existing path shelf (`examples/cabinet/components/cabinet-shelf.luau`)
and Player's native file drop (`examples/player/main.luau`) stay intact.

## Exercising with the dedicated host fixture

Run the standalone Rust host fixture that pairs independent Cabinet and Studio
owners with two eligible players and an unprivileged foreign consumer:

```sh
cargo run -p moonframe-desktop --example shared_shelf
```

Run the provider bridge acceptance test that mounts this Luau profile against
`DesktopShelfHost`:

```sh
cargo test --locked -p moonframe-providers --features desktop --test desktop_shelf
```

When opened without an opted-in host provider (`moonframe --profile desktop-shelf`),
the view degrades cleanly and requires no ambient filesystem access.
