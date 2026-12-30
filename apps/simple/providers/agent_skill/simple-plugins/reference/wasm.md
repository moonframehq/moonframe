# A Wasm provider, in Rust

It runs sandboxed: it reaches what its `provider.toml` names and nothing else.
What it returns is `app.<its folder's name>` for the mods, and they message it as
`provider:<name>`.

```text
providers/next-train/
  provider.toml
  Cargo.toml
  Cargo.lock       keep it in git
  src/lib.rs
```

`provider.toml`:

```toml
# Departures from the stop the user picked, from api.example.com.
capabilities = ["http", "storage"]
interval     = 300        # seconds between ticks
kind         = "wasm"

[http]
hosts = ["api.example.com"]
```

`Cargo.toml`. Take the tag of the newest release on
<https://github.com/moonframehq/moonframe/releases> that is no newer than the
user's Simple (Simple → About):

```toml
[package]
edition = "2024"
name    = "next-train"
publish = false
version = "0.1.0"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
moonframe-provider = { git = "https://github.com/moonframehq/moonframe", tag = "v1.11.56" }
serde_json         = "1"

[workspace]
```

`src/lib.rs`:

```rust
use {
    moonframe_provider::{Provider, host_call},
    serde_json::{Value, json},
};

#[derive(Default)]
struct NextTrain {
    stop: Option<String>,
    departures: Value,
    error: Option<String>,
}

impl Provider for NextTrain {
    /// Once, with `[settings]` of provider.toml.
    fn start(_settings: Value) -> Result<Self, String> {
        let kept: Value = host_call("storage", "get", &json!({ "key": "stop" }))?;
        Ok(Self {
            stop: kept["value"].as_str().map(str::to_owned),
            ..Self::default()
        })
    }

    /// At once, then every `interval`. `Some` replaces all of `app.next-train`.
    fn tick(&mut self) -> Option<Value> {
        self.ask();
        Some(self.published())
    }

    /// A mod's message, or the answer to a request.
    fn receive(&mut self, message: Value) -> Option<Value> {
        if let Some(answer) = message.get("http") {
            if answer["status"] == 200 {
                let body = answer["body"].as_str().unwrap_or_default();
                self.departures = serde_json::from_str(body).unwrap_or_default();
                self.error = None;
            } else {
                self.error = Some("The timetable did not answer.".to_owned());
            }
        } else if let Some(stop) = message["stop"].as_str() {
            self.stop = Some(stop.to_owned());
            let kept = json!({ "key": "stop", "value": stop });
            if let Err(error) = host_call::<_, Value>("storage", "set", &kept) {
                self.error = Some(error);
            }
            self.ask();
        } else {
            return None;
        }
        Some(self.published())
    }
}

impl NextTrain {
    fn ask(&mut self) {
        let Some(stop) = &self.stop else { return };
        let request = json!({ "url": format!("https://api.example.com/stops/{stop}"), "tag": "departures" });
        // `send` returns at once; the answer comes to `receive`.
        if let Err(error) = host_call::<_, Value>("http", "send", &request) {
            self.error = Some(error);
        }
    }

    fn published(&self) -> Value {
        json!({ "stop": self.stop, "departures": self.departures, "error": self.error })
    }
}

moonframe_provider::export!(NextTrain);
```

A name with `-` reads as `app["next-train"]` in Luau.

- **http**: only https, only the hosts named. `tag` comes back with the answer,
  to tell one from another. Percent-encode what goes in an address.
- **storage**: JSON values by key, kept across launches. **secrets**: strings in
  the system's keyring, for tokens; never publish one, as every mod reads `app`.
- Publish the least the view needs: 1 MiB and 10,000 values at most.
- A panic stops the provider and shows as a problem: handle errors, don't unwrap.

Build it as the app does, and run its tests:

```sh
rustup target add wasm32-wasip2
out=$(mktemp -d)
cargo build --release --target wasm32-wasip2 --manifest-path providers/next-train/Cargo.toml --target-dir "$out"
cargo test --manifest-path providers/next-train/Cargo.toml --target-dir "$out"
```

Then link the plugin. The app builds it from source when needed and
rebuilds it after edits. Put `target/` in `.gitignore` and keep the build
output outside the plugin folder when developing without Git.

## Publish without requiring Rust

Keep `provider.toml` at the top of the provider folder. To share the
source too, put `Cargo.toml`, `Cargo.lock` and `src/` together in a
`source/` subfolder. Rebuild the component there before each release.

```sh
cd providers/next-train
out=$(mktemp -d)
cargo build --locked --release --target wasm32-wasip2 --manifest-path source/Cargo.toml --target-dir "$out"
cp "$out/wasm32-wasip2/release/next_train.wasm" provider.wasm
```

Use the crate's library name for the build output. Keep `target/` outside
the linked plugin if it has no Git repository. Test the prebuilt plugin in
Simple, then check that the [publish preview](publish.md) lists
`providers/next-train/provider.wasm`. Simple checks the interface and runs
the component in the sandbox. Users approve the precompiled binary and its
capabilities. Simple cannot verify that the binary matches published source.

For a source-only release, leave the crate beside `provider.toml` and omit
`provider.wasm`. Simple then builds it with Cargo after approval on each
install and update.

All a provider may do is in
<https://github.com/moonframehq/moonframe/blob/main/docs/wasm-providers.md>.
