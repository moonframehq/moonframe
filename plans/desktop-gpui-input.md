# Desktop 19 · GPUI input continuity

Run from the repository root on Unix with the locked dependencies cached.
The headless GPUI suite requires `markdown`, and these tests require `desktop`.

```sh
cargo test --offline --locked -j 3 -p moonframe --lib --no-default-features \
  --features desktop,markdown -- e2e::desktop_ e2e::input_caret e2e::secret_input \
  e2e::mod_window_focus e2e::focus_keys
```

On macOS the focused run passed 15 tests, with 727 filtered out. Cargo warned
that `rust-objcopy` could not load `libLLVM.dylib` while stripping debug info.
The test binary built and ran.

## What the tests establish

- [Cabinet transport](../crates/moonframe/src/e2e/desktop_transport.rs) opens Search
  after detaching the playback controls. The same editor stays focused through
  pause, seek to sample 72,000, closure of the detached window and resume.
  The test dispatches actions under the browser and transport owners and waits
  for Desktop provider state. It uses synthetic file data and controlled playback.
  Cabinet's Luau query ends at `🎵仮名xb`.
- [Blocked provider](../crates/moonframe/src/e2e/desktop_input.rs) waits for a
  native worker to enter a bounded channel wait before editing Sleeve note.
  Filter tracks disappears from both the mounted input lookup and AccessKit.
  Releasing the worker delivers a reply that remounts the filter once. The
  shell's exact change and reply log is `|🎵ab|ready|🎵仮名b|🎵仮名xb`.
- The same module switches an ordinary selection between two keyed fields.
  Note is absent while Filter receives `x`. Returning to Note restores the
  original entity, selection `1..3` and backward caret at byte 1. Typing `z`
  replaces `bc` in `abc`, leaving `az`.

Both composition cases use the mounted single-line GPUI entity. Left and
Shift-Left select `a` backwards in `🎵ab`. GPUI's `EntityInputHandler` marks
`かな` over that selection. The emoji occupies two UTF-16 units and four bytes.
The tests check the mark at UTF-16 `2..4`, inner selection at `3..4` (bytes
`7..10`), byte cursor 10, entity identity, focus handle and focused AccessKit
`TextInput` label. Committing `仮名` with no explicit replacement range clears
the mark and collapses the selection at byte 10. GPUI key dispatch then inserts
`x` before the trailing `b`.

[Inputs::sync](../crates/moonframe/src/input.rs) retains the editor by owner and
field ID. The unchanged Luau value and caret leave live edits alone. The mount
token gates focused lookup, and a returning field can request focus again.
These cases reproduced no host defect. Only tests and a test-only accessor
changed, so there is no runtime path to benchmark.

## Remaining native checks

With Cabinet playing and Search focused, use a Japanese IME to convert kana
inside existing text. Let playback advance while the candidate list is open.
Check candidate placement, conversion, Escape cancellation and Enter commit
without triggering Search shortcuts. Repeat while covering and revealing the
window. With VoiceOver or the platform screen reader, verify the focused name,
selection announcements and absence of hidden controls. Exercise actual window
activation separately when moving to detached controls.

Headless dispatch bypasses the OS input method and screen reader. The tests
keep the composing field mounted. They make no guarantee about preedit across
loss of first responder, removing that field, process restart or editor-kind
changes. Frame pacing, input-to-presentation latency, idle wakes and hidden
redraw counts still need instrumented native runs per [Desktop 19](desktop-next.md).
