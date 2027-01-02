# Export a Simple window as a Mac app

**First release, built.** [What was built](#what-was-built) lists where it
differs from this plan, what was measured and what is left. A creator chooses
**Saved UIs → … → Export Mac App…**, previews the app, then saves a DMG. A recipient drags the app into
Applications and opens it directly, even offline on a Mac that has never run
Simple. Edits survive quit and relaunch. The creator can ship an update by
sending a replacement DMG.

Keep **Install as App…** for the creator's local shortcut. Its
[launcher](../crates/moonframe-packages/src/launchers.rs) opens a
`simple://window/…` link to a live window in Simple. Export freezes one
saved revision and runs it in its own process. Keep **Share a .simple file**
as the small, editable option for people who already have Simple.

## Build the player once per Simple release

Ship a universal macOS executable with Simple, plus a matching library of
portable components, styles and a tiny shell. Simple assembles the app
locally from these files. Neither party needs a compiler, a package manager,
an account or a build service. The cost is a copy of the runtime in every
app and some extra bytes in Simple itself. Measure both before deciding
whether to offer an optional download on the creator's first export.

Build the player as a separate Cargo invocation with `moonframe/sealed` and
default features off. A combined build with Simple can unify dependency
features and pull chat back in. Inspect the resolved feature tree and actual
binary. Keep chat, agent helpers, the studio, plugin management, updates,
terminal engines and provider payloads out of the distribution.

Give the [sealed planner](../scripts/sealed_plan.py) a dedicated player
manifest. Planning against Simple itself scans its mods, includes providers
that always start and stages unrelated files. At release time, start with
empty toolbox and app directories. Copy in only their styles, the player
shell, the manifest and approved component sources in their original layers.
List public entry points in `components` under `[bundle]`. Let the planner
resolve transitive imports. Pass no packages. Use the same manifest to
generate the catalogue the exporter checks against.

In CI, require empty mod and provider selections, check features against
the player allowlist and compare the staged files with the expected
inventory, including files outside component directories. Fail if an
unexpected helper, plugin or provider slips in. Keep the Rust
[build](../scripts/bundle_sealed.py) on the release machines.

### What goes in the DMG

```text
Expenses.app/Contents/
  Info.plist
  MacOS/moonframe-player
  Resources/
    AppIcon.icns
    LICENSE
    app/                       Moonframe toolbox styles and components
    bundle/app/
      moonframe.toml           identity, title, version, single_instance
      icon.png                 runtime Dock and About icon
      main.luau                fixed player shell
      style.luau               Simple theme
      components/              approved Simple components
    content/
      window/                  saved main.luau, local components and style
      initial.json             optional values for first launch only
Applications → /Applications
```

Use the [existing sealed layout](../crates/moonframe-packages/src/paths.rs).
Resource discovery requires `Resources/app`. The packaged profile comes
from `Resources/bundle/app/moonframe.toml`. Neither source root contains
the creator's window. Never promote the window to the trusted shell or
copy the creator's profile into the bundle.

Use the existing UI-only `.simple` writer as the handoff **during export**.
Read it back with the existing bounded reader, require a window and an
empty conversation, unpack privately, then stage only the supported window
files and the optional seed. Rename the validated archive's `state.json`
to `initial.json`. Reject a sibling `content/state.json` in the finished
bundle to prevent automatic seed loading. This keeps ZIP handling and the
chat protocol out of the player and avoids extraction at every launch.
Ship one copy of the source. Anyone with the app can inspect it.

## Opening the app

Use a small entry point built on [Moonframe::starter](../crates/moonframe/src/launch.rs)
and its [entry handle](../crates/moonframe/src/launch/entries.rs). Validate
the packaged profile and content before opening a workspace. Reject missing
resources, unexpected executable content, symlinks and unsupported format
versions. Fail with a named error instead of falling back to the starter.
Do disk work on a worker, including entry registration and store startup.
Generate both icons from the same image. [Runtime icon lookup](../crates/moonframe-packages/src/paths.rs)
expects the PNG in the profile. Set `Moonframe::version` from the validated
manifest so [About](../crates/moonframe/src/dock.rs) displays the exported
app's version. Check it and the bundle ID against the plist.

V1 supports a single main window. Check the received layout metadata before
preview and again at launch. Reject shell-managed tabs, additional panes
and layouts without a main view. Tell the creator to move the content into
the main view. Tabs drawn inside that view by `app-workspace` work normally.
Use the [standalone mount props](../apps/simple/components/simple-body.luau)
in the trusted shell.

```luau
return mod {
    view = function()
        return ui.mount {
            "received:app", id = "shown",
            props = { shown = true, alone = true },
        }
    end,
}
```

Preserve the literal mount ID. [Sent state](../crates/moonframe-core/src/workspace/sent_state.rs)
uses relative keys such as `#shown` and `#shown/record-views#deals`. A
different ID can make a perfectly valid export appear to lose its data.

Register `content/window` with `entry_handle().add_received("app", window)`
after validating the bundle. Initialize storage before the first workspace
opens. Before applying the entries to the roots, call `set_on_mount`
with `received:app` and enable
`visible_mods_only(true)` on the builder. This lets the keyed instance
run without initializing a hidden singleton. Verify with
[`open_for_window`](../crates/moonframe-core/src/tests/entry_start.rs).
Headless checks intentionally load entries eagerly.

The [received window rules](../crates/moonframe-core/src/received.rs) apply
to the window and its children. It can read the theme and window, handle
local messages and keep state. Keep provider folders empty. Do not install
a command bridge or grant access to Simple's chats, credentials, files or
plugins. Enforce the offline subset at runtime too, including disabling map
tile requests that normal received windows can make. Luau confinement covers
the embedded window. It cannot establish the provenance of a native app.

## Export flow

1. In [Saved UIs](../apps/simple/components/saved-uis.luau), offer **Export
   Mac App…** beside file sharing when a matching player is installed. Reuse
   the [name and icon picker](../apps/simple/components/install-app.luau).
   Validate the trimmed title with the [manifest rules](../crates/moonframe-packages/src/packages/manifest.rs)
   before preview. Show an inline error for names such as “Sales & Marketing”.
   Only the trusted shell can start an export. Require a destination granted
   by the native save panel.
2. Default to **Use the app's built-in values**. Offer **Include saved
   values** with a review of the snapshot. Model these choices as a Rust
   enum so only the second can carry a seed. Both include readable source
   that can contain personal information and initial rows. Leave out the
   conversation, chat metadata, profile credentials and unsaved changes.
3. On a worker, capture the exact revision using the existing
   [saved revision checks](../crates/moonframe-chat/src/versions/share.rs)
   under the versions lock. Reject incomplete or stale revisions. Release
   the lock once the snapshot is private and immutable. Apply the board
   policy below before passing data to the [UI writer](../crates/moonframe-chat/src/copy/write.rs).
4. Resolve imports against local components and the approved catalogue.
   Visit each distinct component once and report cycles, missing or computed
   imports and unsupported operations with a location and a fix. Ship the
   whole approved catalogue for v1. Keep runtime restrictions in force for
   paths the checks miss. Surface errors in the window.
5. **Preview** runs the staged app with an isolated, disposable identity
   and store. Use the final player, library, window, icon and initial values.
   Bind approval to the snapshot revision, staged content and options.
   Invalidate it on any change. The preview owns its process and temporary
   directory. Stop and reap the process before removing its files, including
   on cancellation or partial failure.
6. Reserve the app identity and build as described below. Assemble the
   final app using the [Rust icon helper](../crates/moonframe-packages/src/bundle.rs)
   and a generated plist. Run the packaged check with a disposable store.
   Sign the finished app ad hoc for local testing before creating the DMG.
   Put the app beside an Applications link, run `hdiutil create` and then
   `hdiutil verify`. The [release script](../scripts/release/make-dmg.sh)
   needs Python packages and Swift. Use a plain Finder layout for local
   exports and test it on a Mac without developer tools.
7. Let publication consume only a verified image tied to the approved
   snapshot and reservation. Keep staging private on the destination volume.
   Run all file and process work off the UI thread. Wake the window on
   phase changes and completion.

### Excluding linked boards

Ordinary sharing [keeps matching inline board snapshots](../crates/moonframe-chat/src/versions/tests.rs).
For Mac exports reject live board dependencies in either mode. If the creator
includes saved values, inspect every part of the state map, including nested,
unmounted and obsolete parts. Reject a `diagram-board#…` part containing
a board reference or a `sent` snapshot, even if the board IDs match. Offer
to export without saved values or replace the linked board with local data.
Check again after reading the archive and on the final staged seed, including
for the developer packager. Leave ordinary sharing and unrelated fields
named `sent` alone.

### Verifying that edits survive

The existing [forgetful check](../crates/moonframe/src/kept.rs) targets
user mods in agent-building profiles. Add a player check for the received
window and its stateful children, including keyed instances. Fail export
when editable state opts out with `saved = false`, ignores previous values
or fails to load or serialize. Reuse the [core restore diagnostic](../crates/moonframe-core/src/workspace/kept.rs)
with the actual standalone props. Exercise an edit, save, close and reopen
in the disposable preview store. Compare the edited values after restore.
A successful first render proves little about persistence. Tell creators
which paths were exercised and let them test the rest in preview.

### Distribution

An image passing verification
does not establish that a downloaded app will pass Gatekeeper. Treat
Developer ID signing and notarization as a separate distribution step.
Never sign arbitrary creator code with Moonframe's release credentials.

## Identity and publication

Use a random UUID for the app, `player-<lowercase-uuid>` for the profile
and `dev.moonframe.app.player-<lowercase-uuid>` for the bundle ID. Persist
the UUID in the creator's private [saved UI record](../crates/moonframe-chat/src/versions/saved.rs).
Keep it through edits and renames. A reused saved slot, new bookmark or
import gets a fresh UUID. **Export as New App** creates a separate record,
leaving the original's update path intact. Keep this metadata out of
shared snapshots. Track the app version, build number, player release and
content format separately.

An image rename and a bookkeeping write can fail independently. Model
the pending phases as a Rust enum keyed by a unique export ID. Only
the verified variant carries the digest and can authorize publication.

- **Reserved.** Under the versions lock recheck the approved revision,
  allocate or reuse the UUID, reserve the next build number and persist
  the pending record atomically. Refuse a second export for that app while
  one is pending. Release the lock before packaging. Never recycle a
  reserved number. Clear an abandoned reservation on restart if it never
  reached verification. Cancelled builds may leave gaps.
- **Verified.** Recheck the revision and reservation under the lock. Persist
  the destination and verified image digest before publishing. Defer edits
  and deletion of this bookmark during the final rename and bookkeeping
  update. Release the lock before filesystem work on the destination.
  Publish with an atomic rename that respects the save panel's overwrite
  grant. If the destination changed since approval, stop for a new choice.
- **Published.** Record success and clear the matching reservation in one
  atomic update. On restart, reconcile a pending verified export against
  the destination digest. Finalize a match without republishing. If the
  destination is inaccessible or differs, report the uncertainty and
  preserve the existing file. Let the creator retire the reservation
  without reusing its build number. Never overwrite a file on recovery.
  Clean up private staging on cancellation, failure and recovery.

## Recipient storage and activation

Acquire the per-profile [instance lock](../crates/moonframe/src/instance.rs)
on a worker before opening the store. Treat lock errors as startup errors.
A second launch requests activation and exits. Keep the existing profile
isolation, but replace the player's [inbox polling](../crates/moonframe/src/app/hub.rs)
with event-driven activation. Subscribe before draining queued requests,
read them on a worker and deliver activation to the UI when a window is
ready. Coalesce duplicate requests. Do not start the
[400 ms timer fallback](../crates/moonframe/src/launcher/again.rs).
If the listener fails, report it and offer retry.

### Initialize every part once

[Workspace restore](../crates/moonframe-core/src/workspace.rs) falls back
to sent values for missing keys and only saves instantiated parts. A tab
that has never opened still needs its initial records.

1. Open the profile's [SQLite store](../crates/moonframe-store/src/lib.rs)
   off the UI thread and require `Store::writable()`. A newer schema, an
   unreadable store or a missing writer must prevent editing. Never fall
   back to a fresh workspace on a read error.
2. Before opening the workspace, perform a single write transaction. For
   a new store validate the bounded seed, translate all relative part keys
   with the core state key rules and insert all parts plus a private
   initialization marker, even if no seed was supplied. For example,
   `#shown/record-views#deals` becomes
   `mod:received:app#shown/record-views#deals`. Reject malformed or
   duplicate keys. Roll back on any error. A nonempty unmarked store
   needs explicit recovery before initialization.
3. With a marker present, skip the seed entirely, even for missing parts.
   [Entry registration](../crates/moonframe-core/src/entries.rs) looks for
   `state.json` next to the window. Keeping that path absent ensures a
   deleted record or new component cannot inherit a later export's seed.

Keep records outside the bundle and preserve component IDs and field keys.
V1 supports compatible replacements only. A schema break requires a new
app or a migration with backup and rollback.

### Confirm durable saves

Keep [Persist](../crates/moonframe-core/src/persist.rs) for workspace state.
Add fallible initialization, reads and commit acknowledgements for the
player. The current [SQLite adapter](../crates/moonframe/src/persist/sqlite.rs)
can discard open errors, and the [writer](../crates/moonframe-store/src/writer.rs)
can acknowledge a flush after a failed commit. Distinguish missing records
from read failures. Preload restored values off the UI thread and propagate
errors before a default value can replace existing data.

Track the latest pending value per key and acknowledge a generation only
after a successful commit. An older acknowledgement cannot clear a newer
edit. On failure keep unsaved edits in memory, pause further edits and
show a retry action. Close asynchronously after the final commit succeeds
or the user explicitly discards unsaved edits. Release pending buffers
after acknowledgement or discard and shut down the writer on a worker.

## Evidence from the headless experiment

On Linux at `b9776672a`, a temporary harness used the existing
[example test helpers](../crates/moonframe-core/src/tests/simple_examples.rs).
It followed literal imports recursively with
[sealed_luau.references](../scripts/sealed_luau.py), resolving Simple's
components over the toolbox. Neither window required a provider or a
computed import in this scan.

| Example | Components | Component source bytes | Check after reopening |
| --- | ---: | ---: | --- |
| [Sales pipeline](../apps/simple/examples/leads/window/main.luau) | 11 | 92,026 | The renamed deal still showed “New Company”. |
| [Timesheet](../apps/simple/examples/hours/window/main.luau) | 21 | 173,207 | Changing Sketches to 6 hours brought Finch Coffee's total to 8. |
| Combined, deduplicated | 25 | 205,416 | Both passed with the same library. |

The original harness used `ui.mount { "received:app", id = "shown" }`
without the standalone props. To repeat it, stage the union of those
imports in their original layers, both stylesheets and that minimal shell. Open
`Roots::bundled` with no packages, register one example's `window/` with
`Entries::add_received`, and apply the entries. Use `Workspace::open_with`
with the tests' in-memory `Persist`. Exercise the controls in light mode,
drop the workspace, then open it in dark mode with the same store. Check
the view tree, problems, outgoing messages and host requests. No Simple
shell, chat service or provider files were present in the staged roots.

In a separate staging check, the full Simple configuration selected 436
components, 25 providers, 25 mods and 41 features. With filtered inputs,
the revised shell and the following manifest entry, the planner selected
exactly the two examples' combined component set, no providers, no mods
and no additional features. The staged inventory matched the component
files, two stylesheets, shell and manifest.

```toml
[bundle]
components = [
  # keep-sorted start
  "app-workspace",
  "data-dashboard",
  "record-db-editor",
  "record-db-store",
  "record-views",
  # keep-sorted end
]
```

The byte counts exclude styles, windows, assets and native code. Staging
checks file selection only. The revised shell, SQLite process restart,
an exported snapshot and native macOS launch still need end-to-end tests.

## Implementation order and acceptance

1. **Prove the installed app first.** Add a minimal sealed player target
   and a developer-only packager for a UI-only `.simple` file. Make the
   two headless cases permanent fixtures. Package both examples, mount the
   DMG, copy out the app, eject the image and launch offline on a clean Mac.
   Verify Finder and Dock icons, About version, identity, both appearances
   and edits across a process restart. Check that a second app can run
   beside the first. Confirm the installed bundle stays read-only.
2. **Exercise failure and update paths.** Run the cases below against
   the packager and player before exposing export in Simple.
3. **Put export in Simple.** Ship the matched player and component catalogue,
   add the export sheet, review and preview, then repeat the clean-Mac test
   using only the installed Simple app to create the DMG. Measure Simple's
   size increase, player bytes per architecture, compressed DMG size, export
   time and cold first paint. Trace idle frames, periodic wakeups and UI
   thread file operations. Require zero polling and no idle draws. Record
   the machine, build and runs before setting size and latency budgets.
4. **Expand from observed demand.** Track which capabilities block real
   exports. Consider local images, specific connectors with recipient-owned
   authorization, optional agent support, a remix action and hosted updates
   separately. Each changes what the recipient must trust or install.

### Required regression cases

Run storage and packaging cases with the developer packager. Repeat the
publication and preview cases through Simple once the export sheet exists.

| Scenario | Expected result |
| --- | --- |
| Initialize with and without a seed, then interrupt the transaction | All parts and the marker commit together or none do. Retry succeeds. |
| Leave Expenses unopened, quit, then install an update with changed seed data | Expenses retains its original values. Edited deals survive, deleted data stays deleted and new parts receive no replacement seed. |
| Fail a read, use a newer database, exhaust disk space or fail the final commit | No silent reset. Editing requires a writable store. A failed save remains pending through retry. |
| Include a linked board, a matching or stale snapshot, or an orphaned board part | Reject the affected export. Inspect staged contents with saved values off. Preserve unrelated fields and ordinary sharing. |
| Open a props-sensitive main view, a [tabs-only copy](../crates/moonframe-core/src/tests/simple_saved/received.rs) and a pane layout | The main view gets both flags. Unsupported layouts fail before preview. No hidden singleton starts in the player window. |
| Supply malformed files, a missing component or a provider request | Fail closed with a useful message. No provider starts. |
| Discard previous edits in `init` or declare editable state unsaved | The player check rejects both fixtures. The two working examples restore the actual edits. |
| Race two exports, cancel, lose access to the destination or crash just after rename | No duplicate build, stale overwrite or lost identity. Recovery recognizes an already published image. |
| Rename an app, fork under the same title or edit the preview | The rename keeps its data. The fork has an independent store. Preview edits never ship. |
| Launch twice during startup, then leave the app idle | One writer, one visible window and no recurring inbox reads. |
| Enter an invalid app name, then correct it | Show the manifest error inline. Only a valid title can reach preview. |

## What was built

[Send a UI as a Mac app](../docs/mac-apps.md) tells creators how to use it.

| Part | Where |
| --- | --- |
| Identity, seed and bundle format, read by both sides | `crates/moonframe-player-kit` |
| The player, and its launch, save and error windows | `crates/moonframe-player`, `crates/moonframe/src/player` |
| The store with acknowledged saves | `crates/moonframe-store/src/durable.rs` |
| Scanning, staging, checking, preview and the disk image | `crates/moonframe-export` |
| Reservations, builds and recovery | `crates/moonframe-chat/src/versions/apps` |
| The sheet and the player's shell | `apps/simple/components/export-app.luau`, `apps/simple-player` |
| The kit in Simple's bundle and releases | `scripts/player_kit.py` |

It differs from the plan in two places:

- **The command is in the saved UI's own menu**, beside **Share…**.
- **The identity and build are in `content/export.json`**, not in
  `moonframe.toml`, which refuses tables it does not know.

### Measured on 2 January 2027

An arm64 release kit on an Apple silicon Mac that was also building. Take the
times as rough.

| What | Sales example | Timesheet example |
| --- | --- | --- |
| Disk image | 18.7 MB | 18.3 MB |
| Installed app | 54 MB | 54 MB |
| Export, with the check | 9 to 11 s | 9 to 11 s |
| Context switches while idle | 10 to 12 in 10 s | 10 to 12 in 10 s |

The player's executable is 53.3 MB for arm64, and the kit adds about that much
to Simple. The installed app stayed unchanged through use.

### Left to do

- Try a Mac that never ran Moonframe, an Intel Mac, and a notarized Simple
  from a release.
- Measure the cold first paint, and the size of a universal player.
- Set the size and time budgets from those numbers.
