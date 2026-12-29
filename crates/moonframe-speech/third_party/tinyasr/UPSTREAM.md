# Vendored TinyASR

- **Upstream repository:** https://github.com/dkaraush/tinyasr
- **Commit:** `c2e03f2644` (29 December 2026)
- **License:** Apache-2.0 (`LICENSE`)

It is copied here because neither usual way works yet: the only release on
crates.io, 0.1.0, is GPL-3.0 and an older API, and the repository carries
1.3 GB of models that Cargo would fetch with it. Once a release under
Apache-2.0 is on crates.io, depend on that and delete this folder.

## Changes

The code of the files kept is upstream's. These are left out: the models, the
C API (`ffi.rs`), language identification (`lid/`), the runtime without `std`
and the web demo, with their lines and example in `lib.rs`.

`kernels.rs`, `model.rs` and `tinypar.rs` are cut between items into files of
less than 1,000 lines, put back together with `include!` and marked with a
`Moonframe:` comment. The largest `impl Model` is closed and opened again
where it is cut. `lib.rs` has `#[rustfmt::skip]` on each module, to keep
upstream's formatting.

To take a newer commit, copy the files again and make the same cuts.
