# V2 Track 18 · Secondary semantic actions

The bundled mods use the existing `ui.declare_action` and host APIs.
Discover a target with `Workspace::view_actions(owner, scope)`, then pass the
target and that catalog's revision to `invoke_action` with Operate permission.
Rediscover after a stale revision. A target is scoped to one owner.

| Owner | Actions | Existing behavior |
| --- | --- | --- |
| `looks` | `looks.tabs`, `looks.layout` | The tiles, nested samples and layout rows keep their public choice IDs. `stylesheet` and `auto` clear the corresponding override. Legacy `{look}` and `{layout}` messages still publish on `looks`. |
| `status` | `status.toggle`, `status.refresh` | The branch opens or closes the sheet. Its refresh icon sends exactly `"refresh"` to Git while open. Legacy `toggle`, `close`, draft and reply messages remain local. |
| `usage` | `usage.toggle`, `usage.select` | Widgets toggle the service sheet, including the error fallback. Tabs select a service only in an open multi-service sheet. Existing `{open}`, `{tab}`, `open` and `close` still work. |

Status and Usage keep only current bindings in module memory. Their opaque
IDs include a load epoch and a local counter. Repository replacement, host
or service replacement and sheet transitions retire affected bindings.
Updates check the current binding and guard again before acting. The host
checks namespace, permission, revision and unique enabled controls. The
public catalog omits labels, roots and service IDs. The separate accessibility
tree still names the displayed controls. No new subscriptions, timers or keys.

## Coverage and limits

- Rows and buttons carry declared availability and effects. Column tiles and
  tabs use the same immutable target for semantics and clicks. The current
  declaration API cannot attach explanation metadata to columns. These mods
  have no matching menu, shortcut or command palette entries.
- Status Commit, Push and submit, Usage Allow and its direct provider Refresh
  item stay outside discovery. Forge account, sign-in and external links,
  Skills and Herdr installs, Feedback and Feedback Window agent, microphone
  and window controls remain unchanged.
- History passes no selection handler to its graph. System is display-only.
  Editor and Terminal delegate controls to shared tab and pane components.
  Future focus and zoom actions need private pane identity and native focus
  tests. Drag, split, close and link forwarding remain unchanged.
- Tracks 8 and 10 cover shell toggles, Explorer root, DevTools Save, Changes
  refresh and diff close, and Activity refresh. File navigation, folder
  folding, edits, review and consent controls received no new exposure here.

## Headless reproduction

Run with the shared debug target and incremental compilation off. The tests
load the real Luau with synthetic data and a temporary shell. The benchmark
uses the same legacy messages in both workspaces. Set the baseline to an
unmodified copy of the app directory from the base revision.

```sh
just types app/mods
cargo test --locked -p moonframe-core --test secondary_actions
cargo clippy --locked -p moonframe-core --test secondary_actions -- -D warnings
MOONFRAME_SECONDARY_BASE=/path/to/base/app cargo test --locked \
  -p moonframe-core --test secondary_actions secondary_cost -- --ignored --nocapture
```

Median microseconds per update and checked view, same Mac, unoptimized test
profile, 21 alternating pairs of 40 messages after warm-up, base `20b90cfb4`.

| Operation | Before | After |
| --- | ---: | ---: |
| Looks joined / automatic | 2460.9 | 2506.6 |
| Status toggle / close | 199.0 | 224.1 |
| Usage open / close | 295.2 | 314.9 |

These timings exclude native rendering, provider work and presentation.
No live account, repository, keyboard focus or native window was exercised.
