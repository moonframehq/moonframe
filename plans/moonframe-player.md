# Export a Simple window as a Mac app

**Proposed first release.** A creator chooses **Saved UIs → Share… → Export
Mac App…**, previews the app, then saves a DMG. A recipient drags the app into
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
terminal engines and provider payloads out of the distribution. Reuse the
[sealed planner](../scripts/sealed_plan.py) at release time to collect the
approved component library. Its per-app [build](../scripts/bundle_sealed.py)
compiles Rust, so running it on the creator's machine would defeat the goal.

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
      main.luau                fixed player shell
      style.luau               Simple theme
      components/              approved Simple components
    content/
      window/                  saved main.luau, local components and style
      state.json               optional initial values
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
files and the optional seed. This keeps ZIP handling and the chat protocol
out of the player and avoids extraction at every launch. Ship one copy of
the source. Anyone with the app can inspect it.

## Opening the app

Use a small entry point built on [Moonframe::starter](../crates/moonframe/src/launch.rs)
and its [entry handle](../crates/moonframe/src/launch/entries.rs). Validate
the packaged profile and content before opening a workspace. Reject missing
resources, unexpected executable content, symlinks and unsupported format
versions. Fail with a named error instead of falling back to the starter.
Do disk work on a worker, including registration, which reads the seed.

Register `content/window` with `entry_handle().add_received("app", window)`.
The entire trusted shell can start as

```luau
return mod {
    view = function()
        return ui.mount { "received:app", id = "shown" }
    end,
}
```

Preserve the literal mount ID. [Sent state](../crates/moonframe-core/src/workspace/sent_state.rs)
uses relative keys such as `#shown` and `#shown/record-views#deals`. A
different ID can make a perfectly valid export appear to lose its data.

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
   Only the trusted shell can initiate an export. Require a destination from
   the native save panel. A generated window cannot ask to write an app.
2. Default to **Use the app's built-in values**. Offer **Include saved
   values** with a review of the snapshot. Say explicitly that both modes
   include source, which may contain personal information and initial rows.
   Never promise empty records. Both example windows define rows in Luau.
   Leave out the conversation, chat metadata, credentials from the profile,
   unsaved changes and linked board contents.
3. On a worker, reuse the [saved revision checks](../crates/moonframe-chat/src/versions/share.rs)
   and [UI writer](../crates/moonframe-chat/src/copy/write.rs). Omit state
   before serialization unless requested. Under the existing versions lock,
   capture the exact revision into private staging. Release the lock before
   preview, bundling or disk image creation. Surface omissions and stop on
   missing dependencies, interrupted updates or stale revisions.
4. Check all imports against window-local components and the shipped
   catalogue. For v1 ship the small approved catalogue whole. Reject
   unresolved or computed imports and known unsupported operations with
   the file, line and a fix. For example, “This window reads a shared board.
   Save a local copy of the board before exporting.” Static checks and preview
   cannot exercise every Luau branch. Keep runtime restrictions in force and
   report unsupported actions visibly. Never silently enable a provider.
5. **Preview** runs the staged app with a throwaway identity and state
   store, using the same player, resources and seed as the final export.
   Closing preview discards edits. Recheck the revision before publishing.
   Any change to content or options invalidates the preview.
6. Write the final app in private staging. Use the [Rust icon helper](../crates/moonframe-packages/src/bundle.rs),
   a generated plist, and an Applications link. Run the packaged app's
   headless check, then create a compressed image with the system's
   `hdiutil create` and verify with `hdiutil verify`. The
   [release script](../scripts/release/make-dmg.sh) installs Python packages
   and invokes Swift, so reserve it for CI. Start with a plain Finder layout.
   Test the local path on a Mac without developer tools.
7. Stage the image on the destination volume and publish by atomic rename
   after verification, respecting the save panel's overwrite decision.
   Clean up after failure or cancellation. Run processes and disk operations
   away from the UI thread. Wake the UI on phase changes or completion.

Keep ad hoc signing for local development. An image passing verification
does not establish that a downloaded app will pass Gatekeeper. Treat
Developer ID signing and notarization as a separate distribution step.
Never sign arbitrary creator code with Moonframe's release credentials.

## Identity and updates

Generate a random UUID on first export and persist it in the creator's
private [saved UI record](../crates/moonframe-chat/src/versions/saved.rs).
Use `player-<lowercase-uuid>` for the profile and
`dev.moonframe.app.player-<lowercase-uuid>` for the bundle ID. Keep the
identifier across edits, renames and re-exports. Saved slot numbers can be
reused after deletion. A new bookmark, import or **Export as New App**
gets a new identity. Keep export bookkeeping out of shared snapshots.

Use the existing per-profile store and single-instance handling. A second
launch activates the existing window. Two exports with identical titles
and different IDs must have independent data. Keep the app's version, the
player build and the content format version separate. Advance the app build
on successful export and bind the player and its library to the same release.

[Workspace restore](../crates/moonframe-core/src/workspace.rs) looks up
each persisted part before falling back to the supplied seed. That means a
new component could unexpectedly pick up an update's sample data. Supply
the seed only on first initialization of the store. Record initialization
alongside the first successful durable save. Preserve stable component IDs
and field keys. V1 supports compatible replacements only. For a schema break,
offer a separate app or require an explicit migration with backup and rollback.
Keep local records outside the app bundle.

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

To repeat the experiment, stage just the union of those imports in their
original layers, both stylesheets and the shell above. Open
`Roots::bundled` with no packages, register one example's `window/` with
`Entries::add_received`, and apply the entries. Use `Workspace::open_with`
with the tests' in-memory `Persist`. Exercise the controls in light mode,
drop the workspace, then open it in dark mode with the same store. Check
the view tree, problems, outgoing messages and host requests. No Simple
shell, chat service or provider files were present in the staged roots.

These numbers exclude styles, the windows themselves, assets and native
code. The experiment tested core behavior with an in-memory store. A real
process restart with SQLite, an exported snapshot and a macOS launch remain
to be tested.

## Implementation order and acceptance

1. **Prove the installed app first.** Add a minimal sealed player target
   and a developer-only packager for a UI-only `.simple` file. Make the
   two headless cases permanent fixtures. Package both examples, mount the
   DMG, copy out the app, eject the image and launch offline on a clean Mac.
   Verify identity, Dock icon, About, quit and relaunch, both appearances
   and editing. Check that a second app can run beside the first.
2. **Exercise failure and update paths.** Test seed on/off, renamed app,
   same-title fork, new component on update, missing dependencies, provider
   attempts, malformed snapshots, interrupted export and an unavailable
   destination. Confirm the bundle stays read-only, a replacement preserves
   recipient edits and no preview state enters the installed app.
3. **Put export in Simple.** Ship the matched player and component catalogue,
   add the export sheet, review and preview, then repeat the clean-Mac test
   using only the installed Simple app to create the DMG. Measure Simple's
   size increase, player bytes per architecture, compressed DMG size, export
   time, cold first paint and idle frames. Record the machine, build and runs
   before setting budgets.
4. **Expand from observed demand.** Track which capabilities block real
   exports. Consider local images, specific connectors with recipient-owned
   authorization, optional agent support, a remix action and hosted updates
   separately. Each changes what the recipient must trust or install.
