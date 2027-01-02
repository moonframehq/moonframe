# Shift

An optional 3D activity for [Simple](../../../apps/simple) on macOS. Turn on
**Shift** in Settings → Plugins in a build that includes it. To try a checkout
in an installed Simple, run this from the repository root and review the
permissions.

```sh
/Applications/Simple.app/Contents/MacOS/moonframe --profile simple mod link "$PWD/examples/plugins/shift"
```

Each robot is a loaded Simple chat. Use the arrows to page through groups
of three, drag to orbit, and scroll to zoom. Click a robot or tab to its
label and press Return. Escape or **Reset view** returns to the deck.
**New chat** opens Simple's composer.

The lights reflect the session status. Green means working, blue means a new
reply, and orange means the agent needs you. A selected station shows the
latest answer excerpt or a running tool title when available. **Send via
Shift** sends a plugin follow-up to that conversation. It costs a turn and
can queue behind work in progress. **Open chat** returns to the original
thread for the full transcript, approvals, stopping or resuming work.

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

Run `just test-plugins shift`. To check the web view, start three chats in
Simple, select one robot and send a short follow-up. Check that the lights
change, then open its conversation and compare the attributed prompt and
reply. Drag the deck, reset, and check the other stations.
