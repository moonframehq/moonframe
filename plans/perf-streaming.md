# Streaming Markdown in GPUI

GPUI Base 1.0 already appends through `TextViewState::set_text` and can reparse
the last block. Moonframe's `Holding::changes` already skips append work.
This change reuses two pieces of derived data per document.

- `Kept::search` used to fold every rendered character on every new parse
  with an active query. It keeps up to 5,000 ranges and the existing
  `Searched` snapshot. `search::update` verifies the actual rendered prefix
  except for one moving newline. It rescans the last query width minus one
  characters and any matches crossing that boundary, including overlapping
  source ranges from Unicode lowercase expansion. A different query or
  prefix triggers full search. Identical text can reuse ranges even when
  highlights need repainting.
- `Document::render` borrows the source for keyed state initialization.
  `Kept::take` passes the previous source to `Titling::follow` before replacing
  it. A marker-free prefix only needs a check at the join and a scan of the
  new bytes for `](` or `]:`. Replacements redo detection. Any candidate
  still uses full background title parsing, including later definitions
  or conflicting titles. No changes to outline, anchors, link actions or Rune.

## Replay

On an Apple M1 Ultra, median of five optimized runs with other builds active,
96 synthetic rendered snapshots starting at 63,491 bytes took **26.86 ms
full vs 0.632 ms incremental** for search. Each pair uses the same scanner
and inputs, includes the cold first snapshot, and checks every range on
the incremental side. The query is `needle`, with 1,024 initial hits and
words split across appends.

Marker detection alone on 96 separate link-free snapshots starting at
75,781 bytes took **0.571 ms full vs 0.234 ms incremental** by the same
method. To avoid rebuilding the GUI in release, compile the pure search
module and extract the standalone marker predicate and replay from the
repository root.

```sh
out=$(mktemp -d)
echo "#[path = \"$PWD/crates/moonframe/src/render/markdown/search.rs\"] mod search;" |
  rustc --edition 2024 --test -O - -o "$out/replay"
src=crates/moonframe/src/render/markdown/tooltips.rs
{
  sed -n '/^fn has_marker(/,/^}/p' "$src"
  echo '#[test]'
  sed -n '/^    fn marker_replay()/,/^    }$/p' "$src"
} | rustc --edition 2024 --test -O - -o "$out/markers"
for i in 1 2 3 4 5; do
  "$out/replay" --ignored --nocapture
  "$out/markers" --nocapture
done
```

Prefix checks still compare bytes, GPUI builds
its rendered index, and highlight generation still walks the results.
No frame-time or parser speedup is inferred. Optional outline parsing and
documents with title candidates still incur full parses.

## Focused checks

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/gpui CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo test --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging --lib render::markdown:: -- e2e::markdown_ --test-threads=1
cargo test --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging --lib render::markdown:: -- --ignored --nocapture --test-threads=1
cargo test --locked -p moonframe-rune --lib render::markdown::outline:: -- --test-threads=1
```
