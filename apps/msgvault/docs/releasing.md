# Releasing msgvault

Each merge to `main` that changes msgvault releases it: see the
[product release guide](../../../docs/monorepo.md#releases). The first two
numbers of its version live in [Cargo.toml](../crates/msgvault-moonframe/Cargo.toml)
and in the app's other crates, which must agree. Existing clients continue to read the
[product releases](https://github.com/moonframehq/moonframe/releases?q=msgvault-v).

## Verifying a download

The [verification instructions](../../../docs/monorepo.md#verification) use
the Moonframe workflow identity. For builds before the migration, use the
workflow identity and instructions at the original release tag.
