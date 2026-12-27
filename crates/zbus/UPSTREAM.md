# Vendored zbus 5.19.0

- **Upstream repository:** https://github.com/z-galaxy/zbus
- **Source:** the `zbus` 5.19.0 package on crates.io, its last 5.x release
- **License:** MIT (`LICENSE`)

AccessKit, GPUI and `keepawake` need zbus 5, for which RUSTSEC-2026-0724 has
no fixed release: a D-Bus message with a header field zbus does not know
stopped it reading, which cut the app off from D-Bus. The `[patch.crates-io]`
entry in the root `Cargo.toml` puts this copy in its place.

cargo-deny checks only crates that come from a registry, so an advisory
published later for zbus 5 is not reported for this copy: look for them at
https://rustsec.org/packages/zbus.html while it is here.

## Changes

1. `src/message/field_code.rs`, `src/message/fields.rs`: header fields with an
   unknown code are ignored, as in zbus 6.9.0 (z-galaxy/zbus#2251). Marked
   with a `Moonframe:` comment; `crates/moonframe-providers/tests/zbus.rs`
   tests it.
2. `src/message/header.rs`: so are unknown flags, on which zbus before 6.0
   stopped too. Marked and tested the same. An unknown message type is still
   an error, as in 6.9.0.
3. `src/connection/lifetime.rs`, `src/proxy/methods.rs`: moved out of the
   `mod.rs` beside them, whose unit tests are left out, for this repository's
   limit on a file's length.
4. `Cargo.toml`: only the library, without its tests, examples and benchmarks.

## Removing it

Once a 5.x release has the fix (z-galaxy/zbus#2264), or nothing needs zbus 5
(`cargo tree -i zbus@5.19.0 --target all`), delete this folder, its `exclude`
and `[patch.crates-io]` entries, and update zbus.
