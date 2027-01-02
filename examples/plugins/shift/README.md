# Shift

An optional 3D activity for [Simple](../../../apps/simple) on macOS. Turn on
**Shift** in Settings → Plugins in a build that includes it. To try a checkout
in an installed Simple, run this from the repository root and review the
permissions.

```sh
/Applications/Simple.app/Contents/MacOS/moonframe --profile simple mod link "$PWD/examples/plugins/shift"
```

Each station is a loaded Simple chat. Use the arrows to page through groups
of three, drag to orbit, and scroll to zoom. Click a station or tab to its
label and press Return. Escape or **Reset view** returns to the deck.
**New chat** opens Simple's composer.

The lights reflect the session status. Green means working, blue means a new
reply, and orange means the agent needs you. A selected station shows the
latest answer excerpt or a running tool title when available. **Send via
Shift** sends a plugin follow-up to that conversation. It costs a turn and
can queue behind work in progress. **Open chat** returns to the original
thread for the full transcript, approvals, stopping or resuming work.

## Build your own world

Choose a theme beside **Shift**. Orbit has robots, Lantern Grove has
houses and Beacon Bay has lighthouses. All three are editable. To try
the editor without Simple, open [web/studio.html](web/studio.html) in a
WebGL browser. It runs locally with sample states and cannot contact an agent.

1. Click **Build**. Pick a part in the preview, or **Start blank** for a
   platform with a signal. Drag to see the other side. The part menu also
   reaches hidden parts.
2. Add or duplicate blocks. Adjust position, dimensions and bevel. Change
   the sky and the three paint colors, one per station on a page.
3. Set **Color** to **Status light** to follow the chat. Set **Visible**
   to a specific state to show a part only then. Try a chimney puff for
   Working or a flag for Needs you. Switch the preview state to test it.
4. Name the theme and **Save theme**. Editing a preset makes a copy.
   Saving an existing custom theme updates it. Cancel discards the draft.
   Up to 16 designs are saved locally in each editor.

Use **Share / Import → Select JSON to copy**, then copy the selection.
To use a browser design in Simple or share it with someone, paste that
JSON under **Build → Share / Import**, then **Preview JSON → Save theme**.
Only the design travels. The browser and Simple keep separate libraries.
Copy JSON as a backup before clearing browser or plugin storage.

See [Creating a frontend](CREATING.md) for a starter design, the format
and the interface for a fully custom page.

## Access

The guarded mod reads Simple's session list. With `chats.read` it passes an
excerpt only for the selected session to the bundled offline page. With
`chats.poke` it can send follow-ups, attributed to Shift. Simple enforces its
[plugin limits](../../../docs/plugins.md#your-chats), including 500 characters
on at most eight lines. Unsaved drafts live only in the page. No API keys,
external assets or additional agent processes are needed.

The renderer uses WebGL in Moonframe's macOS web view. With WebGL disabled,
choose chats by label. Builds without web views show a text summary.

## Verification

From the repository root, run the plugin, geometry and host integration tests.

```sh
just test-plugins shift
node --test examples/plugins/shift/tests/themes.test.cjs
cargo test -p moonframe-core --lib shift_only_shows_live_tools_and_honors_terminal_sessions
```

With Playwright and Chromium already available, run
`node examples/plugins/shift/tests/browser.cjs`. Set `CHROME` to an existing
Chrome executable to use that browser. Append `--bench [web-directory]` to
measure the median time for 100 title updates with 100 chats loaded.

To check the web view, start three chats in Simple, select one robot and
send a short follow-up. Check that the lights
change, then open its conversation and compare the attributed prompt and
reply. Drag the deck, reset, and check the other stations.
