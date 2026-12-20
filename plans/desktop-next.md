# Moonframe and Meridian · the first ten minutes

**Make computers feel personal again. Every application is also a construction kit.**

A musician is working on a record sleeve. They pull down the artwork screen,
borrow a recording from the studio underneath and leave its controls next to
the cover. They ask why a button disappeared, try a tighter layout, then undo
it without losing a sentence, a selection or a beat. Tomorrow the tools come
back in place and the recording waits for Play.

![Borrowing a recording between live screens](../design/desktop/pull-down.webp)

Amiga gave screens a physical relationship. BeOS let people take parts of
applications with them. NeXT made services available across apps. Smalltalk
made running software inspectable. The opportunity now is to describe an edit
in ordinary language, see the result on the live work and choose what to keep.
The person and the agent should see the same objects and permitted actions.
Understanding a control must never give an agent permission to change it.

## Starting point

Verified against Moonframe `3896f3c92` on 19 December 2026. The twelve
planned API changes have landed. The remaining work is to make them work
together, test the interaction with real windows and measure the result.
Numbers below describe the roadmap. GitHub PR numbers appear separately.

| Landed on main | What works | Where the boundary is |
| --- | --- | --- |
| [01–06](https://github.com/moonframehq/moonframe/pull/464) | Scoped objects, commands, isolated preview, verified offers, Unix playback peer and Cabinet → Player on GPUI and Rune | Explicit trusted Player binding. A helper plays one snapshot. |
| [File drag and drop](https://github.com/moonframehq/moonframe/pull/465) | Real local file exchange, native drops and authorized WAV preview | Native file dragging on Wayland needs GPUI. A virtual object needs an explicit export. |
| [07–09](https://github.com/moonframehq/moonframe/pull/468) | Wasm actions, application directory, shared shelf, synchronized detachable controls | Host registration is optional. The first mountable control is bundled. |
| [10](https://github.com/moonframehq/moonframe/pull/471) | Authorized collections, bounded pages, watch recovery and Cabinet selection | Treat an unprovable identity as gone when restoring. |
| [11](https://github.com/moonframehq/moonframe/pull/472) | Versioned sessions, private drafts, save conflicts, paused resume and Cabinet tabs | Hosts still have to opt in and place views. Access requires fresh authorization. |
| [12](https://github.com/moonframehq/moonframe/pull/473) and [v2](https://github.com/moonframehq/moonframe/pull/455) | Separate histories, explanation, review, verification and undo | Layout publishing in this example is confined to temporary projects. |

Start with the [API contracts](../docs/desktop-commands.md),
[undo and restoration](../docs/desktop-workflow.md) and
[paired example](../examples/player/README.md). These are working paths.
The pictures below are concept studies.

## Two tracks

Moonframe owns portable app contracts. Meridian owns screen geometry,
placement, focus and Linux session policy. Keep a single layout model and
two adapters. The single-window app can simulate a screen. Only a nested
session with ordinary clients can establish compositor behavior. A River
dependency belongs exclusively in the Linux adapter.

| ID | Depends on | Deliverable and gate |
| --- | --- | --- |
| 13 | 01–12 | An opt-in runtime joins trusted application discovery, registry and shelf. Two eligible players require a choice. Reload and exit invalidate stale grants. No manifest can authorize itself. |
| 14 | 13 | Launch one workbench with Cabinet, Player, Notes and shelf. Stage a WAV, select another file, play the original, edit a note and restart. Replacement fails safely. No secret paths or credentials in saved UI state. |
| M01 | Independent | Pure Rust model for logical coordinates, screen order, clipping, hit tests and explicit focus. Exercise overlap, resize, keyboard equivalents, drag reversal and removal mid-gesture. |
| M02 | M01 | Interactive Moonframe prototype with two live screens. Pull down the front one, act on the exposed area, cancel or rotate with keys. Text, selection and focus follow the same model as pointer hits. |
| M03 | M01 | Run a minimal window manager under nested River. Map, focus and close real clients, with no dependency on a Moonframe client or a real login session. Capture the protocol version and a reproducible smoke test. |

Work on 13 and M01 can start independently. M02 and M03 both consume M01.
Keep each review limited to its own change. Merge the two foundations before
their dependents, updating bases and retesting if ancestry changes.

## What follows

| Moonframe | Meridian |
| --- | --- |
| 15 · Generalize detachable controls to versioned local components with explicit state and commands. | M04 · Move and clip live client surfaces. Test popups, subsurfaces, fullscreen, scaled outputs and drag targets. |
| 16 · Restore multi-app sessions and placement without restarting playback, granting access or stealing focus. | M05 · Add the launcher, visible shelf and persistent mounted tools. |
| 17 · Put explanation, preview, review, verification and per-owner undo in the everyday UI. Define a safe project publishing boundary. | M06 · Attach the runtime to the session. Restart one app while others keep working. |
| 18 · Search scoped collections, applications, commands and objects. Revoked objects disappear from results. | M07 · Complete the full record-sleeve workflow with an ordinary Wayland client alongside Moonframe apps. |
| 19 · Verify keyboard-only use, accessibility, IME continuity, isolation and frame timing on GPUI and Rune. | Before everyday use, verify locking, suspend, portals, PipeWire, device changes, crash recovery and XWayland. |

## Acceptance run

1. Open Cabinet, choose a recording and expose the other screen. Repeat by keyboard.
2. Drag the recording across screens. The target receives only the chosen representation.
   Cancel once, then transfer. Playback starts exactly once and the editor keeps focus.
3. Detach the controls. Pause in one view, seek in the other and hide one.
   The hidden view does no redraw work. Closing it leaves playback running.
4. Edit a note, preview a layout change and approve it. Seek again and type more.
   Undo only the layout. Check both the text and playback position.
5. Change the file externally. Preserve the draft, offer a conflict choice and
   verify both copies. Kill a provider. Unrelated input must still work.
6. Restart the session. Restore permitted objects, placement, selection and text.
   Keep playback silent. Ask for fresh permission when needed.

Report what actually ran. A fake audio sink proves sample identity, not audible
output. A screenshot cannot establish frame pacing. Compare warm and cold
runs on the same hardware. Report input-to-draw and presentation separately,
p50/p95/p99, misses at 8.33 ms, idle wakeups and hidden redraws. Include a
covered window becoming visible and a blocked provider. If River cannot
support the gesture, document the failing case before evaluating Smithay.

[Workbench](../design/desktop/workbench.webp) · [Screens](../design/desktop/screens.webp) ·
[Cabinet](../design/desktop/files.webp) · [Controls](../design/desktop/replicants.webp) ·
[Review](../design/desktop/review.webp)
