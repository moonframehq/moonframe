# Releasing moonmux

Each merge to `main` that changes moonmux releases it: see the
[product release guide](../../../docs/monorepo.md#releases). The first two
numbers of its version live in [Cargo.toml](../Cargo.toml). Existing clients continue to read the
[product releases](https://github.com/moonframehq/moonframe/releases?q=moonmux-v).

## Verifying a download

The [verification instructions](../../../docs/monorepo.md#verification) use
the Moonframe workflow identity. For builds before the migration, use the
workflow identity and instructions at the original release tag.
