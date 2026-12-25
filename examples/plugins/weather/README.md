# Weather

The week ahead in the places you pick, in the panel on the right. For [Simple](../../../apps/simple).

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/weather
```

- Type a city and press Enter, then pick it. Click a place for its week.
- Its page in Settings, behind the gear beside it in Plugins, sets °C or °F and
  the places.
- It reads the forecast again every half hour while the app is open.

**It makes web requests**, so the app asks before it installs. They go to
[Open-Meteo](https://open-meteo.com) alone, with the city you typed and the places
you picked; nothing looks up where you are. Open-Meteo is free for personal use
and needs no account.

Its provider is a small Rust crate, built as you install it: that needs
[Rust](https://rustup.rs) and `rustup target add wasm32-wasip2`.
