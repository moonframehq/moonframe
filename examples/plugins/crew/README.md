# Crew

Chats you keep to look after one thing each: your plants, your trips, a project.
Each has a name and a face its agent drew, at the top of Home in
[Simple](../../../apps/simple).

It ships with Simple, off. Turn it on in **Settings… → Plugins**, or, from a
checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/crew
```

- Turned on, it opens Home with the field to add the first one ready, and a note
  that leads back to your chat.
- **New agent** on Home asks what it should look after, and starts a chat with
  your words. In any other chat, say "join my crew".
- Its agent draws the face and proposes a name. A card over the message box asks
  you; nothing joins before you press **Add**.
- The eyes say how each one is: shut while it rests, open at work, wide with a
  `?` when it needs you. Click a face to open its chat. Its menu, a right click,
  takes it off the crew, and the chat stays.
- Line, round or pixel: pick the look on the first card, and change it on the
  plugin's page in Settings. There can be twelve.

It asks for two permissions as you install it
([docs/plugins.md](../../../docs/plugins.md#your-chats)): to start a chat with
your words when you send them from Home, and to keep the crew's chats from being
deleted for their age. It reads nothing said in your chats.

It is Luau only: `mods/crew` keeps the crew, `mods/crew-card` is the card,
`mods/crew-settings` its page, and `components/crew-draft` checks what an agent
drew.
