# What would let Cabinet replace Finder?

Field notes from Finder 27.0 (1865), macOS 27.0.1 (26A434), 2026-12-15.
[Evidence index](../scripts/finderbench/finder-1865.tsv) ·
[Reproduce](#reproduce-the-evidence) · [Daily-use trials](#daily-use-trials) ·
[Existing performance plan](cabinet-next.md)

**Start with one round trip.** Copy a selection from Finder, paste in Cabinet,
rename one file, undo, move another to Trash, restore it, then drag the result
into another app. Do that across two folders without losing your place. The
four view modes already exist. This round trip exposes the reasons someone
would still have to switch back, and the cases where they could lose data.

The original inspection used static analysis and a comparator experiment.
Later interoperability trials used Finder in an isolated macOS VM with
generated files and its own pasteboard. The trials do not establish full
behavioral parity or compare Finder and Cabinet frame rates.

## Implementation status

The comparisons marked **Cabinet** below describe the original inspection.
This first implementation covers part of the round trip. See the
[Cabinet guide](../apps/cabinet/README.md#moving-files-and-getting-back)
for shortcuts and recovery limits.

| Workflow | Implemented | Remaining gap |
| --- | --- | --- |
| Copy and move | Staged copies, macOS metadata, progress, cancel, Keep Both, Skip, regular-file Replace, per-item results and Retry Unfinished | Recursive folder merges, apply-to-all choices and byte-level resume |
| Exchange files | macOS GPUI file URLs, Copy as Pathname, grouped outbound drags, folder and sidebar targets, Option-copy, volume-aware drops, drag badges, spring loading and incoming file promises | Outgoing promised files and broader third-party trials |
| Recover a change | Session undo and redo for renames, same-volume moves and verified Trash batches. Put Back restores selected items or the latest batch | Recovery across launches, external Trash origins and cross-volume undo |
| Open items | macOS GPUI package detection, Show Package Contents, one-time Open With, alias resolution and Show Original | Set default apps and define multi-open behavior |
| Navigate | Finder-style numeric tie breaks, ⌘O, ⌥⌘A, ⇧⌘A and ⇧⌘U, tabs, independent windows, per-folder settings, type-to-select, path completion and expandable rows | Reconcile changed row positions without selecting replacements |
| Review files | System Quick Look for documents, photos and video on macOS GPUI, multi-selection preserved, rapid preview requests coalesce and [unchanged native rows are reused](#native-row-reuse) | Foreground input-to-screen measurements and camera-specific RAW coverage |

The [native clipboard tests](../crates/moonframe/src/natives/file_clipboard.rs)
use private AppKit pasteboards and temporary files. The filesystem provider
requires an explicit `file_exchange` writer. Only that module can publish
file URLs or request a paste. Clipboard contents stay out of the listing.
The [drag resolver](../crates/moonframe/src/render/carry/files.rs) reads the
live selection when leaving the window so each row stores only its own path
and kind. The [Cabinet tests](../crates/moonframe-fs/src/ui_tests.rs) check
the payload and folder targets in all four views.

### macOS handoff trial, December 16

In a separate desktop VM running the GPUI Cabinet profile, compare the
received files byte for byte. The following checks passed with temporary
files. The [navigation tests](../crates/moonframe-fs/src/navigation/tests.rs)
exercise the provider and real Luau modules without driving the desktop.

* Copy from Cabinet and paste in Finder, then reverse directions. Finder
  supplied a file reference URL. Resolve the reference at paste time. The
  private pasteboard test also checks rename and deletion before paste.
* Drag a PDF to the Finder desktop. In the other direction, use ⌘T, then
  drag from Finder onto a folder without clicking Cabinet first. Hold
  through the spring delay, drop inside, and verify the copy. Repeat and
  press Escape. The original folder returns and no copy appears. A keyboard
  shortcut previously suppressed GPUI hover hit testing until a mouse move.
* Drag inside Cabinet and hold over a folder. Check the Move indicator
  and verify that the file ends up in the opened folder.
* Drop a live AppKit NSFilePromiseProvider onto Drop attachments. Check the
  contents written by the provider inside the new Received Files folder.
* Navigate a second window into a subfolder and close it. Check the first
  window's tabs. Type a filename prefix, press Space and step through
  PDF, DOCX and HEIC previews. RAW and movie formats have routing tests.
  The Office round trip with a separate editor remains outstanding.

## Where I would spend the next releases

| Order | Deliverable | Exit condition |
| --- | --- | --- |
| 1 | Trustworthy local operations | A failed or canceled job reports exactly what happened. Undo never overwrites a new occupant. Copy preserves document metadata. |
| 2 | Interoperate with other apps | File URLs in and out, modifier-aware drops, package opening and a real Open With chooser work on actual apps. |
| 3 | Keep the user's place | Independent tabs, folder settings, keyboard navigation, stable selection and history survive refresh, rename and backtracking. |
| 4 | Preview at navigation speed | Immediate highlight, bounded reads during repeats, system file formats, no stale preview and no unintended downloads. |
| 5 | Find and organize | Jump completion, scoped live search, working tags, editable favorites, bulk rename and archive workflows. |
| 6 | Broaden storage support | Removable media, remote mounts and File Provider failures are understandable and recoverable. Keep unsupported operations explicit from day one. |

Cabinet's Shelf, folder covers, developer tools, local catalog and storage map
are reasons to stay. Keep them available alongside ordinary file operations.
Treat desktop ownership, Dock integration and Apple's account-specific sharing
as separate products. A useful daily browser can coexist with the system shell.

### Evidence and scope

The installed universal executable is 26,124,400 bytes. The arm64e slice is
13,116,272 bytes at offset 16,384. The arm64e.x1 slice is 12,984,432 bytes
at offset 13,139,968. The TSV records SHA-256 for the universal file and
compiled menu. Addresses below are unslid arm64e virtual addresses.

* **Code** means instructions at a method entry or a direct branch to an
  import or Objective-C selector stub. A selector alone does not identify
  the receiver, establish reachability or tell us which thread it runs on.
* **Metadata** means a class, selector, string, linked library, entitlement,
  scripting declaration or resource. These are useful leads. A menu may be
  hidden, relabeled, populated dynamically or enabled only for a certain item.
* **Cabinet** refers to the working tree based on c26410440382, including
  pending browser and preview changes. The shell and browser source hashes
  began 091b57a3e19c and 33e42093f5fb. Check current code before filing gaps.
  Paths below use [shell](../apps/cabinet/main.luau),
  [browser](../apps/cabinet/mods/browser/main.luau) and
  [fs](../crates/moonframe-fs/src/).

## 1. Make writes reversible and explain partial failures

**Code.** Finder calls _NodeDSCreateOperation_v2 at 0x1000aa04c and
0x1000dd5e0, _NodeCancelOperation at 0x10029e51c and _NodeInlineProgressCancel
at 0x100668bdc. There are separate calls to obtain a resumable source path
and abort a resumable copy. _NodeCopyOriginalPath at 0x1000e9538 sits near
the Trash/Put Back handler at 0x1000e9600. The resources include a progress
window, status and error views. English resource keys CP2, DU2, MV2, GF5 and
N75 cover undo for copy, duplicate, move, grouping and tag edits. This does
not establish a universal undo policy or a particular on-disk journal.

**A recoverable rule.** At 0x1002c17f8 the conflict controller's
leftButtonIsSkipButton returns false for a hidden left button. Otherwise
it returns equality of optionKeyDown and showKeepBothByDefault (XOR then
invert). The title code calls this predicate at 0x1002c16d8 and the click
handler calls it at 0x1002c19b8. A modifier changes the action as well as
the label. The task supplies the default. There is no single global default
implied by this routine.

| Visible left button | Option up | Option down |
| --- | --- | --- |
| Keep Both by default | Keep Both | Skip |
| Skip by default | Skip | Keep Both |

**Cabinet.** [ops.rs](../crates/moonframe-fs/src/ops.rs#L68) checks for
an existing target before rename. Copy and move use unique paths. A name
can become occupied between checking and renaming. Copy creates files
exclusively, but the recursive path at line 300 streams bytes and restores
permissions without an explicit pass for tags, extended attributes, resource
forks, ACLs or original timestamps. Cross-device move can remove the source
after that copy. On macOS Trash targets home/.Trash even for other volumes
(lines 161, 275). [Transfer preflight](../crates/moonframe-fs/src/ops/transfer.rs#L55)
checks the batch and drops nested sources. A later item can still fail after
earlier ones succeeded. [Workers](../crates/moonframe-fs/src/workers.rs#L33)
discard successful destination lists. The browser tracks one last_move and
can restore the whole list on a provider error (browser 386–394).

**Build in this order**

1. Give each operation a job ID, ordered source identities, destination,
   collision decisions and per-item outcomes including actual final URLs.
   Report queued, preparing, transferring, waiting for decision, canceled,
   failed and complete. Separate unknown totals from zero. Coalesce visible
   progress. Retry only the unfinished items belonging to that job.
2. Use an exclusive commit at the destination. Revalidate both source and
   destination at commit. Stage copies on the target volume, preserve metadata
   and symlinks, verify the result before source cleanup. Preserve a completed
   target on cleanup failure. Never treat recursive merge as replace. Offer
   Skip, Keep Both and Cancel first. Add Replace only with explicit recovery
   semantics. Scope “apply to all” to this job and conflict type.
3. On macOS use [FileManager.trashItem](https://developer.apple.com/documentation/foundation/filemanager/trashitem%28at%3Aresultingitemurl%3A%29)
   and retain the returned URL and original parent for Cabinet's own Put Back.
   A volume without Trash gets a clear failure. Never silently fall back to
   permanent deletion. Verify Finder's own Put Back separately. It may depend
   on state unavailable to Cabinet.
4. Start with session undo/redo of rename, move, Trash and new empty folder.
   Invert successful outcomes only, in reverse order. Check identity, content
   version and destination occupancy again. Refuse to delete an edited copy
   or a folder someone filled. Keep text-field undo local. Add persistent
   recovery only after defining retention, privacy and crash reconciliation.
5. Add batch rename with a preview, stable display order and duplicate checks
   across the whole selection. TBulkRenameController at 0x1002ed574 receives
   the row and names to check. Add Text, Replace Text and sequential formatters
   exist. Cover case-only changes, cycles, compound suffixes and dotfiles.
   The current context menu disables plural rename and duplicate even though
   browser 500 loops over selections for duplicate. Resolve availability once
   for the keyboard, main menu and context menu.

## 2. Cross the app boundary

**Code and metadata.** Menu objects 8, 740, 38 and 956 bind Copy, Paste,
Move Items Here and Copy as Pathname. There are separate pasteboard writers,
a drag controller that takes allowed operations (0x10006b548), spring-loading
handlers, and a promise receiver with node-added and completion callbacks
(0x100082168) and asynchronous waiting (0x100082584). A drag can promise a
file that does not yet exist. A folder under the pointer can open before
the drop.

**Cabinet.** Browser 519–540 copies paths into state.clipboard. An external
copy cannot supersede that private selection. Shelf staging already provides
a deliberate private list. Moonframe has a [file paste path](../crates/moonframe/src/paste.rs#L31)
and [end-to-end coverage](../crates/moonframe/src/e2e/paste.rs#L49) for
ExternalPaths. Start there. Verify dispatch precedence with the Edit menu
and a focused text field. Only file URLs should authorize a file operation.
A bare string that looks like a path is text.

* Write one file URL per item, read the current pasteboard at invocation
  using [file-only URL options](https://developer.apple.com/documentation/appkit/nspasteboard/readingoptionkey),
  and keep Copy as Pathname a separate text action. Never move stale internal
  paths when the external clipboard changes. Reuse the job engine for paste,
  move, Shelf and drops.
* Offer real outbound drags and accept external paths. Show the actual
  operation before release, updating on modifier and destination changes.
  Test same-volume move, cross-volume copy, Option-copy and a disallowed
  descendant. During hover, save a temporary navigation stack and unwind it
  on Escape. Handle [promised files](https://developer.apple.com/documentation/appkit/nsfilepromisereceiver/receivepromisedfiles%28atdestination%3Aoptions%3Aoperationqueue%3Areader%3A%29)
  with per-item completion, including failures after the drag ends.
* Browser 631 treats every directory as navigable and opens only the primary
  entry. Distinguish packages from ordinary folders via system URL metadata.
  Open an app or document bundle as a unit and expose Show Package Contents
  explicitly (object 515). Resolve aliases for Open and Show Original. Rename,
  Trash and copy the alias itself. Handle broken links and loops. Provide
  Open With, separate one-time and default choices, and define multi-open.
* Use one command resolver keyed by focus, current selection, provider
  capabilities, modifiers and pending state. Right-clicking an already
  selected row should retain the set. Right-click elsewhere should target
  that row. Test all four views, empty space and disabled actions.

## 3. Remember the place, not just the path

**Metadata.** TWindowHistoryEntry carries targetPath, windowState, searchState
and isValid. TWindowHistory observes moves and deletions. TNodeViewSettings
loads and saves a custom style. Icon and List settings have separate scroll
positions. List settings expose column order, visibility, widths, sort
direction, relative dates and calculateAllSizes. Icon settings include grid
spacing, label placement, previews and item information. Finder.sdef lines
443–474 corroborate much of the view model. Columns has a size-to-fit delegate
at 0x10053ae98. List and Columns have type-selection hooks. Pending selection
at 0x100500cfc carries editing, new-folder animation and rename intent.

**Cabinet.** Browser 207–230 stores paths and clears selection on navigation.
Lines 410–418 guard against a changed row and clear multi-selection on a
listing change. This protects against some stale targets at the cost of
continuity. Lines 609–630 implement column stepping, but icon vertical motion
also advances a single entry. The native provider owns a current path,
filter and preview generation. Adding tab chrome alone would share state.

* Store per-tab location, history cursor, search scope/query, focused entry,
  selection, range anchor, top visible entry and offset, plus the column
  trail. Key requests by tab and generation. Share immutable directory data
  and thumbnail caches. Suspend hidden consumers and discard late results.
  Keep folder preferences in Cabinet's own store, with global defaults and
  reset. Avoid writing Finder's .DS_Store.
* Preserve a row by parent plus lossless name, using file identity to verify
  continuity. Two hard links are two entries. A replacement at an old path
  is a different target. Track confirmed renames. Restore scroll after sorting
  and after provisional data settles. Reconcile created items using the job's
  actual destination, then select or edit once. User navigation cancels this
  intent. Avoid a full Luau scan on refresh or Select All (browser 541).
* Give List disclosure triangles, keyboard expansion and width persistence.
  In Icons, move by the actual row stride, preserve the preferred column on
  a short last row, and support rectangle selection. In Columns, separate
  focus from the previewed child, resize and fit widths, and restore each
  ancestor's scroll. Keep Gallery's filmstrip aligned with the selected ID.
  Type-to-select should move focus while retaining siblings. Filtering is a
  separate action. Respect IME composition and text focus.

### A measurable sorting difference

Finder has a localizedStandardCompare: send at 0x1005af370 and a
_FXSortFoldersFirst string. The call's presence alone cannot identify the
main listing comparator. Apple documents [localizedStandardCompare](https://developer.apple.com/documentation/foundation/nsstring/localizedstandardcompare%28_%3A%29)
as Finder-style ordering. I ran that Foundation API and an isolated Rust
harness using [dir.rs 124–158](../crates/moonframe-fs/src/dir.rs#L124)'s
natural function, lowercase inputs and original-name tie-break. All ten
inputs were treated as regular files with hidden entries included.
The effective Foundation locale was en_US@rg=frzzzz.

| Comparator | Ascending output |
| --- | --- |
| Foundation | ._prefs, .env, alpha, Ångström, Eagle, éclair, file2, file02, File10, zebra |
| Cabinet | ._prefs, .env, alpha, Eagle, file02, file2, File10, zebra, Ångström, éclair |

Use that corpus as a differential test on macOS. Add decomposed accents,
mixed scripts, long digit runs and case variants. Check locale changes and
the folders-first choice separately. Benchmark sorting 100k entries on a
worker before adopting a native comparator. Never bridge per comparison on
the rendering thread or assume one locale's exact order worldwide.

## 4. Decouple highlight, preview and thumbnail work

**Code.** The most useful performance finding is an input policy small
enough to test. The following are the accepted UTF-16 key values for
shouldDelayNextPreviewPaneRetargetForCurrentKey:. The AppKit constants
come from the SDK's NSEvent.h.

| Controller | arm64e entry | Test | Eligible keys |
| --- | --- | --- | --- |
| Browser base | 0x100502a0c | (key & 0xfffc) == 0xf700 | all arrows |
| Columns | 0x1005331c4 | (key & 0xfffe) == 0xf700 | up, down |
| List | 0x100554564 | (key & 0xfffe) == 0xf700 | up, down |
| Gallery | 0x1005beffc | (key & 0xfffe) == 0xf702 | left, right |

The event predicate at 0x100502a64 returns false for other keys. For an
eligible arrow it checks modifier mask 0x160000 (Shift, Control, Command).
Any of those suppress delay. Option alone is outside that mask. Otherwise
a repeat qualifies, as does an elapsed interval at or below
previewPaneDisplayDelay. It records the time for eligible keys even on the
modifier bypass. The delay getter at 0x100502a20 selects settings ID 0x14f
or 0x150 based on a target check. I could not establish the durations or the
meaning of that target check. Do not hard-code a guessed Finder delay.

The decision is queried at 0x100507b84 and 0x100510a38. The container reads
the delay flag and duration at 0x1006ab3cc and 0x1006ab444. This describes
the preview pane. It does not establish a delay for highlighting, opening
a file, scrolling, Quick Look or every thumbnail.

**Apply in Cabinet.** Browser 130–142 already gates requests on a visible
consumer. [workers.rs 113–125](../crates/moonframe-fs/src/workers.rs#L113)
drains queued requests to the latest one and lib.rs rejects old IDs.
Coalescing queued requests still allows expensive reads between keystrokes.

1. Update focus, selection, status and scroll immediately. Clear a stale
   preview or show a correctly keyed cached result immediately. Invalidate
   outstanding reads as soon as the target changes.
2. For fast navigation on the axis above, defer only new expensive preview
   work. Keep one replaceable trailing request per visible consumer. Flush on
   settling or explicit preview. Cancel on dismissal, tab switch or revision
   change. Do not delay Columns drill-down. Use monotonic time and a one-shot
   wake only while pending. Tune against measured I/O and first correct pixel.
3. Run the same key stream with preview off, warm and cold. Report selections,
   reads started, bytes, stale results displayed, first and final correct
   pixels and p95 input-to-highlight. Compare separate runs with and without
   the policy. Require zero stale presentations and zero idle polling.

**Separate thumbnail pipeline.** Finder references QLThumbnailGenerator,
calls generateBestRepresentationForRequest at 0x1003a1ab8 and 0x1003a264c,
and sends cancelRequest at 0x1003a2c0c and 0x1003a2dd4. A different region
constructs requests from provider items or URLs with size, scale and
representation types (0x1004ef130 and 0x1004ef16c). A synchronous selector
at 0x1004ef324 says nothing about main-thread use. C++ type names include
TThumbnailExtractorThread, TPendingThumbnailRegistry, TNodeKeyCachePerVolume,
TThumbnailInternalCache and TSignpostInterval_TQLThumbnailQueue_FetchThumbnail.
These suggest distinct pending work and cache management. They do not give
worker counts, cache sizes, hit rates or a scheduling algorithm.

* Keep Cabinet's [bounded scheduler](../crates/moonframe-fs/src/thumbs/scheduler.rs),
  [file stamps](../crates/moonframe-fs/src/thumbs/safe_open.rs) and
  [built-in decoder](../crates/moonframe-fs/src/thumbs/decode.rs#L48).
  Try public [Quick Look Thumbnailing](https://developer.apple.com/documentation/quicklookthumbnailing/qlthumbnailgenerator/generaterepresentations%28for%3Aupdate%3A%29)
  for unsupported local formats such as HEIC, PDF, RAW and video. Measure
  actual coverage. Treat generic icons separately from thumbnails. Deduplicate
  requests by file version, size, scale and representation. Reject late and
  lower-quality results, cancel when no visible consumer remains and invalidate
  on volume disappearance. Keep previews of private files out of shared caches.
* Finder links QuickLookUI and imports QLPreviewPanel and QLPreviewView.
  It ships distinct multi-preview, Gallery and column preview resources.
  Keep Cabinet's bounded text preview and explicit external-app option.
  Add an in-process system panel for unsupported formats, with a stable
  selection snapshot, keyboard stepping, Space/Escape dismissal and focus
  restoration. Keep full preview, small tiles and the inspector independent.
* Get Info, Inspector and Summary Info are separate actions (715, 551, 541).
  Cabinet currently maps Get Info to the live inspector (browser 603).
  Provide a fixed item snapshot, a following inspector and multi-selection
  totals. Populate expensive size and metadata fields lazily. A partial size
  or inaccessible subtree needs a visible qualifier.

## 5. Jump, search and organize

**Jump.** TGoToAutoCompletionController has a filtered and sorted result set
at 0x1002f8ef4. Its Finder delegate offers relative-path children, recents and
global suggestions. Browser 465 seeds a modal with the current path. Complete
only the last path component on a worker, support home and relative paths,
preserve the typed prefix on Escape, and ignore late completions. Offer recent
folders with a clear-history action and pinned locations that survive rename.

**Search.** The default_smart.plist template includes a Kind criterion,
computer scope and SearchNameOnly false. alternate_smart.plist sets
SearchNameOnly true, FinderFilesOnly and UserFilesOnly. These are templates,
not the current user's default. The executable calls MDQueryCreate,
MDQuerySetSearchScope, MDQueryExecute and MDQueryStop. Search scope, criteria
and save sheets exist. There are separate menu actions for Find, alternate
Find and focusing the field.

Cabinet's ⌘F sets a folder filter (shell 204–213). Its optional SQLite catalog
needs an indexed root and rescans. Keep instant filtering, add a named scope
control for this directory, subtree and indexed Mac, and expose name vs
content. Use [NSMetadataQuery](https://developer.apple.com/documentation/foundation/nsmetadataquery)
with explicit scopes, batched changes and a query generation. Show gathering,
unindexed locations and errors separately from zero matches. Keep result
identity and parent path visible for duplicate names. Save the predicate and
scope, restore Back to the same query and selection, and support reveal in
parent. Keep machine-wide results outside the folder-scoped assistant.

**Tags and favorites.** Finder exposes tagging controls, suggestions, a tag
column, and TPropertyTagInfoApplicator.applyValue:toNodes: at 0x1000caa8c.
Cabinet [locations.rs](../crates/moonframe-fs/src/locations.rs#L22) supplies
fixed favorite candidates and six colors. The [sidebar](../apps/cabinet/mods/sidebar/main.luau#L115)
passes the current path for each tag. Make each tag a real query or hide
inert rows. Use URL tag metadata, retain custom names and multiple tags,
and verify edits both ways with Finder. Let users pin, reorder and remove
favorites without deleting the target. Keep unavailable volumes visible
with an explanation.

**Other high-value commands.** Group selection into a folder with one undo
step. Offer compression with predictable destination names, progress and
cancellation. Finder includes compression options and password sheets. Treat
encrypted archives as a separate interoperability project. Offer native Share
and configurable quick actions by selection type. Opening a share sheet
must always be an explicit user action.

## 6. Know the limits of the system integration

The arm64e import list contains 240 entries attributed to DesktopServicesPriv.
The binary calls a node event queue constructor and consumer (0x10000e28c,
0x10001be0c) as well as FSEventStreamCreate and SetDispatchQueue
(0x10062e8a8, 0x10062e98c). Metadata includes virtual nodes, bookmarks,
provider domains and coalescing observers. A filesystem notification alone
does not describe selection, virtual results or completion of a job.

Keep Cabinet's watcher as an invalidation source. Coalesce changes and publish
a new listing revision with identity-based deltas. Rescan on dropped events.
Separate a stable location from the current display path. Support physical
directories, query results, tags, Trash and recent items with explicit
capabilities. Disable creation or paste in collections with no destination.

Finder links FileProvider, FileProviderUI, DiskArbitration and NetFS. It
contains Download Now, Remove Download and Pin methods plus coordinated read
calls. Its signed entitlements include private File Provider and desktop
ownership permissions. Do not import private frameworks, copy entitlements
or depend on Finder's preferences or databases.

* Distinguish local bytes, placeholders, downloading, unavailable and unknown.
  A stat or thumbnail request is not consent to fetch the file. Gate all
  readers, including covers, recursive sizes, the catalog and media tools.
  Offer explicit download/open and offline fallback. Use supported URL
  resource values and [coordinated access](https://developer.apple.com/documentation/foundation/improving-performance-and-stability-when-accessing-the-file-system?language=objc)
  on workers where applicable. Provider capabilities vary.
* Observe mount changes, let the OS handle connection and authentication,
  and expose eject with an actionable busy error. Invalidate stale references
  on disconnect and revalidate volume identity on reconnect. Never treat
  a different disk mounted at the same path as the previous destination.
* Reuse system UI for actions requiring a system service. Keep a visible
  Reveal in Finder escape hatch for unsupported cases. No need to replace
  Finder's desktop, AirDrop discovery or iCloud account management to ship.

## Keyboard migration checklist

These are high-impact differences from the extracted menu and the current
browser. [Apple's shortcut guide](https://support.apple.com/en-ie/102650)
also covers contextual keys. Test with the actual first responder, popovers,
rename editor, Quick Look and input methods. Static bindings can overlap.

| Input | Finder evidence | Cabinet decision |
| --- | --- | --- |
| ⌘O, ⌘↓ | 728, 327 | Add ⌘O alongside ⌘↓. Return stays rename. |
| ⌘R | 622 Show Original | Show Original for aliases and symbolic links. Refresh remains in File. |
| ⌘C, ⌘V, ⌥⌘V, ⌥⌘C | 8, 740, 38, 956 | Use file URLs across apps and separate pathname text. |
| ⌘Z, ⇧⌘Z | 24, 293 | Undo/redo completed jobs outside text editing. |
| ⌘N, ⌘T, ⌘W | 653, 862, 721 | Independent windows and tabs. Verify close behavior with one and several tabs. |
| ⌃⌘N, ⇧⌘N | 734, 685 | Group selection vs create empty folder. |
| ⌘I, ⌥⌘I, ⌃⌘I | 715, 551, 541 | Fixed info, live inspector, summary. |
| ⌘J, ⌥⌘P, ⌘/ | 159, 913, 152 | View options, path bar and status bar. Preserve ⇧⌘P for preview. |
| ⌘F, ⌥⌘F, ⇧⌘F | 595, 477, 364 | Distinguish Find, focus search and Recents. |
| ⇧⌘S | 1057 Shared | Currently Shelf. Make the conflict visible and remappable. |
| ⇧⌘A, ⇧⌘U, ⌘K, ⌘E | 216, 227, 266, 610 | Applications, Utilities, server connection and eject. |

Retain ⌘1–4, ⌘[ and ⌘], ⌘↑, ⇧⌘G, ⇧⌘., Space, ⌘Y, ⌘D and ⌘Delete.
The in-progress shell already binds Space and the browser binds ⌘Y. The
README describes an earlier state. Do not infer a missing shortcut from
the static menu alone.

## Daily-use trials

Use a disposable account or VM and generated data. Run each trial in Finder
and Cabinet back to back, recording exact OS, volume type, locale, view,
settings, successful actions, prompts, extra steps and mismatches. These
trials remain to be run. No destructive test belongs on a real home folder.

| Trial | Pass condition |
| --- | --- |
| Office handoff | Copy two files from Finder, paste in Cabinet, reverse direction, drag into a draft without sending. Filenames, URLs and contents survive. A subsequent text copy invalidates file paste. |
| Photo triage | Hold arrows in 1,000 mixed JPEG, HEIC, PDF and video entries. Reverse, switch tabs, reopen preview. Correct highlight immediately, no stale images, bounded work and idle silence. |
| Deep navigation | Open a child far down a sorted 100k listing, rename a sibling externally, go Back, then Forward. Focus, selection, filter, column widths and viewport recover. |
| Identity | Two hard links, a dangling link, two canonically equivalent names where permitted and a replaced file. No action hits a substitute. Package opens normally. |
| Collision and cancellation | Same names, folder overlap, low space, concurrent destination creation, cancel mid-tree and retry. Source and pre-existing destination remain recoverable. Per-item outcomes match disk. |
| External drive | Copy then move a tagged file with resource fork, ACL, timestamps and symlink companion. Compare bytes, xattrs and permissions. Trash and restore on the original volume. Test read-only and unplugged states. |
| Recovery | Undo after an external edit, a reused name and a nonempty new folder. No silent overwrite or deletion. Interrupt an active job and reconcile on restart. |
| Find and rename | Search duplicate names under two roots, reveal, Back, tag, bulk rename and undo. Verify via Finder and verify the reverse edit in Cabinet. |
| Offline | Browse a provider placeholder without network, hover and change views. No automatic hydration. Explicit Open explains failure. Reconnect and retry. |
| Accessibility | Keyboard-only and VoiceOver pass through each view, menus, modal cancel, progress and errors. Announce focus, count and unavailable actions. Restore focus on close. |

For timing, [finderbench](../scripts/finderbench/README.md) measures selection
on a different Finder version. Its earlier observations cannot establish this
build's performance. Pair foreground runs in balanced order on the same Mac.
Use [thumbbench](../scripts/thumbbench/README.md) for image demand and track
disk work separately from presentation. At 120 Hz the frame budget is 8.33 ms.

### Cabinet selection cost after the navigation changes

An initial `just finderbench` comparison at 100,000 files went from 6.74 to
8.09 ms median, with another run at 26.96 ms during compilation. The
slowdown did not repeat with the Luau versions interleaved. Machine load
is a plausible confounder. These measurements cannot assign it a precise cost.

The [selection test](../crates/moonframe-fs/src/ui_tests.rs#L20) times
Down-arrow dispatch through view construction, excluding input delivery,
painting and presentation. It asserts that selection sends no fs messages.
For each size, one release process shared a real cached directory snapshot
across 16 pairs of fresh workspaces, balanced AB and BA. Each block discarded
two warmups and kept 40 steps. A used the working tree described above,
B used shell d6e8b123f190 and browser e78a7b518ae4. Both used the same
current Rust code. This isolates the Luau changes. It cannot measure native
worker changes or the 80 ms delay for rapid preview requests.

| Files | A median / p95 (ms) | B median / p95 (ms) | Mean paired change in block medians, 95% interval (ms) |
| ---: | ---: | ---: | ---: |
| 100 | 3.14 / 3.89 | 3.16 / 4.34 | +0.08 [−0.06, +0.23] |
| 1,000 | 3.50 / 4.36 | 3.49 / 4.49 | +0.04 [−0.15, +0.27] |
| 10,000 | 3.41 / 5.40 | 3.34 / 6.14 | +0.05 [−0.10, +0.21] |
| 100,000 | 3.59 / 4.87 | 3.32 / 4.93 | −0.17 [−0.34, +0.01] |

Percentiles pool 640 observations per cell. Intervals bootstrap the 16
paired differences 10,000 times. Tail estimates vary more than medians.
At 100,000 files B spent a median 0.019 ms dispatching and 3.29 ms settling
two views. In a separate 1,500-file run, 1,194 of 1,516 test-thread
stack samples were inside list construction.

The [headless window](../crates/moonframe-core/src/node/layout.rs#L327)
builds up to 64 rows. With 16, 32, 64 and 128 files, B took 0.99, 1.59,
2.80 and 2.80 ms respectively (112 measured steps per size). At that point
Cabinet memoized Luau tables, but every full view pass converted the entire
window back into native nodes.

### Native row reuse

Cabinet now freezes each ordinary [list row](../apps/cabinet/components/cabinet-list.luau)
when building it. The context menu stays outside the memo so its commands
reflect the current selection. The shared [reader](../crates/moonframe-core/src/node/read/reuse.rs)
uses the checked-row transfer from [PR #440](https://github.com/moonframehq/moonframe/pull/440)
at 6df26c21. Every callback still runs. A matching, deeply immutable table
can bring its checked node from the last successful draw at the same depth
and style generation. Transfers wait for the new tree to succeed, charge
the full node budget, and cover at most 128 rows per module. Mutable rows,
strict diagnostics and unsupported shapes take the ordinary read path.

| Release workload, 1,000 files | Before | After |
| --- | ---: | ---: |
| First snapshot and view, median | 6.79 ms | 8.53 ms |
| Down-arrow selection, median | 3.91 ms | 1.29 ms |
| Down-arrow selection, p95 | 5.10 ms | 1.83 ms |
| Native rows retained per measured step | 0 of 64 | 62 of 64 |

All eight paired block medians improved. The first view pays for freezing
and validating the row trees and exceeded 8.33 ms at the median. This is a
tradeoff for repeated selection. A separate `just finderbench` run at
100,000 files measured 1.28 ms median and 1.81 ms p95 for selection.
Neither test includes GPUI layout, GPU work or display latency.

Run the [benchmark](../crates/moonframe-fs/src/ui_tests.rs#L478) with
`cargo test --release --locked -p moonframe-fs cabinet_row_bench -- --ignored --nocapture`.
The [raw blocks](../scripts/finderbench/cabinet-rows.csv) used two release
test binaries built from the same pending Cabinet work, before and after
the native and Luau changes. Set `CABINET_BENCH_APP` to the matching
Cabinet directory for each binary (list component SHA-256 prefixes
7a49802d1c29 and 72820cd80cf4). Each process scanned a fresh fixture before
timing the first snapshot, discarded two arrow warmups and timed 40 steps.
Before/after order was ABBA BAAB, twice. Percentiles pool 320 steps per
build with nearest-rank p95. The reuse column sums matching child-vector
addresses at the same row positions across the 40 steps. The previous
tree remains alive while new rows are constructed.

### Selection after adding file exchange

The [follow-up run](../scripts/finderbench/cabinet-exchange.csv) used the
same fixture and balanced order with the previous optimized build as the
baseline (72820cd80cf4) and the file exchange build (8e65b02a8033).
Both retained 62 of 64 rows per step. Median selection time went from
1.51 to 1.60 ms and p95 went from 2.40 to 2.20 ms. These samples measure
selection with draggable rows, excluding the drag itself, clipboard access
and transfer time.

### Selection after adding file operations and desktop actions

The [paired release samples](../scripts/finderbench/cabinet-operations.csv)
compare the earlier file exchange executable and the Cabinet profile at
`0018a77c` with the working tree, including concurrent preview and styling
edits. The same 1,000-file fixture and order yielded 320 steps per build.
Both retained 62 of 64 rows per step. The median was 1.116 ms before and
1.113 ms after, with p95 of 1.781 and 1.576 ms. The first snapshot and
view took 6.80 and 7.15 ms at the median across eight runs each. This
measures selection with no active jobs. Package scanning, transfer time,
GPUI layout and presentation are outside the timed region.

### Selection after adding navigation and native previews

[48 paired release runs](../scripts/finderbench/cabinet-navigation.csv)
compare the operations build (`3133307e08df`) with navigation
(`9e86b2dc625f`, SHA-256 prefixes), each with its matching Cabinet profile.
The first 16 runs and 32-run repeat used the same balanced order. Across
960 selection steps per build the median moved from 0.904 to 0.912 ms and
p95 from 1.282 to 1.385 ms. The first snapshot and view took 6.06 and
6.16 ms at the median. Both builds reused 62 of 64 visible rows on every
step. The p95 increase was concentrated in the first series (1.353 to
1.562 ms). The repeat measured 1.238 to 1.232 ms. This measures selection
in a collapsed List, excluding native rendering, drag handling, directory
scans, and opening a preview. It does not demonstrate a frame-rate gain.

## Reproduce the evidence

Run from the repository root on a Mac with Xcode tools. The script reads the
installed bundle and prints TSV. No app launch, injection, private API calls
or new dependencies. Keep large dumps outside the source tree.

```sh
F=/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
R=/System/Library/CoreServices/Finder.app/Contents/Resources
out=$(mktemp -d)
file "$F"
lipo -detailed_info "$F"
otool -arch arm64e -L "$F"
nm -arch arm64e -u -m "$F" | grep -c '(from DesktopServicesPriv)'
codesign -d --entitlements :- "$F" 2>/dev/null | plutil -p -
plutil -p "$R/default_smart.plist"
plutil -p "$R/alternate_smart.plist"
strings -arch arm64e "$F" | grep -E 'TThumbnailExtractorThread|TNodeKeyCachePerVolume'
for arch in arm64e arm64e.x1; do
  uv --no-config run --offline --no-project python scripts/finderbench/inspect_finder.py \
    --arch "$arch" > "$out/$arch.tsv"
done
diff -u scripts/finderbench/finder-1865.tsv "$out/arm64e.tsv"
uv --no-config run --offline --no-project python scripts/finderbench/inspect_finder.py \
  --all > "$out/all.tsv"
otool -arch arm64e -tvV "$F" > "$out/asm"
grep -A 52 '^0000000100502a64' "$out/asm"
grep -A 18 '^00000001002c17f8' "$out/asm"
```

The [extractor](../scripts/finderbench/inspect_finder.py) reads the compiled
NIBArchive object, key, value and class tables as data. It follows menu
arrays and control connectors without instantiating their classes. See the
[NIBArchive format reference](https://matrixeditor.github.io/nibarchive/parser.html).
The index contains 134 connected menu items, including alternate and hidden
possibilities. Object IDs are local to this nib. Keys preserve case and
escape control characters. Uppercase letters can encode Shift. Modifier
bits 17, 18, 19 and 20 are Shift, Control, Option and Command. A missing
mask is recorded as absent. A mask without a key is not a shortcut.

The script joins relative Objective-C method entries to selector slots,
then decodes the ADRP/LDR pair in each 32-byte message stub and resolves
direct B/BL targets in otool output. The compact index includes 44 method
entries, 32 message branches and 22 import branches. The selected rows agree
across slices after removing architecture and addresses. The menu resource
is shared. This comparison does not prove identical code.

The arm64e --all run yielded 14,531 relative method entries, 49,920 message
branches and 186,026 import branches. These are records, not unique features
or execution counts. Indirect dispatch, categories, C++ and Swift internals
are incompletely represented. The parser targets this build's archive, stub
layout and Apple otool output. Recheck the fingerprints and inspect changed
formats before reusing any addresses on another OS.

For this build I also compared the two full indexes as multisets of
(kind, class or branch opcode, selector or symbol), retaining the key
and modifier fields for menu rows. All 250,611 records per slice matched
after excluding addresses and object IDs. The full indexes in the local
archive are named all.tsv (arm64e) and all-x1.tsv (arm64e.x1).
