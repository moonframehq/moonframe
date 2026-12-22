# Provider field reads

A view such as `return mod { view = function(_, app) return ui.text(app.feed and app.feed.user.name or "waiting") end }` can reuse its checked tree when only `feed.clock` or `feed.user.age` changes. The public Luau data representation, provider demand, and key-level diagnostics stay the same.

## Scope and safety

- `module/reads/plan.rs` recognizes a small subset of already compiled source at load time. Only standalone two-argument views with a parameter named `app`, dotted paths and at most one direct local provider alias qualify. Unsupported syntax, other module members, loops, dynamic indexing, escaping roots, assignments and nested functions keep the old behavior. No source rewriting.
- `module.rs` opens a fresh trace with the lens. Only keys actually read count. `data/proxy.rs` and `data/proxy/reads.rs` record which fields of a lazy map root were indexed. Shared cached children carry no trace. Ordinary eager tables and nested maps conservatively include all candidate paths under the observed parent. Inactive branches there can still redraw.
- A retained list disables refinement for the entire draw. Iteration, a missing path, nil, a collection used as a leaf, a type change or an exceeded bound requires a full key check. Only present scalar leaves can compare equal. Limits are 8 KiB source, 16 paths per view, six fields per path, 64 bytes per identifier and 1 KiB per string leaf. Map lookups use the existing ordered maps. No recursive subtree equality is added. The workspace's existing publication equality checks are unchanged.
- `workspace/render.rs::render_pass` and `workspace.rs::Versions::compare` share the current app snapshot by Rc. In `workspace/cause.rs`, only a changed non-built-in key can consult `Module::fields_unchanged`. It compares against the last real draw and memoizes a successful check for that revision. Dirty, style, window and all-key checks still apply. `workspace/capture/collect.rs::capture_slot` keeps strict key stamps because an edit can start reading a skipped sibling. Capture may return `Stale` until the next real draw.

## Synthetic replay

Run from the repository root. The two arms use the same test binary. Renaming the view parameter to `env` selects whole-key invalidation. Each arm times seven batches of 2,000 prebuilt publications through `Workspace::set_host`, alternating run order. The test checks view counts and the final text. The 80 padding fields force a lazy root.

```sh
export CARGO_TARGET_DIR=/tmp/moonframe-perf.FZC3B9eU/core CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
rail=/Applications/Sheprd.app/Contents/MacOS/sheprd
"$rail" chat rail run --name "Read regressions" -- cargo test --locked -p moonframe-core --lib -- \
  module::reads:: module::tests:: data::proxy:: tests::list_scoped:: workspace::capture:: \
  tests::view_context:: tests::revision_timeline:: tests::history:: tests::view_diagnostics:: tests::mods::
"$rail" chat rail run --name "Paired publication replay" -- cargo test --locked -p moonframe-core --lib \
  module::reads::tests::sibling_replay -- --ignored --nocapture --test-threads=1
```

Median µs per publication on Apple silicon, unoptimized test profile, with other builds sharing the machine. These are same-binary control measurements. Release performance, application coverage and frame timing remain unmeasured.

| Root and update | Whole key | Field reads | Views per batch, whole → field |
| --- | ---: | ---: | ---: |
| Eager, sibling only | 42.22 | 23.85 | 2,000 → 0 |
| Lazy, sibling only | 60.91 | 29.97 | 2,000 → 0 |
| Eager, name changes | 42.40 | 43.25 | 2,000 → 2,000 |
| Lazy, name changes | 61.05 | 63.98 | 2,000 → 2,000 |

The focused suite passed 144 tests with three ignored. The timed replay ran separately and passed. The scroll regression captures a root in a row closure, updates a sibling unused by the first window, then verifies a newly exposed row sees the new value.
