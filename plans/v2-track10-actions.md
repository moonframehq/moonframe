# V2 Track 10 · Shared semantic actions

The shipped Changes sidebar and Developer Tools Activity mod use
`ui.declare_action` for three operations. Each checked control supplies
its own local message. The mod rechecks availability during update.

| Owner | Action | Target | Behavior |
| --- | --- | --- | --- |
| `changes` | `changes.refresh` | `sidebar` | Look again sends one Git refresh. The existing Looking… spinner exposes a disabled action until Git publishes, including an unchanged publication. |
| `changes` | `changes.close_diff` | `diff-<generation>` | Close the diff sends `diff = false` once. Discover the current target each time. Selection changes and withdrawn diffs invalidate queued close messages. |
| `devtools-activity` | `devtools_activity.refresh` | `log` | Both Refresh controls ask for a read-only snapshot with the current filter. The control disappears on Memories and Tailor. |

The Changes file paths remain private to the existing selection and Git
messages. Public targets contain no file or repository names. Activity
refresh exposes no event content, consent changes, logging mutations or
agent operations. Hosts retain their existing permission and revision
checks. A client must rediscover after a stale revision.

Existing string messages remain accepted. The Developer Tools parent
continues to send exactly `"refresh"`, the message allowed by the runtime
when Activity opens or changes placement. That route also refreshes other
sections. No shell menu, shortcut, focus handler or shared API changes.

## Headless regression checks

`crates/moonframe-core/tests/sidebar_actions.rs` loads the shipped mods and
components under a temporary shell without persistence. Synthetic Git and
Activity publications exercise checked clicks, semantic invocation, public
catalogs, disabled and stale targets, parent dispatch and exact outgoing
requests. No Git worker, activity database or native window is needed.

```sh
cargo test --locked -p moonframe-core --test sidebar_actions
just types
```

Native focus, visual appearance and frame timings require separate host
verification. The declarations introduce no timers or background work.

## Refresh benchmark

On macOS, a release build compared the previous and current Changes
modules in the same process. A refresh followed by an equal Git publication
took 264.8 µs before and 271.4 µs after at the median (+6.6 µs). This
includes dispatch and the Luau view, with no renderer or Git process.
The fixture warms both workspaces, then alternates order over 21 pairs
of 100 cycles. Run against an unmodified baseline app directory.

```sh
MOONFRAME_SIDEBAR_BASE=/path/to/baseline/app cargo test --locked --release \
  -p moonframe-core --test sidebar_actions refresh_cost -- --ignored --nocapture
```
