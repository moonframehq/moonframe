# Trip Map

Routes, driving times, and place cards on a street map, ready for any chat's
window in [Simple](../../../apps/simple).

It comes with Simple, turned on. Turn it off in **Settings… → Plugins** and its
`trip-map` and `place-card` components, `places` Wasm provider, and agent brief
are gone.

- `mods/trip-map`: tells new chats how to use `trip-map`.
- `components/trip-map.luau` & `components/place-card.luau`: the street map and
  stop card components.
- `providers/places`: sandboxed WebAssembly provider that fetches place photos
  and summaries from Wikimedia Commons and Wikipedia.
