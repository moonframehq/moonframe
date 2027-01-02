# Creating a frontend

## A first station

Paste this into **Build → Share / Import** and click **Preview JSON**.
The station has a light that follows the conversation. A gold flag appears
when the agent asks a question. Try **Needs you** in the preview.

```json
{
  "version": 1,
  "name": "Signal tower",
  "sky": ["#15233d", "#327581", "#edbd92"],
  "paint": ["#71aee4", "#ef834e", "#d883ba"],
  "parts": [
    {"label":"Base","at":[0,-0.2,0],"size":[3,0.4,3],"bevel":0.1,"color":"paint","when":"Always"},
    {"label":"Tower","at":[0,0.75,0],"size":[0.64,1.5,0.64],"bevel":0.1,"color":"#fff4d4","when":"Always"},
    {"label":"Beacon","at":[0,1.8,0],"size":[0.86,0.6,0.86],"bevel":0.1,"color":"light","when":"Always"},
    {"label":"Flag","at":[0.82,2,0],"size":[0.8,0.35,0.08],"bevel":0.02,"color":"#ff9f30","when":"Needs you"}
  ]
}
```

The editor validates imported data, strips extra fields and previews a new
copy. A design contains no executable code, chat IDs or transcripts.

- Give the design and each part a nonblank Unicode name or label of up to 32 UTF-16 code units.
- `sky` contains three hex colors from top to bottom. `paint` contains
  three hex colors from left to right. Use six digits with a leading #.
- `parts` has 1–128 blocks. `at` is the center in X, Y, Z (right, up,
  toward the viewer before rotation). Each coordinate ranges from −3 to 3.
  The floor is at Y = 0. Stations are 3.6 units apart. Keep most parts
  within ±1.7 on X and Z and below 2.6 on Y to leave room for labels.
- `size` gives width, height and depth, each 0.01–4. `bevel` is the
  diagonal cut across each XY corner, 0–1, capped at half the shortest side.
- `color` accepts a hex color, `paint` for station paint or `light` for status.
- `when` accepts `Always`, `Active` (all except Ended), or one of
  `Starting`, `Working`, `Idle`, `New reply`, `Needs you`, `Permission`,
  `Failed` and `Ended`. Keep at least one part visible in every state.

[The presets](web/presets.js) show how to generate the same data using
loops. The format is defined in [themes.js](web/themes.js).

## Replacing the entire view

For a different layout, renderer or interaction model, work in a local
copy of the plugin. Keep the package name `shift` and link it in place of
the bundled activity. Edit [web/index.html](web/index.html) and use local
script files. The page runs in Simple's offline macOS web view. The host
supplies `moonframe.js`. A replacement page has the plugin's chat permissions,
so only install page code you trust. Use JSON for designs from others.

The [Luau mod](mods/shift/main.luau) owns the session connection. Subscribe
once and draw on changes. Use textContent for titles and answers.

```js
moonframe.listen(({ desks, restricted, pending, result }) => {
  // desks can be an empty object when no chats are loaded.
  const chats = Array.isArray(desks) ? desks : [];
  // Each has id, window, title, agent, status and canSend. Only the selected
  // chat may have an answer excerpt. Never key selection by array index.
  render(chats, { restricted, pending, result });
});
```

Call these from explicit controls, using the record returned by the host.

```js
moonframe.send({ action: "select", id: chat.id });
moonframe.send({ action: "open", id: chat.id, window: chat.window });
moonframe.send({ action: "new" });
moonframe.send({ action: "select" }); // clear the selection
```

Offer a follow-up only when `chat.canSend` is true. From the selected chat,
send `moonframe.send({ action: "send", id: chat.id, text })` on submission.
Disable repeat sends until the next result. Both `pending` and `result`
carry the originating chat’s `id` and request `key`. Handle each key once,
even if the user has switched stations. Save feedback with that chat and
keep its draft on `result.error`. Delivery starts or queues a turn.
The answer arrives separately. Leave approvals to the original chat.
[shift.js](web/shift.js) is the complete working client.
